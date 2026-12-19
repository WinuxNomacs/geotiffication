//! The panel to change a layer in: its pixels, and what its file says about itself. Edits show on the map at once, and get
//! into the file when the user saves them.

mod about;
mod window;
mod work;

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eframe::egui::{self, Key, Modifiers, Ui};

use super::canvas::shortcut;
use geotiffy_core::{Change, Crs, Cut, Edit, Editing, LayerId, RasterInfo, Saving, Spot};

use super::jobs::Opened;
use super::layers::{Action, PolygonsFor, note, warning};
use super::making::{Polygons, USUAL_SMOOTHING, field, radius_of_smoothing, smoothing_of_filled};
use super::measuring::{Kind, Measuring};
use super::panels::name_field;
use super::sources::{Candidate, Pick};
use super::styling::{band_name, choice, steady};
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
    Brush,
    Everything,
}

impl Where {
    const ALL: [Where; 6] = [
        Where::Pixel,
        Where::Rectangle,
        Where::Outline,
        Where::Polygons,
        Where::Brush,
        Where::Everything,
    ];

    fn name(self) -> &'static str {
        match self {
            Where::Pixel => "The pixel that you click",
            Where::Rectangle => "A drawn rectangle",
            Where::Outline => "A drawn outline",
            Where::Polygons => "The polygons of a file",
            Where::Brush => "A brush",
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

/// What the chosen pixels become.
#[derive(Debug, Clone, Copy, PartialEq)]
enum How {
    Value,
    NoData,
    Fill,
    Raise,
    Multiply,
    Smooth,
}

impl How {
    const ALL: [How; 6] = [
        How::Value,
        How::NoData,
        How::Fill,
        How::Raise,
        How::Multiply,
        How::Smooth,
    ];

    fn name(self) -> &'static str {
        match self {
            How::Value => "Set to a value",
            How::NoData => "Set to no data",
            How::Fill => "Filled from around them",
            How::Raise => "Raised or lowered",
            How::Multiply => "Multiplied",
            How::Smooth => "Smoothed",
        }
    }

    /// The label of the number that each band gets, and what it means.
    fn number(self) -> Option<(&'static str, &'static str)> {
        match self {
            How::Value => Some((
                "Value:",
                "As a click on the map shows it, with the scale and the offset of the band",
            )),
            How::Raise => Some((
                "Add:",
                "Added to what a click on the map shows. Below 0 lowers the pixels",
            )),
            How::Multiply => Some((
                "Multiply by:",
                "What a click on the map shows is multiplied by it",
            )),
            How::NoData | How::Fill | How::Smooth => None,
        }
    }
}

/// What a stroke on the map changes, when the brush is chosen and can paint.
#[derive(Clone)]
pub struct Brush {
    pub layer: LayerId,
    /// In pixels of the layer's file.
    pub radius: f64,
    bands: Vec<usize>,
    change: Change,
}

impl Brush {
    /// The edit of a stroke along `line`, in the coordinates of the map.
    pub fn edit(&self, line: Vec<(f64, f64)>, map: Option<Crs>) -> Edit {
        Edit {
            spot: Spot::Stroke {
                line,
                crs: map,
                radius: self.radius,
            },
            bands: self.bands.clone(),
            change: self.change.clone(),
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
    how: How,
    /// For each band whether it changes, and the number it gets.
    values: Vec<(bool, String)>,
    /// For filling: whether only pixels without data change, and how far data may lie.
    only_gaps: bool,
    distance: String,
    /// Whether what is filled is smoothed, and how widely, in pixels.
    smoothing: (bool, usize),
    /// Of smoothing, in pixels.
    radius: usize,
    /// The width of the brush, in pixels of the file.
    size: f64,
    brush: Option<Brush>,
    /// What the brush is painting, in the coordinates of the map.
    pub stroke: Vec<(f64, f64)>,
    /// Strokes whose edits are not shown yet.
    pub painted: Vec<Vec<(f64, f64)>>,
    /// Steps that wait until the one before them is done, such as strokes painted meanwhile.
    queued: Vec<(LayerId, Step, Place)>,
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
            how: How::Value,
            values: Vec::new(),
            only_gaps: false,
            distance: String::new(),
            smoothing: (false, USUAL_SMOOTHING),
            radius: 3,
            size: 10.0,
            brush: None,
            stroke: Vec::new(),
            painted: Vec::new(),
            queued: Vec::new(),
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

    /// Whether clicks on the map belong to the drawing, or to the brush.
    pub fn is_drawing(&self) -> bool {
        (self.drawing.as_ref()).is_some_and(|drawing| !drawing.is_finished())
            || self.place == Where::Brush
    }

    /// Another tool is used on the map, or the panel is closed. The brush is put down too.
    pub fn stop_drawing(&mut self) {
        if (self.drawing.as_ref()).is_some_and(|drawing| !drawing.is_finished()) {
            self.drawing = None;
        }
        if self.place == Where::Brush {
            self.place = Where::Pixel;
            (self.brush, self.stroke) = (None, Vec::new());
            self.painted.clear();
        }
    }

    /// What a stroke on the map would change, if the brush is chosen in the panel and can paint.
    pub fn brush(&self) -> Option<&Brush> {
        self.brush.as_ref().filter(|_| self.place == Where::Brush)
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
        self.queued.is_empty() && (self.edits.values()).all(|edits| edits.working.is_none())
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

    /// Takes a step, unless another one is being taken. A change then waits until that is done.
    pub fn start(&mut self, context: &egui::Context, layer: LayerId, step: Step, place: Place) {
        let edits = self.edits.entry(layer).or_default();
        if edits.working.is_some() && matches!(step, Step::Change(_)) {
            self.queued.push((layer, step, place));
            return;
        }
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
                Err(problem) => Some(Err(problem)),
            };
            finished.push(result);
        }
        // Those that waited for these.
        let queued = std::mem::take(&mut self.queued);
        for (layer, step, place) in queued {
            let is_free = (self.edits.get(&layer))
                .is_some_and(|edits| edits.working.is_none() && edits.editing.is_some());
            let is_first = !self.queued.iter().any(|(other, ..)| *other == layer);
            match is_free && is_first {
                true => self.start(context, layer, step, place),
                false if self.edits.contains_key(&layer) => self.queued.push((layer, step, place)),
                false => {}
            }
        }
        if self.edits.values().all(|edits| edits.working.is_none()) {
            self.painted.clear();
        }
        finished
    }

    /// Stops what is being done, and waits until nothing half-done is left.
    pub fn close(&mut self) {
        self.queued.clear();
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
        // Until the panel shows that it can paint on this layer.
        self.brush = None;
        if rasters.is_empty() {
            ui.weak("No raster layers yet.");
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
        let context = ui.ctx().clone();
        let keys = |modifiers, key| shortcut(&context, modifiers, key);
        let undo = keys(Modifiers::COMMAND, Key::Z);
        // On macOS, as other programs there; Ctrl+Y works too.
        let redo = match context.os() {
            egui::os::OperatingSystem::Mac => keys(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z),
            _ => keys(Modifiers::COMMAND, Key::Y),
        };
        let save_hint = format!(
            "Replaces the file, once the new one is complete and checked ({})",
            keys(Modifiers::COMMAND, Key::S)
        );
        ui.horizontal_wrapped(|ui| {
            let mut button = |text: &str, is_possible: bool, hint: &str, action: Action| {
                let button = ui.add_enabled(is_possible, egui::Button::new(text));
                if button.on_hover_text(hint).clicked() {
                    actions.push(action);
                }
            };
            let edit = |step| Action::Edit(layer, step);
            button("Undo", can_undo, &undo, edit(Step::Undo));
            button("Redo", can_redo, &redo, edit(Step::Redo));
            let save = Step::Save {
                keep_old: self.keep_old,
            };
            button("Save", can_save, &save_hint, edit(save));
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
        let before = self.how;
        choice(ui, "They are:", self.how.name(), |ui| {
            for how in How::ALL {
                ui.selectable_value(&mut self.how, how, how.name());
            }
        });
        if self.how != before {
            // A number for one way would mean something else in another.
            self.values.iter_mut().for_each(|(_, text)| text.clear());
        }
        self.show_values(ui, raster.info, &bands);
        self.show_way(ui);
        let change = self.change(&bands);
        if self.place == Where::Brush {
            match change {
                Ok((bands, change)) => {
                    let how = spot.err().unwrap_or_default();
                    note(ui, how);
                    self.brush = Some(Brush {
                        layer,
                        radius: self.size / 2.0,
                        bands,
                        change,
                    });
                }
                Err(missing) => note(ui, missing),
            }
            return;
        }
        let edit = spot.and_then(|spot| Ok((spot, change?)));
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

    /// The settings of filling and smoothing.
    fn show_way(&mut self, ui: &mut Ui) {
        match self.how {
            How::Fill => {
                let is_everything = self.place == Where::Everything;
                let mut only_gaps = self.only_gaps || is_everything;
                let only = egui::Checkbox::new(&mut only_gaps, "Only those without data");
                ui.add_enabled(!is_everything, only).on_hover_text(
                    "Leaves the pixels with data as they are. With everything chosen, only gaps can be filled",
                );
                if !is_everything {
                    self.only_gaps = only_gaps;
                }
                let empty = match only_gaps {
                    true => "100 pixels",
                    false => "far enough to reach their middle",
                };
                let hint =
                    "How far from the pixels the data may lie, from 1 to 1000 pixels of the file";
                field(ui, "Distance:", &mut self.distance, empty, hint);
                smoothing_of_filled(ui, &mut self.smoothing);
            }
            How::Smooth => {
                let hint = "Each pixel gets the mean of those with data this near, the nearer counting more";
                radius_of_smoothing(ui, &mut self.radius, hint);
            }
            How::Value | How::NoData | How::Raise | How::Multiply => {}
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
            Where::Brush => {
                steady(ui, "Size:", |ui| {
                    let label = ui.label("Size:");
                    let size = egui::DragValue::new(&mut self.size)
                        .range(1.0..=1000.0)
                        .speed(0.5)
                        .suffix(" pixels");
                    ui.add(size).labelled_by(label.id).on_hover_text(
                        "How wide the brush is, in pixels of the file. A brush of 1 paints the pixels that it passes through",
                    );
                });
                Err(
                    "Drag on the map to paint, or click. Each stroke is one edit. The right or middle button moves the map.",
                )
            }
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

    /// The numbers that the bands get, and which of them change when there are several.
    fn show_values(&mut self, ui: &mut Ui, info: &RasterInfo, bands: &[usize]) {
        let number = self.how.number();
        if bands.len() == 1 {
            if let Some((label, hint)) = number {
                field(ui, label, &mut self.values[0].1, "", hint);
            }
            return;
        }
        let hint = number.map_or("", |(_, hint)| hint);
        for (&band, (is_changed, value)) in bands.iter().zip(&mut self.values) {
            steady(ui, ("band", band), |ui| {
                let text = format!("Change {}", band_name(info, band));
                ui.checkbox(is_changed, text);
                if number.is_some() && *is_changed {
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
        let change = match self.how {
            How::NoData => Change::NoData,
            How::Smooth => Change::Smooth {
                radius: self.radius,
            },
            How::Fill => {
                let distance = match self.distance.trim() {
                    "" => None,
                    text => Some(
                        (text.parse().ok())
                            .ok_or("The distance has to be a whole number of pixels.")?,
                    ),
                };
                Change::Fill {
                    distance,
                    only_gaps: self.only_gaps,
                    smoothing: self.smoothing.0.then_some(self.smoothing.1),
                }
            }
            How::Value | How::Raise | How::Multiply => {
                if changed.iter().any(|(_, text)| text.is_empty()) {
                    return Err(match self.how {
                        How::Value => "Type the new value.",
                        How::Raise => "Type what to add.",
                        _ => "Type what to multiply by.",
                    });
                }
                let values = changed.iter().map(|(_, text)| text.parse().ok());
                let values: Option<Vec<f64>> = values.collect();
                let values = values.ok_or(match self.how {
                    How::Value => "The new value has to be a number.",
                    How::Raise => "What to add has to be a number.",
                    _ => "What to multiply by has to be a number.",
                })?;
                match self.how {
                    How::Value => Change::Values(values),
                    How::Raise => Change::Add(values),
                    _ => Change::Multiply(values),
                }
            }
        };
        Ok((numbers, change))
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
