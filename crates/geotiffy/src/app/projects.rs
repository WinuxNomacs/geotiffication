//! Projects in the window: one opens in place of the map, the map is saved as one, and the window tells whether it has
//! changed since.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{self, Id, Ui, ViewportCommand};
use geotiffy_core::{
    BasemapLayer, Layer, LayerContent, LayerData, LayerId, MissingLayer, MissingLook,
    PROJECT_ENDING, Project, ProjectLayer, Style,
};

use super::jobs::{self, Job};
use super::view::View;
use super::{App, Leaving, open_dialog, saving};

/// A project that is about to replace the map.
pub struct Next {
    pub file: PathBuf,
    pub project: Project,
    /// Other computers that its files lie on.
    pub computers: Vec<String>,
    /// Whether the user is being asked about them.
    pub is_asking: bool,
}

/// The project that the map was opened from or saved as.
pub struct Current {
    pub file: PathBuf,
    /// As it was saved, or as its file says, with the styles that the layers really opened in.
    pub saved: Project,
    /// Its file names no coordinate system, so the map takes that of its layers while they open.
    pub follows_layers: bool,
}

/// A layer of a project that waits to be opened.
pub struct Queued {
    pub layer: ProjectLayer,
    /// Why its file is not opened, if it is not.
    pub left_out: Option<String>,
    /// The layer whose place it takes: one whose file was missing.
    pub replaces: Option<LayerId>,
    /// Its place in the project that is being opened, from the top.
    pub place: Option<usize>,
}

/// What saving a project ends in: the file and what was saved, or `None` when no file was chosen.
type Saved = Result<Option<(PathBuf, Project)>, String>;

pub struct Saving {
    pub job: Job<Saved>,
    /// The user has chosen a file, and it is being written.
    pub is_writing: Arc<AtomicBool>,
    /// The map that is saved. Another one may have taken its place since.
    pub map_number: u64,
    /// What to do once it is saved.
    pub then: Option<Leaving>,
}

impl App {
    /// Reads a project, to open it in place of the map once that is allowed.
    pub(super) fn load_project(&mut self, file: PathBuf, context: &egui::Context) {
        let path = file.clone();
        let job = Job::start(context, move || {
            Project::load(&path).map_err(|error| error.to_string())
        });
        self.loading_project = Some((file, job));
    }

    pub(super) fn receive_projects(&mut self, context: &egui::Context) {
        if let Some((file, job)) = self.loading_project.take() {
            match job.result() {
                None => self.loading_project = Some((file, job)),
                Some(Some(Ok(project))) => {
                    self.opened(&file);
                    let computers = project.other_computers(&file);
                    self.next_project = Some(Next {
                        file,
                        project,
                        computers,
                        is_asking: false,
                    });
                    self.leave(Leaving::OpenProject, context);
                }
                Some(Some(Err(message))) => {
                    self.forget(&file);
                    self.messages.push(message);
                }
                Some(None) => {
                    (self.messages).push(format!("Opening {} stopped unexpectedly", file.display()))
                }
            }
        }
        if let Some(saving) = self.saving_project.take() {
            match saving.job.result() {
                None => self.saving_project = Some(saving),
                Some(Some(Ok(Some((file, project))))) => {
                    self.messages.push(self.saved_text(&file));
                    self.opened(&file);
                    let is_same = saving.map_number == self.map_number;
                    if is_same {
                        let saved = project;
                        let follows_layers = false;
                        let current = Current {
                            file,
                            saved,
                            follows_layers,
                        };
                        self.set_project(Some(current), context);
                    }
                    match saving.then {
                        Some(leaving) if is_same => self.leave_at_once(leaving, context),
                        Some(leaving) => self.leave(leaving, context),
                        None => {}
                    }
                }
                Some(Some(Ok(None))) => {}
                Some(Some(Err(message))) => self.messages.push(message),
                Some(None) => {
                    (self.messages).push("Saving the project stopped unexpectedly".into())
                }
            }
        }
    }

