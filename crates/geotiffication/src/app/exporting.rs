//! The panel to make a new file from layers in.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, Ui};
use geotiffication_core::{
    Area, Compression, ConvertOptions, Crs, Cut, Fit, Joining, LayerData, LayerId, Layout, Map,
    Numbers, Outlook, Range, Raster, RasterInfo, Resampling, Shape, convert, join, preview,
    preview_joined,
};

use super::jobs::{Job, Progress};
use super::layers::{Action, note, warning};
use super::measuring::{Kind, Measuring};
use super::styling::{band_name, choice, labelled};

/// What the new file is made from.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Origin {
    #[default]
    One,
    Merged,
    Stacked,
}

impl Origin {
    const ALL: [Origin; 3] = [Origin::One, Origin::Merged, Origin::Stacked];

    fn name(self) -> &'static str {
        match self {
            Origin::One => "One layer",
            Origin::Merged => "Several layers, merged",
            Origin::Stacked => "Several layers, as bands",
        }
    }

    fn joining(self) -> Option<Joining> {
        match self {
            Origin::One => None,
            Origin::Merged => Some(Joining::OnTop),
            Origin::Stacked => Some(Joining::AsBands),
        }
    }
}

/// What to keep of the file.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Keep {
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
enum Misfits {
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
enum Pack {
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
}

impl Polygons {
    pub fn load(file: &Path) -> Result<Self, String> {
        let cut = Cut::load(file).map_err(|error| error.to_string())?;
        Ok(Polygons {
            file: file.to_owned(),
            cut: Arc::new(cut),
        })
    }
}

impl PartialEq for Polygons {
    /// There can be millions of corners, and this is asked in every frame.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cut, &other.cut)
    }
}

/// What the user has chosen. At first everything is as in the file.
#[derive(Clone, PartialEq)]
struct Form {
    keep: Keep,
    /// West, south, east and north.
    limits: [String; 4],
    polygons: Option<Polygons>,
    crs: Option<Crs>,
    pixel_size: String,
    resampling: Option<Resampling>,
    /// How many pixels away the data may lie that gaps are filled from. Empty to leave them.
    fill_gaps: String,
    /// In their new order, and whether they are kept.
    bands: Vec<(usize, bool)>,
    numbers: Option<Numbers>,
    misfits: Misfits,
    range: [String; 2],
    pack: Pack,
    quality: u8,
    tolerance: String,
    layout: Layout,
}

