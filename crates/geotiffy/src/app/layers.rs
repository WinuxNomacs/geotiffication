//! The panel with the layers, and the window to choose the coordinate system of the map in.

use std::collections::HashMap;
use std::path::PathBuf;

use eframe::egui::{self, Color32, DragAndDrop, Id, RichText, Ui};
use geotiffy_core::{Crs, LayerData, LayerId, Map, RasterInfo, Style, Table, VectorInfo};

use super::basemaps::{self, Basemaps};
use super::editing::{Editor, Step};
use super::jobs::Build;
use super::making::Maker;
use super::panels::name;
use super::vectors::VectorShown;
use super::{Overviews, Shown, legend};

/// What the polygons of a file are for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PolygonsFor {
    /// To keep only what is inside.
    File(Maker),
    Summing,
    Editing,
}

/// What the user asked for. Done once the panels are drawn.
pub enum Action {
    ZoomTo(LayerId),
    ActualSize(LayerId),
    Remove(LayerId),
    Move(LayerId, usize),
    Reload(LayerId),
    BuildAgain(LayerId),
    StopBuilding,
    ChooseCrs,
    UseCrs(Crs),
    GiveUpOpening,
    /// Opens the panel with the style of a layer.
    ShowStyle(LayerId),
    ChangeStyle(LayerId, Box<Style>),
    /// Gives a layer a style that was made for another one.
    UseStyle(LayerId, Box<Style>),
    /// Writes the style beside the file, which opens with it from then on.
    SaveStyle(LayerId),
    SaveStyleAs(LayerId),
    LoadStyle(LayerId),
    /// Gives a layer the style that suits its file, as if nothing had been chosen.
    FirstStyle(LayerId),
    /// Opens the panel to change a layer in.
    ShowEditor(LayerId),
    /// Changes a layer, takes that back or saves it.
    Edit(LayerId, Step),
    /// Asks where to write a new file with the edits of a layer.
    SaveEditsAs(LayerId),
    /// Opens the panel to make a new file from a layer.
    ShowExport(LayerId),
    /// Writes the file that a panel describes.
    Write(Maker),
    /// Opens the panel to look into the values of a layer.
    ShowAnalysis(LayerId),
    /// Puts two layers beside each other, the first one on the left.
    Compare(LayerId, LayerId),
    /// Opens the panel for charts, or closes it where a tool has none.
    ShowChart(bool),
    /// Has the next clicks on the map draw the line of a profile, or the outline of what is summed up.
    Draw,
    /// Closes the numbers that were summed up.
    CloseNumbers,
    /// Asks where to write a table. The name is only suggested, and the sources are never replaced.
    SaveTable {
        table: Box<Table>,
        name: String,
        sources: Vec<PathBuf>,
    },
    /// Asks for a file with polygons.
    ChoosePolygons(PolygonsFor),
    /// Asks for a file with new values for old ones.
    LoadTable,
    /// Finds the ranges of a layer again, in what the map shows now.
    LookAgain(LayerId),
    /// Asks for the file of a layer whose file is missing.
    FindFile(LayerId),
    /// Lets a listed service see which area is looked at, now and for later projects.
    AgreeToBasemap(String),
    /// Opens the window to add the service in that a layer of a project names.
    AddService(LayerId),
    /// Asks for the tiles of a basemap that failed again.
    TryBasemapAgain(LayerId),
}

/// The layer whose name is being changed, and the new name.
pub type Renaming = Option<(LayerId, String)>;

pub struct Panel<'a> {
    pub map: &'a mut Map,
    pub shown: &'a HashMap<LayerId, Shown>,
    pub vectors: &'a HashMap<LayerId, VectorShown>,
    pub basemaps: &'a Basemaps,
    pub building: Option<&'a Build>,
    pub editing: &'a Editor,
    /// Names of files: the one being opened, and those that are next.
    pub opening: Vec<String>,
    /// The styles of the layers that the map does not draw in their own one now.
    pub lent: Vec<(LayerId, Style)>,
    pub renaming: &'a mut Renaming,
    pub actions: &'a mut Vec<Action>,
}