    /// A project that nobody is asked about any more, since the user has changed their mind or something could not be saved,
    /// would keep every other file from being opened.
    pub(super) fn give_up_unwanted_project(&mut self) {
        let is_asking = self
            .next_project
            .as_ref()
            .is_some_and(|next| next.is_asking);
        let saving = self.saving_project.as_ref().and_then(|saving| saving.then);
        let pending = [
            self.question,
            self.project_question,
            self.after_saving,
            saving,
        ];
        if !is_asking && !pending.contains(&Some(Leaving::OpenProject)) {
            self.next_project = None;
        }
    }

    /// Whether layers of a project are still to come.
    pub(super) fn is_opening_project(&self) -> bool {
        self.opening_layer.is_some() || !self.project_layers.is_empty()
    }

    /// Opens the next layer of a project: the one at the bottom first, since each new layer goes on top.
    pub(super) fn open_queued(&mut self, queued: Queued, context: &egui::Context) {
        if let Some(reason) = &queued.left_out {
            let reason = reason.clone();
            self.add_missing(queued, reason);
            return;
        }
        let (path, style) = match &queued.layer.content {
            LayerContent::File { file, style } => (file.clone(), style.clone()),
            LayerContent::Basemap(service) => {
                let data = LayerData::Basemap(Box::new(BasemapLayer {
                    service: service.clone(),
                }));
                let id = self.map.add(queued.layer.name.clone(), data);
                return self.opened_queued(queued, Some(id));
            }
            LayerContent::Vector {
                file,
                style,
                assumed,
            } => {
                let look = Some((*style, assumed.clone()));
                self.open_vector(file.clone(), look, context);
                self.opening_layer = Some(queued);
                return;
            }
        };
        let map = self.crs_for_a_raster();
        let opened = path.clone();
        let job = Job::start(context, move || {
            jobs::open(&super::LayerFile::new(opened), map.as_ref(), Some(&style))
        });
        self.opening = Some((path, job));
        self.opening_layer = Some(queued);
    }

    /// Gives a layer that has just been added what the project says about it.
    pub(super) fn opened_queued(&mut self, queued: Queued, added: Option<LayerId>) {
        let id = match added {
            Some(id) => id,
            None => return,
        };
        if let Some(layer) = self.map.layer_mut(id) {
            layer.name.clone_from(&queued.layer.name);
            layer.is_visible = queued.layer.is_visible;
            layer.opacity = queued.layer.opacity;
        }
        if let Some(missing) = queued.replaces {
            let place = self
                .map
                .layers()
                .iter()
                .position(|layer| layer.id() == missing);
            if let Some(place) = place {
                self.map.move_to(id, place);
            }
            self.map.remove(missing);
        }
        // Its style may have been replaced, which is no change by the user.
        let content = self.map.layer(id).and_then(content);
        if let (Some(place), Some(content), Some(current)) =
            (queued.place, content, &mut self.project)
            && let Some(layer) = current.saved.layers.get_mut(place)
        {
            layer.content = content;
            let crs = &mut current.saved.crs;
            // A project that names no coordinate system has that of its layers, which is settled once all are open: a
            // raster replaces what a vector layer below it set.
            match current.follows_layers {
                true => *crs = self.map.crs().cloned(),
                false => *crs = crs.take().or_else(|| self.map.crs().cloned()),
            }
        }
    }

    /// A layer of a project whose file could not be opened stays in its place as a missing one. A file that was chosen
    /// for a missing layer and is not what the layer shows leaves that layer as it was, with the name it had.
    pub(super) fn not_opened(&mut self, queued: Queued, reason: String) {
        match queued.replaces {
            Some(_) => self.messages.push(reason),
            None => self.add_missing(queued, reason),
        }
    }

