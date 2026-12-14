//! The panel to change a layer in: its pixels, and what its file says about itself. Edits show on the map at once, and get
//! into the file when the user saves them.

mod about;
mod window;
mod work;

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eframe::egui::{self, Ui};
use geotiffy_core::{Change, Crs, Cut, Edit, Editing, LayerId, RasterInfo, Saving, Spot};

use super::jobs::Opened;
use super::layers::{Action, PolygonsFor, note, warning};
use super::making::{Polygons, field};
use super::measuring::{Kind, Measuring};
use super::panels::name_field;
use super::sources::{Candidate, Pick};
use super::styling::{band_name, choice};
use about::About;
use work::{Known, Outcome, Working};
pub use work::{Place, Step};

/// Which pixels are changed.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Where {
    Pixel,
    Rectangle,
    Outline,
    Polygons,
    Everything,
}

impl Where {
    const ALL: [Where; 5] = [
        Where::Pixel,
        Where::Rectangle,
        Where::Outline,
        Where::Polygons,
        Where::Everything,
    ];

    fn name(self) -> &'static str {
        match self {
            Where::Pixel => "The pixel that you click",
            Where::Rectangle => "A drawn rectangle",
            Where::Outline => "A drawn outline",
            Where::Polygons => "The polygons of a file",
            Where::Everything => "Everything",
        }
    }

    fn drawn(self) -> Option<Kind> {
        match self {
            Where::Rectangle => Some(Kind::Rectangle),
            Where::Outline => Some(Kind::Area),
            _ => None,
        }
    }
}

/// The edits to one layer.
#[derive(Default)]
struct Edits {
    /// Away while a thread works with it.
    editing: Option<Box<Editing>>,
    known: Option<Known>,
    saving: Option<Saving>,
    working: Option<Working>,
    /// What the last step did, or why it failed.
    said: Option<Result<String, String>>,
    about: Option<About>,
    /// They are in another file, so that nothing is lost without them.
    is_kept: bool,
    /// The file is not the one that it was when editing began.
    was_saved: bool,
}

impl Edits {
    /// Whether something can be taken back or made again, or is about to.
    fn has_steps(&self) -> bool {
        let has_steps = |known: &Known| known.can_undo || known.can_redo;
        self.known.as_ref().is_some_and(has_steps)
            || self.working.as_ref().is_some_and(|working| !working.begins)
    }

    fn has_unsaved(&self) -> bool {
        self.known.as_ref().is_some_and(|known| known.has_unsaved)
    }
}

/// What became of a step.
pub struct Finished {
    pub layer: LayerId,
    pub opened: Option<Opened>,
    /// A new file that holds the edits too.
    pub saved_as: Option<std::path::PathBuf>,
    /// The file was replaced.
    pub is_saved: bool,
    /// It was to write a file.
    pub saves: bool,
    /// The threads that draw have been told to close the file.
    pub was_closed: bool,
}

pub struct Editor {
    pick: Pick,
    place: Where,
    /// What is drawn on the map to be changed.
    pub drawing: Option<Measuring>,
    polygons: Option<Polygons>,
    /// The layer that the values are for.
    layer: Option<LayerId>,
    has_no_data: bool,
    /// For each band whether it changes, and to what.
    values: Vec<(bool, String)>,
    keep_old: bool,
    edits: HashMap<LayerId, Edits>,
}

impl Editor {
    pub fn new() -> Self {
        Editor {
            pick: Pick::default(),
            place: Where::Pixel,
            drawing: None,
            polygons: None,
            layer: None,
            has_no_data: false,
            values: Vec::new(),
            keep_old: false,
            edits: HashMap::new(),
        }
    }

    pub fn choose(&mut self, layer: LayerId) {
        self.pick.layer = Some(layer);
    }

