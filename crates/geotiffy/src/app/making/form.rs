//! What can be chosen for a new file: the area, the pixels, the numbers and the storage.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, Ui};
use geotiffy_core::{
    Area, Compression, ConvertOptions, Crs, Cut, FillGaps, Fit, Joining, Layout, Numbers, Outlines,
    Range, RasterInfo, Resampling, SMOOTHEST, Shape,
};

use super::{Around, Making, Model, Recipe, Request};
use crate::app::layers::{Action, PolygonsFor, note, warning};
use crate::app::measuring::{Kind, Measuring};
use crate::app::styling::{choice, labelled, steady};

/// What to keep of the file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Keep {
    Whole,
    View,
    Rectangle,
    Outline,
    Limits,
    Polygons,
}

impl Keep {
    const ALL: [Keep; 6] = [
        Keep::Whole,
        Keep::View,
        Keep::Rectangle,
        Keep::Outline,
        Keep::Limits,
        Keep::Polygons,
    ];

    fn name(self) -> &'static str {
        match self {
            Keep::Whole => "Everything",
            Keep::View => "What the map shows",
            Keep::Rectangle => "A drawn rectangle",
            Keep::Outline => "A drawn outline",
            Keep::Limits => "Typed limits",
            Keep::Polygons => "The polygons of a file",
        }
    }

    /// What has to be drawn for it.
    fn drawn(self) -> Option<Kind> {
        match self {
            Keep::Rectangle => Some(Kind::Rectangle),
            Keep::Outline => Some(Kind::Area),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Misfits {
    Refuse,
    CutOff,
    Stretch,
}

impl Misfits {
    fn name(self) -> &'static str {
        match self {
            Misfits::Refuse => "Stop and count them",
            Misfits::CutOff => "Cut off",
            Misfits::Stretch => "Stretch a range to fit",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Pack {
    None,
    Lzw,
    Deflate,
    Zstd,
    Jpeg,
    Rounded,
}

impl Pack {
    const ALL: [Pack; 6] = [
        Pack::Deflate,
        Pack::Zstd,
        Pack::Lzw,
        Pack::None,
        Pack::Jpeg,
        Pack::Rounded,
    ];

    fn name(self) -> &'static str {
        match self {
            Pack::None => "None",
            Pack::Lzw => "LZW",
            Pack::Deflate => "Deflate",
            Pack::Zstd => "Zstandard",
            Pack::Jpeg => "JPEG, loses detail",
            Pack::Rounded => "LERC, loses detail",
        }
    }
}

/// Polygons that the user has chosen a file for.
#[derive(Clone)]
pub struct Polygons {
    file: PathBuf,
    cut: Arc<Cut>,
    /// The names of those that the file has.
    pub columns: Vec<String>,
}

impl Polygons {
    pub fn load(file: &Path) -> Result<Self, String> {
        let mut outlines = Outlines::load(file, None).map_err(|error| error.to_string())?;
        Ok(Polygons {
            file: file.to_owned(),
            columns: std::mem::take(&mut outlines.fields),
            cut: Arc::new(outlines.into()),
        })
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn cut(&self) -> Cut {
        (*self.cut).clone()
    }

    pub fn name(&self) -> String {
        let name = self.file.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }
}

impl PartialEq for Polygons {
    /// There can be millions of corners, and this is asked in every frame.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cut, &other.cut)
    }
}

/// What the user has chosen. At first everything is as in the files.
#[derive(Clone, PartialEq)]
pub(super) struct Form {
    pub(super) keep: Keep,
    /// West, south, east and north. Empty until they are asked for.
    limits: [String; 4],
    pub(super) polygons: Option<Polygons>,
    crs: Option<Crs>,
    pixel_size: String,
    resampling: Option<Resampling>,
    /// How many pixels away the data may lie that gaps are filled from. Empty to leave them.
    fill_gaps: String,
    /// Whether what is filled is smoothed, and how widely, in pixels.
    smoothing: (bool, usize),
    /// In their new order, and whether they are kept. Empty where there is nothing to choose.
    pub(super) bands: Vec<(usize, bool)>,
    numbers: Option<Numbers>,
    misfits: Misfits,
    range: [String; 2],
    pack: Pack,
    quality: u8,
    tolerance: String,
    layout: Layout,
}

impl Form {
    pub(super) fn new() -> Self {
        Form {
            keep: Keep::Whole,
            limits: Default::default(),
            polygons: None,
            crs: None,
            pixel_size: String::new(),
            resampling: None,
            fill_gaps: String::new(),
            smoothing: (false, USUAL_SMOOTHING),
            bands: Vec::new(),
            numbers: None,
            misfits: Misfits::Refuse,
            range: Default::default(),
            pack: Pack::Deflate,
            quality: 90,
            tolerance: String::new(),
            layout: Layout::Tiles,
        }
    }
}

impl Request {
    pub(super) fn options(&self) -> Result<ConvertOptions, String> {
        let form = &self.form;
        if matches!(self.recipe, Recipe::Join(_)) && self.sources.len() < 2 {
            return Err("Choose at least two layers".into());
        }
        let cut = match form.keep {
            Keep::Whole => None,
            Keep::View | Keep::Rectangle | Keep::Outline => Some(Cut {
                shape: (self.seen.clone()).ok_or("Draw it on the map first")?,
                crs: self.map.clone(),
            }),
            Keep::Limits => {
                let mut limits = [0.0; 4];
                for (limit, text) in limits.iter_mut().zip(&form.limits) {
                    *limit = number(text).ok_or("Every limit has to be a number")?;
                }
                let [west, south, east, north] = limits;
                Some(Cut {
                    shape: Shape::Area(Area {
                        west,
                        south,
                        east,
                        north,
                    }),
                    crs: None,
                })
            }
            Keep::Polygons => {
                let polygons = (form.polygons.as_ref()).ok_or("Choose a file with polygons")?;
                Some((*polygons.cut).clone())
            }
        };
        let pixel_size = match form.pixel_size.trim() {
            "" => None,
            text => Some(number(text).ok_or("The size of a pixel has to be a number")?),
        };
        let mut bands: Vec<usize> = (form.bands.iter())
            .filter(|(_, is_kept)| *is_kept)
            .map(|(band, _)| *band)
            .collect();
        if bands.is_empty() && !form.bands.is_empty() {
            return Err("Choose at least one band".into());
        }
        let is_stacked = self.recipe == Recipe::Join(Joining::AsBands);
        if is_stacked || bands.iter().copied().eq(1..=form.bands.len()) {
            bands.clear();
        }
        let fill_gaps = match form.fill_gaps.trim() {
            "" => None,
            text => Some(FillGaps {
                distance: (text.parse())
                    .map_err(|_| "The distance to fill gaps from has to be a whole number")?,
                smoothing: form.smoothing.0.then_some(form.smoothing.1),
            }),
        };
        let fit = match form.misfits {
            _ if form.numbers.is_none() => Fit::Refuse,
            Misfits::Refuse => Fit::Refuse,
            Misfits::CutOff => Fit::CutOff,
            Misfits::Stretch if form.range.iter().all(|text| text.trim().is_empty()) => {
                Fit::Stretch(None)
            }
            Misfits::Stretch => {
                let ends = number(&form.range[0]).zip(number(&form.range[1]));
                let range = ends.and_then(|(low, high)| Range::new(low, high));
                Fit::Stretch(Some(
                    range.ok_or("The range has to be two numbers, the lower one first")?,
                ))
            }
        };
        let compression = match form.pack {
            Pack::None => Compression::None,
            Pack::Lzw => Compression::Lzw,
            Pack::Deflate => Compression::Deflate,
            Pack::Zstd => Compression::Zstd,
            Pack::Jpeg => Compression::Jpeg {
                quality: form.quality,
            },
            Pack::Rounded => Compression::Rounded {
                tolerance: number(&form.tolerance)
                    .ok_or("Say by how much rounding may change a value")?,
            },
        };
        Ok(ConvertOptions {
            cut,
            crs: form.crs.clone(),
            pixel_size,
            resampling: form.resampling,
            bands,
            fill_gaps,
            numbers: form.numbers,
            fit,
            compression,
            layout: form.layout,
            // The dialog asks about a file that exists.
            overwrite: false,
            made_from: (form.polygons.iter().map(|it| it.file.clone())).collect(),
        })
    }
}

fn number(text: &str) -> Option<f64> {
    let number = text.trim().parse().ok();
    number.filter(|number: &f64| number.is_finite())
}

impl Making {
    pub fn show_area(
        &mut self,
        ui: &mut Ui,
        model: Model,
        around: Around,
        actions: &mut Vec<Action>,
    ) {
        let form = &mut self.form;
        let before = form.keep;
        choice(ui, "Keep:", form.keep.name(), |ui| {
            for keep in Keep::ALL {
                ui.selectable_value(&mut form.keep, keep, keep.name());
            }
        });
        if form.keep != before {
            self.drawing = form.keep.drawn().map(Measuring::new);
            if form.keep == Keep::Limits && form.limits.iter().all(String::is_empty) {
                // A file without a position is counted from 0, 0, as the map does.
                let limits = match &model.info.placement {
                    Some(place) => [place.west, place.south, place.east, place.north],
                    None => {
                        let (width, height) = (model.info.width, model.info.height);
                        [0.0, -(height as f64), width as f64, 0.0]
                    }
                };
                form.limits = limits.map(|limit| limit.to_string());
            }
        }
        let is_drawing = (self.drawing.as_ref()).is_some_and(|drawing| !drawing.is_finished());
        match form.keep {
            Keep::Whole | Keep::View => {}
            Keep::Rectangle | Keep::Outline => {
                let hint = match (is_drawing, form.keep) {
                    (false, _) => None,
                    (true, Keep::Rectangle) => Some("Click on two opposite corners on the map."),
                    (true, _) => Some(
                        "Click around it on the map, and double-click or press Enter to finish.",
                    ),
                };
                match hint {
                    Some(hint) => note(ui, hint),
                    None => {
                        if ui.button("Draw again").clicked() {
                            self.drawing = form.keep.drawn().map(Measuring::new);
                        }
                    }
                }
            }
            Keep::Limits => {
                for (label, text) in ["West:", "South:", "East:", "North:"]
                    .into_iter()
                    .zip(&mut form.limits)
                {
                    let hint = format!("In the coordinate system of {}", model.name);
                    field(ui, label, text, "", &hint);
                }
            }
            Keep::Polygons => {
                ui.horizontal(|ui| {
                    if ui.button("Choose a file").clicked() {
                        actions.push(Action::ChoosePolygons(PolygonsFor::File(self.maker)));
                    }
                    if let Some(polygons) = &form.polygons {
                        let name = polygons.file.file_name().unwrap_or_default();
                        ui.add(egui::Label::new(name.to_string_lossy()).truncate())
                            .on_hover_text(polygons.file.display().to_string());
                    }
                });
                note(ui, "GeoJSON or a Shapefile. What lies outside is no data.");
            }
        }
        if form.keep == Keep::View && around.map.is_some() {
            note(ui, "It follows the map until you write the file.");
        }
    }

    pub fn show_grid(&mut self, ui: &mut Ui, model: Model, around: Around) {
        let form = &mut self.form;
        let same = format!("Same as {}", model.name);
        if let Some(own) = &model.info.crs {
            let chosen = (form.crs.as_ref()).map_or_else(|| same.clone(), |crs| crs.name.clone());
            let of_map = around.map.filter(|crs| *crs != own);
            choice(ui, "System:", &chosen, |ui| {
                ui.selectable_value(&mut form.crs, None, same.as_str());
                if let Some(crs) = of_map {
                    let text = format!("That of the map: {}", crs.name);
                    ui.selectable_value(&mut form.crs, Some(crs.clone()), text);
                }
                for code in [4326, 3857] {
                    if let Ok(crs) = Crs::from_epsg(code)
                        && own.epsg != Some(code as i32)
                        && of_map.is_none_or(|map| map.epsg != Some(code as i32))
                    {
                        let name = crs.name.clone();
                        ui.selectable_value(&mut form.crs, Some(crs), name);
                    }
                }
            });
            labelled(ui, "Other code:", |ui, label| {
                let edit = egui::TextEdit::singleline(&mut self.code)
                    .desired_width(80.0)
                    .hint_text("EPSG");
                let edit = ui.add(edit).labelled_by(label);
                let is_entered =
                    edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if ui.button("Take it").clicked() || is_entered {
                    let code = self.code.trim().trim_start_matches("EPSG:").parse();
                    let crs = code
                        .map_err(|_| "A code is a number, such as 25832".to_owned())
                        .and_then(|code| Crs::from_epsg(code).map_err(|error| error.to_string()));
                    self.code_problem = crs.as_ref().err().cloned();
                    if let Ok(crs) = crs {
                        form.crs = Some(crs);
                        self.code.clear();
                    }
                }
            });
            if let Some(problem) = &self.code_problem {
                warning(ui, problem);
            }
        }
        field(
            ui,
            "Pixel size:",
            &mut form.pixel_size,
            "as now",
            "The side of a pixel, in the units of the coordinate system of the result",
        );
        let found = (self.foretold.as_ref()).and_then(|(_, it)| it.as_ref().ok()?.resampling);
        if found.is_some() || form.resampling.is_some() {
            let automatic = match (form.resampling, found) {
                (None, Some(found)) => format!("What suits: {}", resampling_name(found)),
                _ => "What suits".into(),
            };
            let chosen = match form.resampling {
                Some(resampling) => resampling_name(resampling),
                None => automatic.as_str(),
            };
            choice(ui, "New pixels:", chosen, |ui| {
                ui.selectable_value(&mut form.resampling, None, automatic.as_str());
                for resampling in Resampling::ALL {
                    let name = resampling_name(resampling);
                    ui.selectable_value(&mut form.resampling, Some(resampling), name);
                }
            });
        }
    }

    pub fn show_gaps(&mut self, ui: &mut Ui) {
        field(
            ui,
            "Fill gaps:",
            &mut self.form.fill_gaps,
            "no",
            "Gives pixels without data a value from those around them, up to this many pixels away",
        );
        if !self.form.fill_gaps.trim().is_empty() {
            smoothing_of_filled(ui, &mut self.form.smoothing);
        }
    }

    /// `same` is what the kind is called that the result has when nothing is chosen, and `own` that kind, where it is known.
    pub fn show_numbers(&mut self, ui: &mut Ui, same: &str, own: Option<Numbers>) {
        let form = &mut self.form;
        let automatic = match own {
            Some(own) => format!("{same}: {}", numbers_text(own)),
            None => same.into(),
        };
        let chosen = (form.numbers).map_or_else(|| same.into(), numbers_text);
        choice(ui, "Numbers:", &chosen, |ui| {
            ui.selectable_value(&mut form.numbers, None, automatic);
            for numbers in Numbers::COMMON {
                if Some(numbers) != own {
                    let text = numbers_text(numbers);
                    ui.selectable_value(&mut form.numbers, Some(numbers), text);
                }
            }
        });
        let Some(numbers) = form.numbers else {
            return;
        };
        let can_stretch = numbers.is_whole();
        if !can_stretch && form.misfits == Misfits::Stretch {
            form.misfits = Misfits::Refuse;
        }
        choice(ui, "Misfits:", form.misfits.name(), |ui| {
            for misfits in [Misfits::Refuse, Misfits::CutOff, Misfits::Stretch] {
                if misfits != Misfits::Stretch || can_stretch {
                    ui.selectable_value(&mut form.misfits, misfits, misfits.name());
                }
            }
        });
        if form.misfits == Misfits::Stretch {
            let hint =
                "Values beyond the range are cut off. The file says how to get the old values back";
            field(ui, "From:", &mut form.range[0], "the lowest", hint);
            field(ui, "To:", &mut form.range[1], "the highest", hint);
        } else if numbers.is_whole() && own.is_none_or(|own| !own.is_whole()) {
            note(ui, "Fractions are rounded to whole numbers.");
        }
    }

    pub fn show_storage(&mut self, ui: &mut Ui) {
        let form = &mut self.form;
        choice(ui, "Compress:", form.pack.name(), |ui| {
            for pack in Pack::ALL {
                ui.selectable_value(&mut form.pack, pack, pack.name());
            }
        });
        match form.pack {
            Pack::Jpeg => {
                labelled(ui, "Quality:", |ui, label| {
                    ui.add(egui::Slider::new(&mut form.quality, 1..=100))
                        .labelled_by(label);
                });
                warning(
                    ui,
                    "JPEG changes the pixels for good. It suits photographs, not measurements.",
                );
            }
            Pack::Rounded => {
                let hint = "No value changes by more than this, in the units of the values";
                field(ui, "At most:", &mut form.tolerance, "0.01", hint);
                warning(ui, "Rounding changes the values for good.");
            }
            Pack::Zstd => note(ui, "Older programs may not be able to open it."),
            _ => {}
        }
        let name = |layout: Layout| match layout {
            Layout::Tiles => "Tiles",
            Layout::Strips => "Strips, for old programs",
            Layout::CloudOptimized => "Cloud-optimized",
        };
        choice(ui, "Layout:", name(form.layout), |ui| {
            for layout in [Layout::Tiles, Layout::Strips, Layout::CloudOptimized] {
                ui.selectable_value(&mut form.layout, layout, name(layout));
            }
        });
        if form.layout == Layout::CloudOptimized {
            note(
                ui,
                "With overviews inside, for reading parts over the internet.",
            );
        }
    }
}

/// The kind of number of a file, where it is a common one.
pub fn numbers_of(info: &RasterInfo, band: usize) -> Option<Numbers> {
    let own = info.bands.get(band - 1)?;
    (Numbers::COMMON.into_iter()).find(|it| it.name() == own.data_type)
}

/// The radius that smoothing what is filled begins with, in pixels.
pub const USUAL_SMOOTHING: usize = 10;

/// Whether to smooth what is filled, and how widely.
pub fn smoothing_of_filled(ui: &mut Ui, (is_on, radius): &mut (bool, usize)) {
    ui.checkbox(is_on, "Smooth what is filled").on_hover_text(
        "Evens out the seams that filling leaves in large areas. Pixels that are not filled stay as they are",
    );
    if *is_on {
        let hint = "Each filled pixel gets the mean of those this near, the nearer counting more";
        radius_of_smoothing(ui, radius, hint);
    }
}

pub fn radius_of_smoothing(ui: &mut Ui, radius: &mut usize, hint: &str) {
    steady(ui, "Radius:", |ui| {
        let label = ui.label("Radius:");
        let value = egui::DragValue::new(radius)
            .range(1..=SMOOTHEST)
            .suffix(" pixels");
        ui.add(value).labelled_by(label.id).on_hover_text(hint);
    });
}

/// A text to type, with what is meant when it is empty.
pub fn field(ui: &mut Ui, label: &str, text: &mut String, empty: &str, hint: &str) {
    labelled(ui, label, |ui, label| {
        let field = egui::TextEdit::singleline(text)
            .hint_text(empty)
            .desired_width(ui.available_width());
        ui.add(field).labelled_by(label).on_hover_text(hint);
    });
}

fn resampling_name(resampling: Resampling) -> &'static str {
    match resampling {
        Resampling::Nearest => "nearest",
        Resampling::Bilinear => "bilinear",
        Resampling::Cubic => "cubic",
        Resampling::Average => "average",
        Resampling::MostCommon => "most common",
    }
}

fn numbers_text(numbers: Numbers) -> String {
    let (low, high) = numbers.limits();
    match numbers {
        Numbers::Float32 => "fractions, 32 bits".into(),
        Numbers::Float64 => "fractions, 64 bits".into(),
        _ => format!("whole, {low} to {high}"),
    }
}