    /// Keeps a layer whose file cannot be opened in its place, with its style, until its file is found.
    pub(super) fn add_missing(&mut self, queued: Queued, reason: String) {
        let data = match &queued.layer.content {
            LayerContent::File { file, style } => LayerData::Missing(Box::new(MissingLayer {
                file: file.clone(),
                look: MissingLook::Raster(style.clone()),
                reason,
            })),
            LayerContent::Vector {
                file,
                style,
                assumed,
            } => LayerData::Missing(Box::new(MissingLayer {
                file: file.clone(),
                look: MissingLook::Vector {
                    style: *style,
                    assumed: assumed.clone(),
                },
                reason,
            })),
            LayerContent::Basemap(service) => LayerData::Basemap(Box::new(BasemapLayer {
                service: service.clone(),
            })),
        };
        let id = self.map.add(queued.layer.name.clone(), data);
        self.opened_queued(queued, Some(id));
    }

    /// Asks for the file of a layer that is missing.
    pub(super) fn find_file(
        &mut self,
        layer: LayerId,
        context: &egui::Context,
        frame: Option<&eframe::Frame>,
    ) {
        let is_vector = |layer: &Layer| match &layer.data {
            LayerData::Missing(missing) => matches!(missing.look, MissingLook::Vector { .. }),
            _ => false,
        };
        let (kind, endings) = match self.map.layer(layer).is_some_and(is_vector) {
            true => ("Vector files", vector_endings()),
            false => ("Rasters", raster_endings()),
        };
        let mut dialog = rfd::FileDialog::new()
            .add_filter(kind, &endings)
            .add_filter("All files", &["*"]);
        if let Some(frame) = frame {
            dialog = dialog.set_parent(frame);
        }
        let folders = self.folders.clone();
        self.find_file_with(layer, context, move || {
            Ok(open_dialog::ask(dialog, "Find the file", &folders)?
                .into_iter()
                .next())
        });
    }

    /// `ask` gives the file that the user chose, or `None`.
    pub(super) fn find_file_with(
        &mut self,
        layer: LayerId,
        context: &egui::Context,
        ask: impl FnOnce() -> Result<Option<PathBuf>, String> + Send + 'static,
    ) {
        self.finding_file = Some((layer, Job::start(context, ask)));
    }

    pub(super) fn receive_found_file(&mut self) {
        let Some((layer, job)) = self.finding_file.take() else {
            return;
        };
        let file = match job.result() {
            None => return self.finding_file = Some((layer, job)),
            Some(Some(Ok(Some(file)))) => file,
            Some(Some(Ok(None))) => return,
            Some(Some(Err(message))) => return self.messages.push(message),
            Some(None) => {
                return self
                    .messages
                    .push("The file dialog stopped unexpectedly".into());
            }
        };
        let Some(found) = self.map.layer(layer) else {
            return;
        };
        let LayerData::Missing(missing) = &found.data else {
            return;
        };
        let queued = Queued {
            layer: ProjectLayer {
                name: found.name.clone(),
                is_visible: found.is_visible,
                opacity: found.opacity,
                content: match &missing.look {
                    MissingLook::Raster(style) => LayerContent::File {
                        file,
                        style: style.clone(),
                    },
                    MissingLook::Vector { style, assumed } => LayerContent::Vector {
                        file,
                        style: *style,
                        assumed: assumed.clone(),
                    },
                },
            },
            left_out: None,
            replaces: Some(layer),
            place: None,
        };
        self.project_layers.push_front(queued);
    }

    /// The map as a project.
    pub(super) fn current_project(&self) -> Project {
        let layers = self.map.layers().iter().filter_map(|layer| {
            Some(ProjectLayer {
                name: layer.name.clone(),
                is_visible: layer.is_visible,
                opacity: layer.opacity,
                content: content(layer)?,
            })
        });
        // Those that are still to come go on top, the last one uppermost.
        let coming = self.project_layers.iter().rev().chain(&self.opening_layer);
        let coming = coming.filter(|queued| queued.replaces.is_none());
        let layers = coming.map(|queued| queued.layer.clone()).chain(layers);
        Project {
            crs: self.map.crs().cloned(),
            view: self.view.map(|view| view.area(self.canvas)),
            layers: layers.collect(),
        }
    }