impl Panel<'_> {
    pub fn show(mut self, ui: &mut Ui) {
        for (index, file) in self.opening.iter().enumerate() {
            if index > 0 {
                ui.weak(format!("Next: {file}"));
                continue;
            }
            ui.horizontal(|ui| {
                ui.spinner();
                if ui.small_button("Stop").clicked() {
                    self.actions.push(Action::GiveUpOpening);
                }
                ui.add(egui::Label::new(format!("Opening {file}")).truncate());
            });
        }
        let ids: Vec<LayerId> = self.map.layers().iter().map(|layer| layer.id()).collect();
        if ids.is_empty() {
            if self.opening.is_empty() {
                ui.weak("No layers yet.");
            }
            return;
        }
        for (place, &id) in ids.iter().enumerate() {
            if place > 0 {
                ui.separator();
            }
            let row = ui.push_id(id, |ui| self.row(ui, place, id)).response;
            self.accept_dropped(ui, &row, place);
        }
    }

    fn row(&mut self, ui: &mut Ui, place: usize, id: LayerId) {
        let is_last = place + 1 == self.map.layers().len();
        let crs = match basemaps::is_bare(self.map) {
            true => self.map.crs().or(basemaps::mercator()).cloned(),
            false => self.map.crs().cloned(),
        };
        let others = self.map.layers().iter().filter(|layer| layer.id() != id);
        let others = others.filter(|layer| matches!(layer.data, LayerData::Raster(_)));
        let others: Vec<_> = others.map(|it| (it.id(), it.name.clone())).collect();
        let Some(layer) = self.map.layer_mut(id) else {
            return;
        };
        let is_missing = matches!(layer.data, LayerData::Missing(_));
        let is_raster = matches!(layer.data, LayerData::Raster(_));
        let is_vector = matches!(layer.data, LayerData::Vector(_));
        ui.horizontal(|ui| {
            let handle = Id::unique(("handle", id));
            ui.dnd_drag_source(handle, id, show_handle)
                .response
                .on_hover_text("Drag to change the order");
            let label = format!("Show {}", layer.name);
            let check = ui.checkbox(&mut layer.is_visible, "");
            check.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::CheckBox, true, layer.is_visible, &label)
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let menu = ui.menu_button("...", |ui| {
                    let up = place.checked_sub(1).map(|place| Action::Move(id, place));
                    let down = (!is_last).then_some(Action::Move(id, place + 1));
                    let file = is_raster.then_some(id);
                    let any_file = (is_raster || is_vector).then_some(id);
                    let has_file = is_raster || is_missing || is_vector;
                    // What works on pixels is not offered for points, lines and polygons.
                    let for_vectors = [
                        "Zoom to layer",
                        "Move up",
                        "Move down",
                        "Reload",
                        "Remove from the map",
                    ];
                    for (text, action) in [
                        ("Find the file", is_missing.then_some(Action::FindFile(id))),
                        ("Zoom to layer", any_file.map(Action::ZoomTo)),
                        ("Actual size", file.map(Action::ActualSize)),
                        ("Style", file.map(Action::ShowStyle)),
                        ("Analyse", file.map(Action::ShowAnalysis)),
                        ("Edit", file.map(Action::ShowEditor)),
                        ("Export", file.map(Action::ShowExport)),
                        ("Move up", up),
                        ("Move down", down),
                        ("Reload", any_file.map(Action::Reload)),
                        ("Remove from the map", Some(Action::Remove(id))),
                    ] {
                        let is_for_files =
                            !["Move up", "Move down", "Remove from the map"].contains(&text);
                        if is_vector && !for_vectors.contains(&text) {
                            continue;
                        }
                        if (text == "Find the file" && !is_missing) || (is_for_files && !has_file) {
                            continue;
                        }
                        if text == "Edit" {
                            ui.add_enabled_ui(!others.is_empty(), |ui| {
                                ui.menu_button("Compare with", |ui| {
                                    for (other, name) in &others {
                                        if ui.button(name).clicked() {
                                            self.actions.push(Action::Compare(id, *other));
                                            ui.close();
                                        }
                                    }
                                });
                            });
                        }
                        let button = egui::Button::new(text);
                        if ui.add_enabled(action.is_some(), button).clicked() {
                            self.actions.extend(action);
                            ui.close();
                        }
                    }
                    if ui.button("Rename").clicked() {
                        *self.renaming = Some((id, layer.name.clone()));
                        ui.close();
                    }
                });
                name(&menu.response, &format!("More for {}", layer.name));
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    show_name(ui, id, &mut layer.name, self.renaming);
                });
            });
        });
        let mut percent = layer.opacity * 100.0;
        let slider = egui::Slider::new(&mut percent, 0.0..=100.0)
            .suffix(" %")
            .fixed_decimals(0);
        if ui.add(slider).on_hover_text("Opacity").changed() {
            layer.opacity = percent / 100.0;
        }
        match &layer.data {
            LayerData::Raster(raster) => {
                let text = RichText::new(summary(&raster.info)).weak().small();
                ui.add(egui::Label::new(text).wrap())
                    .on_hover_text(raster.info.path.display().to_string());
                let lent = self.lent.iter().find(|(layer, _)| *layer == id);
                let style = lent.map_or(&raster.style, |(_, style)| style);
                legend::show(ui, &raster.info, style);
            }
            LayerData::Missing(missing) => {
                warning(ui, &format!("Not shown: {}", missing.reason));
                let text = RichText::new(missing.file.display().to_string())
                    .weak()
                    .small();
                ui.add(egui::Label::new(text).wrap());
                if ui.small_button("Find the file").clicked() {
                    self.actions.push(Action::FindFile(id));
                }
            }
            LayerData::Basemap(basemap) => {
                let service = &basemap.service;
                basemaps::show_row(ui, id, service, self.basemaps, crs.as_ref(), self.actions);
            }
            LayerData::Vector(vector) => {
                ui.horizontal(|ui| {
                    let [red, green, blue] = vector.style.colour;
                    let size = egui::vec2(12.0, 12.0);
                    let (place, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let colour = Color32::from_rgb(red, green, blue);
                    ui.painter().rect_filled(place, 2.0, colour);
                    let text = RichText::new(vector_summary(&vector.info)).weak().small();
                    ui.add(egui::Label::new(text).wrap())
                        .on_hover_text(vector.info.path.display().to_string());
                });
                let is_placed_as_the_map = vector.crs().is_none() && crs.is_some();
                if let Some(shown) = self.vectors.get(&id) {
                    match &shown.placed {
                        Err(reason) => warning(ui, &format!("Not shown: {reason}")),
                        Ok(placed) if placed.missing() > 0 => {
                            let missing = placed.missing();
                            warning(
                                ui,
                                &format!(
                                    "{missing} of its features are not shown: the coordinate system of the map cannot \
                                     show them."
                                ),
                            );
                        }
                        Ok(_) => {}
                    }
                    if is_placed_as_the_map {
                        note(
                            ui,
                            "The file names no coordinate system. It is placed as if it had that of the map.",
                        );
                    }
                    if let Some(problem) = &shown.problem {
                        warning(ui, problem);
                        if ui.small_button("Reload").clicked() {
                            self.actions.push(Action::Reload(id));
                        }
                    }
                }
            }
            _ => {}
        }
        if let Some(shown) = self.shown.get(&id) {
            self.notes(ui, id, shown, crs.is_some());
        }
    }

    /// What is unusual about a layer, and what can be done about it.
    fn notes(&mut self, ui: &mut Ui, id: LayerId, shown: &Shown, has_map_crs: bool) {
        if let Some(mark) = self.editing.mark(id) {
            note(ui, mark);
        }
        // New overviews would change the file that the edits are for.
        let can_build = !self.editing.has_steps(id);
        let build = |ui: &mut Ui, text: &str| {
            ui.add_enabled(can_build, egui::Button::new(text).small())
                .on_disabled_hover_text(
                    "Not while its edits can be taken back. Save them, and reload the layer first.",
                )
                .clicked()
        };
        if let Err(reason) = &shown.position {
            warning(ui, &format!("Not shown: {reason}"));
        }
        if !shown.has_position {
            note(
                ui,
                "The file does not say where it lies. Its top left corner is at 0, 0.",
            );
        } else if !shown.has_crs && has_map_crs {
            note(
                ui,
                "The file names no coordinate system. It is placed as if it had that of the map.",
            );
        }
        if let Some(problem) = &shown.problem {
            warning(ui, problem);
            if ui.small_button("Reload").clicked() {
                self.actions.push(Action::Reload(id));
            }
        }
        if let Some(problem) = &shown.style_problem {
            warning(ui, &format!("Shown in its first look: {problem}"));
        }
        match &shown.overviews {
            Overviews::Fine => {}
            Overviews::Asked => match self.building.filter(|build| build.layer == id) {
                Some(build) => {
                    note(
                        ui,
                        "Building overviews. Until then it may be shown roughly.",
                    );
                    ui.horizontal(|ui| {
                        let stop = egui::Button::new("Stop").small();
                        if ui
                            .add_enabled(!build.progress.is_stopping(), stop)
                            .clicked()
                        {
                            self.actions.push(Action::StopBuilding);
                        }
                        ui.add(egui::ProgressBar::new(build.progress.done()).show_percentage());
                    });
                }
                None => {
                    note(ui, "Its overviews are built after those of another layer.");
                }
            },
            Overviews::Temporary(reason) => {
                note(
                    ui,
                    &format!("Its overviews are deleted when the window closes: {reason}"),
                );
            }
            Overviews::Missing(reason) => {
                warning(
                    ui,
                    &format!("Without overviews it is shown slowly or roughly: {reason}"),
                );
                if build(ui, "Build overviews") {
                    self.actions.push(Action::BuildAgain(id));
                }
            }
            Overviews::Old => {
                warning(
                    ui,
                    "The file has changed since its overviews were built, so they may show what it held before.",
                );
                if build(ui, "Build them again") {
                    self.actions.push(Action::BuildAgain(id));
                }
            }
        }
    }

    /// Moves a layer that is dropped on this row, above or below it.
    fn accept_dropped(&mut self, ui: &Ui, row: &egui::Response, place: usize) {
        let context = ui.ctx();
        let (Some(dragged), Some(pointer)) = (
            DragAndDrop::payload::<LayerId>(context),
            context.pointer_interact_pos(),
        ) else {
            return;
        };
        if !row.rect.expand2(egui::vec2(0.0, 4.0)).contains(pointer) {
            return;
        }
        let is_above = pointer.y < row.rect.center().y;
        let line = if is_above {
            row.rect.top()
        } else {
            row.rect.bottom()
        };
        let stroke = egui::Stroke::new(2.0, ui.visuals().selection.stroke.color);
        ui.painter().hline(row.rect.x_range(), line, stroke);
        if context.input(|input| input.pointer.any_released()) {
            let gap = place + usize::from(!is_above);
            let from = (self.map.layers().iter()).position(|layer| layer.id() == *dragged);
            if let Some(from) = from {
                // The place it has once it is taken out of its old one.
                let to = if from < gap { gap - 1 } else { gap };
                self.actions.push(Action::Move(*dragged, to));
            }
            DragAndDrop::clear_payload(context);
        }
    }
}