    /// The layer that the panel is about.
    pub fn chosen<'a, 'b>(&self, rasters: &'a [Candidate<'b>]) -> Option<&'a Candidate<'b>> {
        self.pick.chosen(rasters, None)
    }

    pub fn use_polygons(&mut self, polygons: Polygons) {
        self.polygons = Some(polygons);
    }

    /// Whether clicks on the map belong to the drawing.
    pub fn is_drawing(&self) -> bool {
        (self.drawing.as_ref()).is_some_and(|drawing| !drawing.is_finished())
    }

    /// Another tool is used on the map, or the panel is closed.
    pub fn stop_drawing(&mut self) {
        if self.is_drawing() {
            self.drawing = None;
        }
    }

    /// Nothing is known about the layer yet, not even that it cannot be edited.
    pub fn is_new(&self, layer: LayerId) -> bool {
        !self.edits.contains_key(&layer)
    }

    /// Whether there is something to take back, to make again, or on its way.
    pub fn has_steps(&self, layer: LayerId) -> bool {
        self.edits.get(&layer).is_some_and(Edits::has_steps)
    }

    /// Whether edits would be lost with the layer.
    pub fn is_at_risk(&self, layer: LayerId) -> bool {
        self.edits.get(&layer).is_some_and(|edits| {
            let is_changing = |working: &Working| !working.begins && !working.saves;
            edits.has_unsaved() && !edits.is_kept || edits.working.as_ref().is_some_and(is_changing)
        })
    }

    /// Whether the edits of a layer can get into its own file now.
    pub fn can_save(&self, layer: LayerId) -> bool {
        self.edits.get(&layer).is_some_and(|edits| {
            edits.has_unsaved()
                && edits.editing.is_some()
                && edits.saving.is_some_and(|saving| saving.can_replace)
        })
    }

    pub fn can_undo(&self, layer: LayerId) -> bool {
        self.can(layer, |known| known.can_undo)
    }

    pub fn can_redo(&self, layer: LayerId) -> bool {
        self.can(layer, |known| known.can_redo)
    }

    fn can(&self, layer: LayerId, what: impl Fn(&Known) -> bool) -> bool {
        self.edits
            .get(&layer)
            .is_some_and(|edits| edits.editing.is_some() && edits.known.as_ref().is_some_and(what))
    }

    pub fn is_saving(&self) -> bool {
        (self.edits.values()).any(|edits| edits.working.as_ref().is_some_and(|it| it.saves))
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        (self.edits.values()).all(|edits| edits.working.is_none())
    }

    pub fn saving_step(&self) -> Step {
        Step::Save {
            keep_old: self.keep_old,
        }
    }

    /// What the panel with the layers says about one.
    pub fn mark(&self, layer: LayerId) -> Option<&'static str> {
        let edits = self.edits.get(&layer)?;
        edits.has_unsaved().then_some(match edits.is_kept {
            true => "Edited. The edits are saved in another file, not in this one.",
            false => "Edited, and not saved yet.",
        })
    }

    /// Gives the edits of a layer up. Says whether its file has been replaced since editing began.
    pub fn forget(&mut self, layer: LayerId) -> bool {
        let Some(edits) = self.edits.remove(&layer) else {
            return false;
        };
        if let Some(working) = &edits.working {
            working.progress.stop();
        }
        edits.was_saved
    }

    /// The file has changed. Where nothing has been edited, what is known about it is found out again.
    pub fn forget_unedited(&mut self, layer: LayerId) {
        if !self.has_steps(layer) {
            self.forget(layer);
        }
    }

    /// Takes a step, unless another one is being taken.
    pub fn start(&mut self, context: &egui::Context, layer: LayerId, step: Step, place: Place) {
        let edits = self.edits.entry(layer).or_default();
        if edits.working.is_some() || edits.editing.is_none() && !matches!(step, Step::Begin) {
            return;
        }
        edits.said = None;
        let editing = edits.editing.take();
        edits.working = Some(Working::start(context, editing, step, place));
    }

    pub fn receive(&mut self, context: &egui::Context) -> Vec<Finished> {
        let mut finished = Vec::new();
        for (&layer, edits) in &mut self.edits {
            let Some(working) = edits.working.take() else {
                continue;
            };
            let done = match working.job.result() {
                None => {
                    // So that the bar moves.
                    context.request_repaint_after(Duration::from_millis(100));
                    edits.working = Some(working);
                    continue;
                }
                Some(Some(done)) => done,
                Some(None) => {
                    // The thread had the edits.
                    edits.known = None;
                    edits.said = Some(Err("This stopped unexpectedly".into()));
                    continue;
                }
            };
            if let Some((editing, known)) = done.editing {
                match &mut edits.about {
                    Some(about) => about.follow(&known.description),
                    None => edits.about = Some(About::new(&known.description)),
                }
                (edits.editing, edits.known) = (Some(editing), Some(known));
            }
            if done.saving.is_some() {
                edits.saving = done.saving;
            }
            let mut result = Finished {
                layer,
                opened: done.opened,
                saved_as: None,
                is_saved: false,
                saves: working.saves,
                was_closed: done.was_closed,
            };
            edits.said = match done.outcome {
                Ok(Outcome::Nothing) => None,
                Ok(Outcome::Changed(text)) => {
                    edits.is_kept = false;
                    Some(Ok(text))
                }
                Ok(Outcome::Saved(text)) => {
                    (edits.was_saved, result.is_saved) = (true, true);
                    Some(Ok(text))
                }
                Ok(Outcome::SavedAs(file)) => {
                    edits.is_kept = true;
                    let text = format!("Saved {}.", file.display());
                    result.saved_as = Some(file);
                    Some(Ok(text))
                }
                Err(problem) if working.saves => Some(Err(format!(
                    "{problem}. The edits are still there. \"Save as\" writes them to another file."
                ))),
                Err(problem) => Some(Err(problem)),
            };
            finished.push(result);
        }
        finished
    }

    /// Stops what is being done, and waits until nothing half-done is left.
    pub fn close(&mut self) {
        for edits in self.edits.values() {
            if let Some(working) = &edits.working {
                working.progress.stop();
            }
        }
        for edits in self.edits.values() {
            if let Some(working) = &edits.working
                // That has nothing to delete, and the dialog can stay open for long.
                && !working.is_asking.load(Ordering::Relaxed)
            {
                working.job.wait(Duration::from_secs(10));
            }
        }
        self.edits.clear();
    }

    /// `clicked` is the pixel of a layer where the map was clicked last, and `blocked` says why a layer cannot be edited now.
    pub fn show<'a>(
        &mut self,
        ui: &mut Ui,
        rasters: &[Candidate],
        clicked: impl Fn(LayerId) -> Option<(usize, usize)>,
        blocked: impl Fn(LayerId) -> Option<&'a str>,
        map: Option<&Crs>,
        actions: &mut Vec<Action>,
    ) {
        if rasters.is_empty() {
            ui.weak("No layers yet.");
            return;
        }
        self.pick.choose_layer(ui, "Layer:", rasters, None);
        let Some(raster) = self.pick.chosen(rasters, None) else {
            return;
        };
        let layer = raster.layer();
        if let Some(reason) = blocked(layer) {
            note(ui, reason);
            return;
        }
        let Some(edits) = self.edits.get(&layer) else {
            ui.spinner();
            return;
        };
        if edits.known.is_none() {
            match &edits.said {
                Some(Err(problem)) => warning(ui, &format!("It cannot be edited: {problem}")),
                _ => {
                    ui.spinner();
                }
            }
            return;
        }
        self.show_saving(ui, layer, actions);
        ui.separator();
        self.show_pixels(ui, raster, clicked(layer), map, actions);
        ui.separator();
        ui.strong("What the file says");
        let Some(edits) = self.edits.get_mut(&layer) else {
            return;
        };
        let is_possible = edits.editing.is_some();
        if let Some(about) = &mut edits.about
            && let Some((description, change_pixels)) = about.show(ui, is_possible)
        {
            let step = Step::Describe(Box::new(description), change_pixels);
            actions.push(Action::Edit(layer, step));
        }
    }

    /// The buttons for what has been done, and how far the current step is.
    fn show_saving(&mut self, ui: &mut Ui, layer: LayerId, actions: &mut Vec<Action>) {
        let (can_undo, can_redo) = (self.can_undo(layer), self.can_redo(layer));
        let can_save = self.can_save(layer);
        let edits = &self.edits[&layer];
        let is_free = edits.editing.is_some();
        ui.horizontal_wrapped(|ui| {
            let mut button = |text: &str, is_possible: bool, hint: &str, action: Action| {
                let button = ui.add_enabled(is_possible, egui::Button::new(text));
                if button.on_hover_text(hint).clicked() {
                    actions.push(action);
                }
            };
            let edit = |step| Action::Edit(layer, step);
            button("Undo", can_undo, "Ctrl+Z", edit(Step::Undo));
            button("Redo", can_redo, "Ctrl+Y", edit(Step::Redo));
            let save = Step::Save {
                keep_old: self.keep_old,
            };
            let hint = "Replaces the file, once the new one is complete and checked (Ctrl+S)";
            button("Save", can_save, hint, edit(save));
            let hint = "Writes a new GeoTIFF file with the edits";
            button("Save as", is_free, hint, Action::SaveEditsAs(layer));
        });
        if let Some(saving) = edits.saving {
            if saving.can_replace {
                let hint = "Beside the new one, with .old in its name";
                ui.checkbox(&mut self.keep_old, "Keep the old file")
                    .on_hover_text(hint);
            } else {
                note(
                    ui,
                    "Only GeoTIFF files can be changed. \"Save as\" makes one with the edits.",
                );
            }
            if saving.is_lossy {
                note(
                    ui,
                    "The file is a JPEG inside: when it is saved, a little detail is lost close to changed pixels.",
                );
            }
            if saving.loses_layout {
                note(
                    ui,
                    "When it is saved, it is not cloud-optimized any more. Export makes one that is.",
                );
            }
        }
        if let Some(working) = &edits.working {
            let is_waiting = working.is_waiting.load(Ordering::Relaxed);
            note(
                ui,
                match is_waiting {
                    true => "Waiting until nothing else reads the file, such as an export",
                    false => working.doing,
                },
            );
            ui.horizontal(|ui| {
                let stop = egui::Button::new("Stop the edit").small();
                let is_running = !working.progress.is_stopping();
                if ui.add_enabled(is_running, stop).clicked() {
                    working.progress.stop();
                }
                ui.add(egui::ProgressBar::new(working.progress.done()).show_percentage());
            });
        }
        match &edits.said {
            Some(Ok(text)) => note(ui, text),
            Some(Err(problem)) => warning(ui, problem),
            None => {}
        }
    }

    fn show_pixels(
        &mut self,
        ui: &mut Ui,
        raster: &Candidate,
        clicked: Option<(usize, usize)>,
        map: Option<&Crs>,
        actions: &mut Vec<Action>,
    ) {
        let layer = raster.layer();
        let bands = bands(raster.info);
        if self.layer != Some(layer) || self.values.len() != bands.len() {
            self.layer = Some(layer);
            self.values = vec![(true, String::new()); bands.len()];
        }
        ui.strong("Pixels");
        let spot = self.show_spot(ui, clicked, map, actions);
        let new = match self.has_no_data {
            true => "No data",
            false => "A value",
        };
        choice(ui, "They get:", new, |ui| {
            ui.selectable_value(&mut self.has_no_data, false, "A value");
            ui.selectable_value(&mut self.has_no_data, true, "No data");
        });
        self.show_values(ui, raster.info, &bands);
        let edit = spot.and_then(|spot| Ok((spot, self.change(&bands)?)));
        if let Err(missing) = &edit {
            note(ui, missing);
        }
        let is_possible = edit.is_ok() && self.edits[&layer].editing.is_some();
        let button = egui::Button::new("Change the pixels");
        if ui.add_enabled(is_possible, button).clicked()
            && let Ok((spot, (bands, change))) = edit
        {
            let polygons = || self.polygons.as_ref().map(Polygons::cut);
            if let Some(spot) = spot.or_else(|| Some(Spot::Inside(polygons()?))) {
                let edit = Edit {
                    spot,
                    bands,
                    change,
                };
                actions.push(Action::Edit(layer, Step::Change(edit)));
            }
        }
    }

    /// Lets the user choose which pixels change. Returns them, or what is still missing. `Ok(None)` stands for the polygons of
    /// the file, which can have millions of corners.
    fn show_spot(
        &mut self,
        ui: &mut Ui,
        clicked: Option<(usize, usize)>,
        map: Option<&Crs>,
        actions: &mut Vec<Action>,
    ) -> Result<Option<Spot>, &'static str> {
        let before = self.place;
        choice(ui, "Change:", self.place.name(), |ui| {
            for place in Where::ALL {
                ui.selectable_value(&mut self.place, place, place.name());
            }
        });
        if self.place != before {
            self.drawing = self.place.drawn().map(Measuring::new);
        }
        match self.place {
            Where::Everything => Ok(Some(Spot::Everywhere)),
            Where::Pixel => {
                let (column, row) = clicked.ok_or("Click on a pixel of the layer on the map.")?;
                note(ui, &format!("Column {column} and row {row}."));
                Ok(Some(Spot::Pixel { column, row }))
            }
            Where::Polygons => {
                ui.horizontal(|ui| {
                    if ui.button("Choose a file").clicked() {
                        actions.push(Action::ChoosePolygons(PolygonsFor::Editing));
                    }
                    if let Some(polygons) = &self.polygons {
                        ui.add(egui::Label::new(polygons.name()).truncate())
                            .on_hover_text(polygons.file().display().to_string());
                    }
                });
                match self.polygons {
                    Some(_) => Ok(None),
                    None => Err("Choose a GeoJSON file or a Shapefile."),
                }
            }
            Where::Rectangle | Where::Outline => {
                if self.is_drawing() {
                    return Err(match self.place {
                        Where::Rectangle => "Click on two opposite corners on the map.",
                        _ => {
                            "Click around it on the map, and double-click or press Enter to finish."
                        }
                    });
                }
                let text = match self.drawing {
                    Some(_) => "Draw again",
                    None => "Draw it on the map",
                };
                if ui.button(text).clicked() {
                    self.drawing = self.place.drawn().map(Measuring::new);
                }
                let Some(drawing) = &self.drawing else {
                    return Err("Draw it on the map first.");
                };
                if drawing.crosses_itself() {
                    warning(ui, "The outline crosses itself.");
                }
                let shape = drawing.shape();
                Ok(Some(Spot::Inside(Cut {
                    shape: shape.ok_or("An outline takes three corners or more.")?,
                    crs: map.cloned(),
                })))
            }
        }
    }

    /// What the bands get, and which of them when there are several.
    fn show_values(&mut self, ui: &mut Ui, info: &RasterInfo, bands: &[usize]) {
        let hint = "As a click on the map shows it, with the scale and the offset of the band";
        if bands.len() == 1 {
            if !self.has_no_data {
                field(ui, "Value:", &mut self.values[0].1, "", hint);
            }
            return;
        }
        for (&band, (is_changed, value)) in bands.iter().zip(&mut self.values) {
            ui.horizontal(|ui| {
                let text = format!("Change {}", band_name(info, band));
                ui.checkbox(is_changed, text);
                if !self.has_no_data && *is_changed {
                    let edit = egui::TextEdit::singleline(value).desired_width(f32::INFINITY);
                    let edit = ui.add(edit).on_hover_text(hint);
                    name_field(&edit, &format!("Value of band {band}"), value);
                }
            });
        }
    }

    /// The bands that change, and how. Or what is still missing.
    fn change(&self, bands: &[usize]) -> Result<(Vec<usize>, Change), &'static str> {
        let changed: Vec<(usize, &str)> = (bands.iter().zip(&self.values))
            .filter(|(_, (is_changed, _))| *is_changed)
            .map(|(band, (_, value))| (*band, value.trim()))
            .collect();
        if changed.is_empty() {
            return Err("Choose at least one band.");
        }
        let numbers: Vec<usize> = changed.iter().map(|(band, _)| *band).collect();
        if self.has_no_data {
            return Ok((numbers, Change::NoData));
        }
        if changed.iter().any(|(_, text)| text.is_empty()) {
            return Err("Type the new value.");
        }
        let values = changed.iter().map(|(_, text)| text.parse().ok());
        let values: Option<Vec<f64>> = values.collect();
        let values = values.ok_or("The new value has to be a number.")?;
        Ok((numbers, Change::Values(values)))
    }
}

/// Those that hold values. The one that says how opaque a pixel is follows them.
fn bands(info: &RasterInfo) -> Vec<usize> {
    let all = 1..=info.bands.len();
    let bands: Vec<usize> = all
        .filter(|band| Some(*band) != info.opacity_band)
        .collect();
    match bands.is_empty() {
        true => vec![1],
        false => bands,
    }
}