    /// Whether the map differs from the project it was opened from or saved as. Moving the view is no change, and neither
    /// are ranges found again for what the map shows.
    pub(super) fn project_has_changes(&self) -> bool {
        let Some(Current { saved, .. }) = &self.project else {
            return false;
        };
        let now = self.current_project();
        let is_same = |(one, other): (&ProjectLayer, &ProjectLayer)| {
            let is_same_content = match (&one.content, &other.content) {
                (
                    LayerContent::File { file, style },
                    LayerContent::File {
                        file: other_file,
                        style: other_style,
                    },
                ) => file == other_file && looks_alike(style, other_style),
                // With another key it is still the same service.
                (LayerContent::Basemap(one), LayerContent::Basemap(other)) => one.is_same(other),
                (LayerContent::Vector { .. }, LayerContent::Vector { .. }) => {
                    one.content == other.content
                }
                _ => false,
            };
            is_same_content
                && one.name == other.name
                && one.is_visible == other.is_visible
                && one.opacity == other.opacity
        };
        now.crs != saved.crs
            || now.layers.len() != saved.layers.len()
            || !now.layers.iter().zip(&saved.layers).all(is_same)
    }

    /// Saves the map as its project, or asks where to when it has none.
    pub(super) fn save_project(
        &mut self,
        is_new: bool,
        then: Option<Leaving>,
        context: &egui::Context,
        frame: Option<&eframe::Frame>,
    ) {
        if let (false, Some(current)) = (is_new, &self.project) {
            let file = current.file.clone();
            return self.save_project_with(then, context, move || Ok(Some((file, true))));
        }
        let name = self.suggested_project_name();
        let mut dialog = rfd::FileDialog::new()
            .add_filter("Projects", &[PROJECT_ENDING])
            .set_file_name(name);
        if let Some(frame) = frame {
            dialog = dialog.set_parent(frame);
        }
        let folders = self.folders.clone();
        self.save_project_with(then, context, move || {
            let chosen = open_dialog::ask_where_to_save(dialog, "Save the project", &folders)?;
            Ok(chosen.map(saving::project_name))
        });
    }

    /// The name it has, or else that of the raster at the bottom.
    pub(super) fn suggested_project_name(&self) -> String {
        let name = match &self.project {
            Some(current) => (current.file.file_name()).map(|it| it.to_string_lossy().into_owned()),
            None => {
                let is_file = |data: &LayerData| !matches!(data, LayerData::Basemap(_));
                let mut layers = self.map.layers().iter().rev();
                let lowest = layers.find(|layer| is_file(&layer.data));
                lowest.map(|layer| saving::possible_name(&layer.name))
            }
        };
        name.unwrap_or_else(|| "map".into())
    }

    /// `ask` gives the file to save in and whether it may replace one, or `None` when the user chose none.
    pub(super) fn save_project_with(
        &mut self,
        then: Option<Leaving>,
        context: &egui::Context,
        ask: impl FnOnce() -> Result<Option<(PathBuf, bool)>, String> + Send + 'static,
    ) {
        if self.saving_project.is_some() || self.is_opening_project() {
            return;
        }
        let project = self.current_project();
        let is_writing = Arc::new(AtomicBool::new(false));
        let writing = is_writing.clone();
        let job = Job::start(context, move || {
            let Some((file, overwrite)) = ask()? else {
                return Ok(None);
            };
            writing.store(true, Ordering::Relaxed);
            project
                .save(&file, overwrite)
                .map_err(|error| error.to_string())?;
            Ok(Some((file, project)))
        });
        self.saving_project = Some(Saving {
            job,
            is_writing,
            map_number: self.map_number,
            then,
        });
    }