/// Two columns of dots: something to drag by.
fn show_handle(ui: &mut Ui) {
    let size = egui::vec2(10.0, 16.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let colour = ui.visuals().weak_text_color();
    for x in [-2.5, 2.5] {
        for y in [-5.0, 0.0, 5.0] {
            let dot = rect.center() + egui::vec2(x, y);
            ui.painter().circle_filled(dot, 1.2, colour);
        }
    }
}

/// The name of a layer, or a field to change it in.
fn show_name(ui: &mut Ui, id: LayerId, layer_name: &mut String, renaming: &mut Renaming) {
    let Some((_, text)) = renaming.as_mut().filter(|(renamed, _)| *renamed == id) else {
        let text = RichText::new(layer_name.as_str()).strong();
        let label = egui::Label::new(text)
            .truncate()
            .sense(egui::Sense::click());
        let label = ui.add(label).on_hover_text("Double-click to rename");
        if label.double_clicked() {
            *renaming = Some((id, layer_name.clone()));
        }
        return;
    };
    let edit = ui.add(egui::TextEdit::singleline(text).id(Id::unique(("name", id))));
    if edit.lost_focus() {
        let is_given_up = ui.input(|input| input.key_pressed(egui::Key::Escape));
        if !is_given_up && !text.trim().is_empty() {
            *layer_name = text.trim().to_owned();
        }
        *renaming = None;
    } else if !edit.has_focus() {
        edit.request_focus();
    }
}

pub fn note(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).small()).wrap());
}