impl Form {
    fn new(info: &RasterInfo) -> Self {
        // A file without a position is counted from 0, 0, as the map does.
        let limits = match &info.placement {
            Some(place) => [place.west, place.south, place.east, place.north],
            None => [0.0, -(info.height as f64), info.width as f64, 0.0],
        };
        Form {
            keep: Keep::Whole,
            limits: limits.map(|limit| limit.to_string()),
            polygons: None,
            crs: None,
            pixel_size: String::new(),
            resampling: None,
            fill_gaps: String::new(),
            bands: (1..=info.bands.len()).map(|band| (band, true)).collect(),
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

/// A layer that the result is made from.
#[derive(Clone, PartialEq)]
struct Source {
    layer: LayerId,
    file: PathBuf,
    /// Changes when the file is read again.
    version: u64,
}

/// Everything that the result depends on.
#[derive(Clone, PartialEq)]
struct Request {
    origin: Origin,
    sources: Vec<Source>,
    form: Form,
    /// What the map shows, or what is drawn on it.
    seen: Option<Shape>,
    /// That of the map, which `seen` has the coordinates of.
    map: Option<Crs>,
}

impl Request {
    fn options(&self) -> Result<ConvertOptions, String> {
        let form = &self.form;
        if self.origin != Origin::One && self.sources.len() < 2 {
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
        if bands.is_empty() {
            return Err("Choose at least one band".into());
        }
        if self.origin == Origin::Stacked || bands.iter().copied().eq(1..=form.bands.len()) {
            bands.clear();
        }
        let fill_gaps = match form.fill_gaps.trim() {
            "" => None,
            text => Some(
                text.parse()
                    .map_err(|_| "The distance to fill gaps from has to be a whole number")?,
            ),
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
        })
    }
}

fn number(text: &str) -> Option<f64> {
    let number = text.trim().parse().ok();
    number.filter(|number: &f64| number.is_finite())
}

/// A file being written.
pub struct Export {
    /// What it is made from.
    name: String,
    /// Whether that is several layers.
    is_joined: bool,
    pub progress: Progress,
    pub job: Job<Exported>,
}

pub enum Exported {
    /// No file was chosen, or the user stopped it.
    Nothing,
    Done(PathBuf),
    Failed(String),
}

/// What to write, from the moment the user asked for it.
pub struct Order {
    sources: Vec<PathBuf>,
    origin: Origin,
    options: ConvertOptions,
    /// The names of the layers, with their files.
    pub layers: Vec<(String, PathBuf)>,
}

impl Order {
    pub fn is_joined(&self) -> bool {
        self.origin != Origin::One
    }

    pub fn source_name(&self) -> String {
        match &self.sources[..] {
            [source] => {
                let name = source.file_name().unwrap_or_default();
                name.to_string_lossy().into_owned()
            }
            several => format!("{} layers", several.len()),
        }
    }

    pub fn suggested_name(&self) -> String {
        match self.origin {
            Origin::One => {
                let name = self.sources[0].file_stem().unwrap_or_default();
                format!("{}-export.tif", name.to_string_lossy())
            }
            Origin::Merged => "merged.tif".into(),
            Origin::Stacked => "stacked.tif".into(),
        }
    }

    pub fn run(mut self, result: &Path, overwrite: bool, progress: &Progress) -> Exported {
        // Windows would refuse at the very end, and elsewhere the map would show a mix of both files.
        let same = |file: &Path| match (file.canonicalize(), result.canonicalize()) {
            (Ok(file), Ok(result)) => file == result,
            _ => false,
        };
        if let Some((layer, _)) = self.layers.iter().find(|(_, file)| same(file)) {
            return Exported::Failed(format!(
                "{} is shown as the layer {layer}. Choose another name, or remove that layer first.",
                result.display()
            ));
        }
        self.options.overwrite = overwrite;
        let on_progress = &mut |done| progress.report(done);
        let outcome = open_all(&self.sources).and_then(|sources| match self.origin.joining() {
            None => convert(&sources[0], result, &self.options, on_progress),
            Some(joining) => join(&sources, joining, result, &self.options, on_progress),
        });
        match outcome {
            Ok(()) => Exported::Done(result.to_owned()),
            Err(error) if error.is_cancelled() => Exported::Nothing,
            Err(error) => Exported::Failed(error.to_string()),
        }
    }
}

fn open_all(files: &[PathBuf]) -> geotiffication_core::Result<Vec<Raster>> {
    files.iter().map(Raster::open).collect()
}

type Foretold = Result<Outlook, String>;

#[derive(Default)]
pub struct Exporting {
    origin: Origin,
    /// The one to use when it is one.
    layer: Option<LayerId>,
    /// Whether to use a layer when there are several. Those that the map shows are used until the user says otherwise.
    wanted: HashMap<LayerId, bool>,
    /// Files that were made of several layers. They would cover what they are made from, so they are not used by themselves.
    joined: Vec<PathBuf>,
    /// For one layer, or for several.
    form: Option<(Option<LayerId>, Form)>,
    /// The code of another coordinate system that the user is typing, and why it is of no use.
    code: String,
    code_problem: Option<String>,
    /// What is drawn on the map to be kept.
    pub drawing: Option<Measuring>,
    request: Option<Request>,
    /// What the last request will make.
    foretold: Option<(Request, Foretold)>,
    foretelling: Option<(Request, Job<Foretold>)>,
    pub export: Option<Export>,
}

/// What the panel needs to know about the window.
pub struct Around<'a> {
    pub map: &'a Map,
    /// The part of the map that is seen.
    pub view: Option<Area>,
    pub version: &'a dyn Fn(LayerId) -> u64,
}

impl Exporting {
    pub fn choose(&mut self, layer: LayerId) {
        self.origin = Origin::One;
        self.layer = Some(layer);
    }

    /// Whether clicks on the map belong to the drawing.
    pub fn is_drawing(&self) -> bool {
        (self.drawing.as_ref()).is_some_and(|drawing| !drawing.is_finished())
    }

    /// Another tool is used on the map.
    pub fn stop_drawing(&mut self) {
        if self.is_drawing() {
            self.drawing = None;
        }
    }

    pub fn use_polygons(&mut self, polygons: Polygons) {
        if let Some((_, form)) = &mut self.form {
            form.polygons = Some(polygons);
        }
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.foretelling.is_none() && self.export.is_none() && self.is_foretold()
    }

    fn is_foretold(&self) -> bool {
        self.request.as_ref() == self.foretold.as_ref().map(|(request, _)| request)
    }

    /// Finds out what the current choices will make, one request after the other: the user may be moving the map.
    pub fn foretell(&mut self, context: &egui::Context) {
        if let Some((request, job)) = self.foretelling.take() {
            match job.result() {
                None => self.foretelling = Some((request, job)),
                Some(outcome) => {
                    let stopped = || Err("This stopped unexpectedly".into());
                    self.foretold = Some((request, outcome.unwrap_or_else(stopped)));
                }
            }
        }
        if self.foretelling.is_some() || self.is_foretold() {
            return;
        }
        let Some(request) = self.request.clone() else {
            self.foretold = None;
            return;
        };
        let asked = request.clone();
        let job = Job::start(context, move || {
            let options = asked.options()?;
            let files: Vec<PathBuf> = asked.sources.into_iter().map(|it| it.file).collect();
            (open_all(&files))
                .and_then(|sources| match asked.origin.joining() {
                    None => preview(&sources[0], &options),
                    Some(joining) => preview_joined(&sources, joining, &options),
                })
                .map_err(|error| error.to_string())
        });
        self.foretelling = Some((request, job));
    }

    /// What to write now. `None` while something does not fit together.
    pub fn order(&self) -> Option<Order> {
        let request = self.request.as_ref()?;
        Some(Order {
            sources: request.sources.iter().map(|it| it.file.clone()).collect(),
            origin: request.origin,
            options: request.options().ok()?,
            layers: Vec::new(),
        })
    }

    /// `name` is what it is made from.
    pub fn begin(&mut self, name: String, is_joined: bool, progress: Progress, job: Job<Exported>) {
        self.export = Some(Export {
            name,
            is_joined,
            progress,
            job,
        });
    }

    /// This export has written a file.
    pub fn finish(&mut self, export: &Export, file: &Path) {
        if export.is_joined {
            self.joined.push(file.to_owned());
        }
    }

    /// The panel is closed, so nothing has to be known any more.
    pub fn rest(&mut self) {
        self.request = None;
        self.stop_drawing();
    }

    pub fn show(&mut self, ui: &mut Ui, around: &Around, actions: &mut Vec<Action>) {
        let map = around.map;
        let rasters = map.layers().iter().map(|layer| match &layer.data {
            LayerData::Raster(raster) => Some(Candidate {
                layer: layer.id(),
                name: &layer.name,
                is_visible: layer.is_visible,
                info: &raster.info,
            }),
            _ => None,
        });
        let rasters: Vec<Candidate> = rasters.flatten().collect();
        if rasters.is_empty() {
            self.rest();
            ui.weak("No layers yet.");
            self.show_progress(ui, actions);
            return;
        }
        let used = self.show_sources(ui, &rasters);
        // It says what the result is like where nothing else is chosen.
        let first = *used.first().unwrap_or(&rasters[0]);
        let info = first.info;
        let of = (self.origin == Origin::One).then_some(first.layer);
        let known = (self.form.take()).filter(|(known, form)| {
            // A file that was replaced can have other bands.
            *known == of && (self.origin == Origin::Stacked || form.bands.len() == info.bands.len())
        });
        let mut form = match known {
            Some((_, form)) => form,
            None => {
                self.drawing = None;
                Form::new(info)
            }
        };
        ui.separator();
        let model = match self.origin {
            Origin::One => "the file",
            _ => first.name,
        };
        self.show_area(ui, model, &mut form, map, actions);
        ui.separator();
        self.show_grid(ui, info, model, &mut form, map);
        ui.separator();
        if self.origin != Origin::Stacked {
            show_bands(ui, info, &mut form);
        }
        show_numbers(ui, info, self.origin, &mut form);
        ui.separator();
        show_storage(ui, &mut form);
        ui.separator();

        let seen = match form.keep {
            Keep::View => around.view.map(Shape::Area),
            _ => (self.drawing.as_ref()).and_then(Measuring::shape),
        };
        self.request = Some(Request {
            origin: self.origin,
            sources: (used.iter())
                .map(|it| Source {
                    layer: it.layer,
                    file: it.info.path.clone(),
                    version: (around.version)(it.layer),
                })
                .collect(),
            seen: seen.filter(|_| form.keep == Keep::View || form.keep.drawn().is_some()),
            map: map.crs.clone(),
            form: form.clone(),
        });
        self.form = Some((of, form));
        self.show_outlook(ui);
        ui.horizontal(|ui| {
            let is_possible = self.is_foretold()
                && matches!(&self.foretold, Some((_, Ok(_))))
                && self.export.is_none();
            let button = egui::Button::new("Export to a file");
            let hint =
                "Writes a new file and adds it to the map. Those of the layers stay as they are";
            let button = ui.add_enabled(is_possible, button).on_hover_text(hint);
            if button.clicked() {
                actions.push(Action::Export);
            }
            if ui.button("Start over").clicked() {
                self.form = None;
            }
        });
        self.show_progress(ui, actions);
    }

    /// Lets the user choose what the new file is made from. Returns it in the order that it is joined in.
    fn show_sources<'a>(&mut self, ui: &mut Ui, rasters: &[Candidate<'a>]) -> Vec<Candidate<'a>> {
        if rasters.len() < 2 {
            self.origin = Origin::One;
        } else {
            choice(ui, "Use:", self.origin.name(), |ui| {
                for origin in Origin::ALL {
                    ui.selectable_value(&mut self.origin, origin, origin.name());
                }
            });
        }
        if self.origin == Origin::One {
            let chosen = rasters.iter().find(|it| Some(it.layer) == self.layer);
            let chosen = *chosen.unwrap_or(&rasters[0]);
            self.layer = Some(chosen.layer);
            choice(ui, "Layer:", chosen.name, |ui| {
                for other in rasters {
                    ui.selectable_value(&mut self.layer, Some(other.layer), other.name);
                }
            });
            return vec![chosen];
        }
        let mut used = Vec::new();
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical()
            .id_salt("layers to join")
            .max_height(height * 8.0)
            .show(ui, |ui| {
                for raster in rasters {
                    let wanted = self.wanted.get(&raster.layer).copied();
                    let mut is_wanted = wanted.unwrap_or_else(|| {
                        raster.is_visible && !self.joined.contains(&raster.info.path)
                    });
                    let text = format!("Use {}", raster.name);
                    if ui.checkbox(&mut is_wanted, text).changed() {
                        self.wanted.insert(raster.layer, is_wanted);
                    }
                    if is_wanted {
                        used.push(*raster);
                    }
                }
            });
        match self.origin {
            Origin::Merged => {
                note(ui, "They cover each other as on the map.");
                used.reverse();
            }
            _ => note(
                ui,
                "The bands of the uppermost come first. Drag layers to change the order.",
            ),
        }
        used
    }

    fn show_area(
        &mut self,
        ui: &mut Ui,
        model: &str,
        form: &mut Form,
        map: &Map,
        actions: &mut Vec<Action>,
    ) {
        let before = form.keep;
        choice(ui, "Keep:", form.keep.name(), |ui| {
            for keep in Keep::ALL {
                ui.selectable_value(&mut form.keep, keep, keep.name());
            }
        });
        if form.keep != before {
            self.drawing = form.keep.drawn().map(Measuring::new);
        }
        match form.keep {
            Keep::Whole | Keep::View => {}
            Keep::Rectangle | Keep::Outline => {
                let hint = match (self.is_drawing(), form.keep) {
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
                    let hint = format!("In the coordinate system of {model}");
                    field(ui, label, text, "", &hint);
                }
            }
            Keep::Polygons => {
                ui.horizontal(|ui| {
                    if ui.button("Choose a file").clicked() {
                        actions.push(Action::ChoosePolygons);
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
        if form.keep == Keep::View && map.crs.is_some() {
            note(ui, "It follows the map until you export.");
        }
    }

    /// `info` is of the file that the result is like where nothing else is chosen, and `model` is what it is called.
    fn show_grid(
        &mut self,
        ui: &mut Ui,
        info: &RasterInfo,
        model: &str,
        form: &mut Form,
        map: &Map,
    ) {
        let same = format!("Same as {model}");
        if let Some(own) = &info.crs {
            let chosen = (form.crs.as_ref()).map_or_else(|| same.clone(), |crs| crs.name.clone());
            let of_map = map.crs.as_ref().filter(|crs| *crs != own);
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
        field(
            ui,
            "Fill gaps:",
            &mut form.fill_gaps,
            "no",
            "Gives pixels without data a value from those around them, up to this many pixels away",
        );
    }

    fn show_outlook(&self, ui: &mut Ui) {
        match &self.foretold {
            Some((_, Ok(outlook))) => {
                note(ui, &outlook_text(outlook));
                if let Some(accuracy) = &outlook.accuracy {
                    match accuracy.metres {
                        Some(_) => note(ui, &accuracy.to_string()),
                        None => warning(ui, &accuracy.to_string()),
                    }
                }
            }
            Some((_, Err(problem))) => warning(ui, problem),
            None => {}
        }
    }

    fn show_progress(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let Some(export) = &self.export else {
            return;
        };
        note(ui, &format!("Exporting from {}", export.name));
        ui.horizontal(|ui| {
            let stop = egui::Button::new("Stop the export").small();
            if ui
                .add_enabled(!export.progress.is_stopping(), stop)
                .clicked()
            {
                actions.push(Action::StopExport);
            }
            ui.add(egui::ProgressBar::new(export.progress.done()).show_percentage());
        });
    }
}

/// A layer that a file can be made from.
#[derive(Clone, Copy)]
struct Candidate<'a> {
    layer: LayerId,
    name: &'a str,
    is_visible: bool,
    info: &'a RasterInfo,
}

fn show_bands(ui: &mut Ui, info: &RasterInfo, form: &mut Form) {
    if form.bands.len() < 2 {
        return;
    }
    let kept = form.bands.iter().filter(|(_, is_kept)| *is_kept).count();
    egui::CollapsingHeader::new(format!("Bands: {kept} of {}", form.bands.len()))
        .id_salt("bands to keep")
        .show(ui, |ui| {
            let mut moved = None;
            let height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical()
                .id_salt("bands")
                .max_height(240.0)
                .show_rows(ui, height, form.bands.len(), |ui, rows| {
                    for place in rows {
                        let (band, is_kept) = &mut form.bands[place];
                        ui.horizontal(|ui| {
                            let button = egui::Button::new("Up").small();
                            let button = ui.add_enabled(place > 0, button);
                            super::panels::name(&button, &format!("Move band {band} up"));
                            if button.clicked() {
                                moved = Some(place);
                            }
                            ui.checkbox(is_kept, format!("Band {}", band_name(info, *band)));
                        });
                    }
                });
            if let Some(place) = moved {
                form.bands.swap(place - 1, place);
            }
        });
}

fn show_numbers(ui: &mut Ui, info: &RasterInfo, origin: Origin, form: &mut Form) {
    let same = match origin {
        Origin::One => "Same as the file",
        _ => "Same as the files",
    };
    let own = info.bands.first().map_or("", |band| &band.data_type);
    let own = Numbers::COMMON.into_iter().find(|it| it.name() == own);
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

fn show_storage(ui: &mut Ui, form: &mut Form) {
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

fn field(ui: &mut Ui, label: &str, text: &mut String, empty: &str, hint: &str) {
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

fn outlook_text(outlook: &Outlook) -> String {
    let digits = |size: f64| {
        let text = format!("{size:.6}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    let (across, down) = (digits(outlook.pixel_width), digits(outlook.pixel_height));
    let size = match across == down {
        true => across,
        false => format!("{across} x {down}"),
    };
    let bands = match outlook.bands {
        1 => "1 band".into(),
        count => format!("{count} bands"),
    };
    format!(
        "{} x {} pixels of {size}, {bands}. {} before compression.",
        outlook.width,
        outlook.height,
        bytes_text(outlook.bytes)
    )
}

fn bytes_text(bytes: u64) -> String {
    let units = ["KB", "MB", "GB", "TB"];
    let mut size = bytes as f64 / 1000.0;
    let mut unit = 0;
    while size >= 1000.0 && unit + 1 < units.len() {
        size /= 1000.0;
        unit += 1;
    }
    format!("{size:.1} {}", units[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outlook_names_sizes_that_can_be_read() {
        let mut outlook = Outlook {
            width: 1200,
            height: 800,
            bands: 3,
            pixel_width: 0.05,
            pixel_height: 0.05,
            bytes: 2_880_000,
            resampling: None,
            accuracy: None,
        };
        assert_eq!(
            outlook_text(&outlook),
            "1200 x 800 pixels of 0.05, 3 bands. 2.9 MB before compression."
        );
        (outlook.pixel_height, outlook.bands) = (10.0, 1);
        outlook.bytes = 7_400_000_000_000_000;
        assert_eq!(
            outlook_text(&outlook),
            "1200 x 800 pixels of 0.05 x 10, 1 band. 7400.0 TB before compression."
        );
    }
}