    fn saved_text(&self, file: &Path) -> String {
        let edited: Vec<&str> = (self.map.layers().iter())
            .filter(|layer| self.editing.is_at_risk(layer.id()))
            .map(|layer| layer.name.as_str())
            .collect();
        let saved = format!("Saved the project {}.", file.display());
        match &edited[..] {
            [] => saved,
            [name] => format!(
                "{saved} The edits of {name} are not saved: the project names its file as it is on the disk."
            ),
            names => format!(
                "{saved} The edits of {} are not saved: the project names their files as they are on the disk.",
                names.join(", ")
            ),
        }
    }

    /// Empties the map, and forgets the project.
    pub(super) fn new_map(&mut self, context: &egui::Context) {
        self.project_layers.clear();
        self.basemaps.forget_question();
        self.opening = None;
        self.give_up_vector();
        self.opening_layer = None;
        self.moving = None;
        self.map_number += 1;
        let layers: Vec<LayerId> = self.map.layers().iter().map(|layer| layer.id()).collect();
        for layer in layers {
            self.remove(layer);
        }
        self.set_project(None, context);
    }

    /// Opens the project in place of the map. Files on other computers are left out unless `may_connect`.
    pub(super) fn replace_map(&mut self, next: Next, may_connect: bool, context: &egui::Context) {
        self.new_map(context);
        self.map.set_crs(next.project.crs.clone());
        self.ask_about_basemaps_of(&next.project);
        let size = self.canvas.size();
        self.view = (next.project.view).map(|area| {
            let across = area.width() / f64::from(size.x.max(1.0));
            let down = area.height() / f64::from(size.y.max(1.0));
            View {
                centre: area.centre(),
                scale: across.max(down),
            }
        });
        let computers: Vec<String> = match may_connect {
            true => Vec::new(),
            false => next
                .computers
                .iter()
                .map(|name| name.to_lowercase())
                .collect(),
        };
        let saved = next.project.clone();
        for (place, layer) in next.project.layers.into_iter().enumerate().rev() {
            let is_far =
                (layer.computer()).is_some_and(|name| computers.contains(&name.to_lowercase()));
            let left_out =
                is_far.then(|| "It lies on another computer, and was left out.".to_owned());
            self.project_layers.push_back(Queued {
                layer,
                left_out,
                replaces: None,
                place: Some(place),
            });
        }
        let file = next.file;
        let follows_layers = saved.crs.is_none();
        let current = Current {
            file,
            saved,
            follows_layers,
        };
        self.set_project(Some(current), context);
    }

    fn set_project(&mut self, project: Option<Current>, context: &egui::Context) {
        let title = match &project {
            Some(current) => {
                let name = current.file.file_stem().unwrap_or_default();
                format!("{} - Geotiffy", name.to_string_lossy())
            }
            None => "Geotiffy".into(),
        };
        context.send_viewport_cmd(ViewportCommand::Title(title));
        self.project = project;
    }