pub fn warning(ui: &mut Ui, text: &str) {
    let colour = match ui.visuals().dark_mode {
        true => Color32::from_rgb(255, 180, 90),
        false => Color32::from_rgb(160, 80, 0),
    };
    ui.add(egui::Label::new(RichText::new(text).small().color(colour)).wrap());
}

/// The kind of file, how many features of which kinds, and the coordinate system.
fn vector_summary(info: &VectorInfo) -> String {
    let crs = match &info.crs {
        Some(crs) => crs.name.as_str(),
        None => "no coordinate system",
    };
    let features = match info.features {
        1 => "1 feature".to_owned(),
        count => format!("{count} features"),
    };
    let kinds: Vec<String> = [
        (info.points, "points"),
        (info.lines, "lines"),
        (info.polygons, "polygons"),
    ]
    .iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, kind)| match *count == info.features {
        // All of them: a file of nothing but lines says so in a word.
        true => (*kind).to_owned(),
        false => format!("{count} with {kind}"),
    })
    .collect();
    let mut parts = vec![info.format.to_owned(), features];
    parts.extend(kinds);
    parts.push(crs.to_owned());
    parts.join(", ")
}

fn summary(info: &RasterInfo) -> String {
    let crs = match &info.crs {
        Some(crs) => crs.name.as_str(),
        None => "no coordinate system",
    };
    let bands = match info.bands.len() {
        1 => "1 band".into(),
        count => format!("{count} bands"),
    };
    format!("{} x {} pixels, {bands}, {crs}", info.width, info.height)
}

/// The window to choose a coordinate system in.
pub struct CrsChoice {
    /// Those of the layers, and two that are used everywhere.
    known: Vec<Crs>,
    code: String,
    problem: Option<String>,
}

impl CrsChoice {
    pub fn new(map: &Map) -> Self {
        let of_layers = map
            .layers()
            .iter()
            .filter_map(|layer| layer.data.crs().cloned());
        let common = [4326, 3857]
            .into_iter()
            .filter_map(|code| Crs::from_epsg(code).ok());
        let mut known: Vec<Crs> = Vec::new();
        for crs in of_layers.chain(common) {
            let is_new = |other: &Crs| (other.epsg, &other.name) != (crs.epsg, &crs.name);
            if known.iter().all(is_new) {
                known.push(crs);
            }
        }
        CrsChoice {
            known,
            code: String::new(),
            problem: None,
        }
    }

    /// Whether the window stays open.
    pub fn show(&mut self, context: &egui::Context, map: &Map, actions: &mut Vec<Action>) -> bool {
        let mut is_open = true;
        let mut chosen = None;
        egui::Window::new("Coordinate system")
            .open(&mut is_open)
            .collapsible(false)
            .resizable(false)
            .default_width(320.0)
            .show(context, |ui| {
                for crs in &self.known {
                    let text = match crs.epsg {
                        Some(code) => format!("{} (EPSG:{code})", crs.name),
                        None => crs.name.clone(),
                    };
                    if ui.radio(map.crs() == Some(crs), text).clicked() {
                        chosen = Some(crs.clone());
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let label = ui.label("EPSG code:");
                    let edit = egui::TextEdit::singleline(&mut self.code).desired_width(80.0);
                    let edit = ui.add(edit).labelled_by(label.id);
                    let is_entered =
                        edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    if ui.button("Use").clicked() || is_entered {
                        match self.code.trim().trim_start_matches("EPSG:").parse() {
                            Ok(code) => match Crs::from_epsg(code) {
                                Ok(crs) => chosen = Some(crs),
                                Err(error) => self.problem = Some(error.to_string()),
                            },
                            Err(_) => {
                                self.problem = Some("A code is a number, such as 25832".into());
                            }
                        }
                    }
                });
                if let Some(problem) = &self.problem {
                    warning(ui, problem);
                }
            });
        let is_chosen = chosen.is_some();
        actions.extend(chosen.map(Action::UseCrs));
        is_open && !is_chosen
    }
}