    /// The questions about a project: whether to save its changes, and whether to open files on other computers.
    pub(super) fn ask_about_project(&mut self, context: &egui::Context) {
        if let Some(leaving) = self.project_question {
            self.ask_to_save_project(leaving, context);
        }
        let Some(next) = self.next_project.as_mut().filter(|next| next.is_asking) else {
            return;
        };
        let text = format!(
            "This project names files on other computers: {}. When a file there is opened, Windows offers that computer \
             your login. Open the files on them only if you trust the project.",
            next.computers.join(", ")
        );
        let modal = egui::Modal::new(Id::unique("other computers")).show(context, |ui| {
            ui.set_width(360.0);
            ui.add(egui::Label::new(text).wrap());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Open them").clicked() {
                    Some(true)
                } else if ui.button("Leave them out").clicked() {
                    Some(false)
                } else {
                    None
                }
            })
            .inner
        });
        let answer = match modal.inner {
            Some(answer) => answer,
            // As if the user chose to leave them out: nothing connects without a yes.
            None if modal.should_close() => false,
            None => return,
        };
        if let Some(next) = self.next_project.take() {
            self.replace_map(next, answer, context);
        }
    }

    fn ask_to_save_project(&mut self, leaving: Leaving, context: &egui::Context) {
        let name = (self.project.as_ref())
            .and_then(|current| current.file.file_stem())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let without = match leaving {
            Leaving::Close => "Close without saving",
            Leaving::New => "Empty the map without saving",
            _ => "Open without saving",
        };
        let can_save = self.saving_project.is_none() && !self.is_opening_project();
        let text = format!("The project {name} has changes that are not saved.");
        let modal = egui::Modal::new(Id::unique("unsaved project")).show(context, |ui| {
            ui.set_width(340.0);
            ui.add(egui::Label::new(text).wrap());
            ui.add_space(8.0);
            ui.horizontal(|ui: &mut Ui| {
                if ui
                    .add_enabled(can_save, egui::Button::new("Save the project"))
                    .on_disabled_hover_text("Not possible while it is being saved or opened")
                    .clicked()
                {
                    Some(true)
                } else if ui.button(without).clicked() {
                    Some(false)
                } else {
                    if ui.button("Cancel").clicked() {
                        ui.close();
                    }
                    None
                }
            })
            .inner
        });
        match modal.inner {
            Some(true) => {
                self.project_question = None;
                self.save_project(false, Some(leaving), context, None);
            }
            Some(false) => {
                self.project_question = None;
                self.finish_leaving(leaving, context);
            }
            None if modal.should_close() => self.project_question = None,
            None => {}
        }
    }

    /// Empties the map, opens a project or closes the window, once nothing is lost with it or the user agrees.
    pub(super) fn finish_leaving(&mut self, leaving: Leaving, context: &egui::Context) {
        match leaving {
            Leaving::Close => {
                self.may_close = true;
                context.send_viewport_cmd(ViewportCommand::Close);
            }
            Leaving::New => self.new_map(context),
            Leaving::OpenProject => {
                let Some(next) = self.next_project.as_mut() else {
                    return;
                };
                if next.computers.is_empty() {
                    if let Some(next) = self.next_project.take() {
                        self.replace_map(next, false, context);
                    }
                } else {
                    next.is_asking = true;
                }
            }
            Leaving::Remove(_) | Leaving::Reload(_) => {}
        }
    }
}

/// What a project says about the data of a layer.
fn content(layer: &Layer) -> Option<LayerContent> {
    let file = |file: &Path, style: &Style| LayerContent::File {
        file: file.to_owned(),
        style: style.clone(),
    };
    Some(match &layer.data {
        LayerData::Raster(raster) => file(&raster.info.path, &raster.style),
        LayerData::Missing(missing) => match &missing.look {
            MissingLook::Raster(style) => file(&missing.file, style),
            MissingLook::Vector { style, assumed } => LayerContent::Vector {
                file: missing.file.clone(),
                style: *style,
                assumed: assumed.clone(),
            },
        },
        LayerData::Basemap(basemap) => LayerContent::Basemap(basemap.service.clone()),
        LayerData::Vector(vector) => LayerContent::Vector {
            file: vector.info.path.clone(),
            style: vector.style,
            assumed: vector.assumed.clone(),
        },
        _ => return None,
    })
}

/// Two styles alike, also when the ranges of one have been found again since.
fn looks_alike(one: &Style, other: &Style) -> bool {
    let mut other = other.clone();
    other.take_ranges(one);
    one.looks_like(&other)
}

/// The endings of rasters, in both cases, since Linux tells them apart.
/// What the names of files with points, lines and polygons end in, in small and in capital letters.
pub fn vector_endings() -> Vec<String> {
    (geotiffy_core::Features::endings())
        .flat_map(|ending| [ending.to_owned(), ending.to_uppercase()])
        .collect()
}

pub fn raster_endings() -> Vec<String> {
    (geotiffy_core::Raster::endings())
        .flat_map(|ending| [ending.to_owned(), ending.to_uppercase()])
        .collect()
}
