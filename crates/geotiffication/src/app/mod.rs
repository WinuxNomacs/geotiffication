mod background;
mod canvas;
mod jobs;
mod layers;
mod open_dialog;
mod panels;
mod reader;
#[cfg(test)]
mod tests;
mod tiles;
mod view;

use std::collections::{HashMap, VecDeque};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, Key, Rect, Ui};
use geotiffication_core::{Area, Crs, LayerData, LayerId, Look, Map, TemporaryOverviews};

use jobs::{Build, Built, Job, Opened, Position};
use layers::{Action, CrsChoice};
use panels::Panel;
use reader::{Reader, Source};
use tiles::{Division, Tiles};
use view::{History, View};

/// Opens the window, with a file or empty, and returns when it is closed.
pub fn run(file: Option<PathBuf>) -> Result<(), Box<dyn Error>> {
    crate::console::close_if_ours();
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("geotiffication")
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([480.0, 320.0]),
        ..Default::default()
    };
    choose_graphics(&mut options);
    eframe::run_native(
        "geotiffication",
        options,
        Box::new(|context| {
            let mut app = App::new(&context.egui_ctx);
            app.waiting.extend(file);
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| format!("cannot open a window: {error}").into())
}

/// By default every graphics system is started, to pick the best. On Windows that can crash inside a graphics driver (seen
/// with AMD's OpenGL driver on a laptop with two graphics cards), so only DirectX 12 is: every supported version of
/// Windows has it, with a software version for machines without a suitable card. WGPU_BACKEND overrides this.
fn choose_graphics(options: &mut eframe::NativeOptions) {
    use eframe::{egui_wgpu::WgpuSetup, wgpu::Backends};

    if cfg!(windows)
        && let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup
    {
        setup.instance_descriptor.backends = Backends::DX12.with_env();
    }
}

struct App {
    map: Map,
    /// What the window knows about each layer of the map.
    shown: HashMap<LayerId, Shown>,
    reader: Reader,
    tiles: Tiles,
    division: Option<Division>,
    /// `None` until there is something to show.
    view: Option<View>,
    history: History,
    /// The place of the map in the window, in the last frame.
    canvas: Rect,
    last_number: u64,

    waiting: VecDeque<PathBuf>,
    opening: Option<(PathBuf, Job<Result<Opened, String>>)>,
    reloading: Vec<(LayerId, Job<Result<Opened, String>>)>,
    asking: Option<Job<Result<Vec<PathBuf>, String>>>,
    /// Layers, and whether overviews that they have already are to be replaced.
    to_build: VecDeque<(LayerId, bool)>,
    building: Option<Build>,
    moving: Option<(Crs, Job<Vec<Moved>>)>,

    panels: [Panel; 2],
    renaming: layers::Renaming,
    crs_choice: Option<CrsChoice>,
    messages: Vec<String>,
}

type Moved = (LayerId, Result<Position, String>);

struct Shown {
    file: PathBuf,
    look: Look,
    /// Overviews that could not be kept beside the file.
    temporary: Option<Arc<TemporaryOverviews>>,
    overviews: Overviews,
    position: Result<Position, String>,
    has_position: bool,
    has_crs: bool,
    has_wide_blocks: bool,
    /// Of the source that the reader has now.
    number: u64,
    problem: Option<String>,
}

enum Overviews {
    /// The file has them, or is small enough without.
    Fine,
    /// Being built, or about to be.
    Asked,
    Temporary(String),
    Missing(String),
    Old,
}

/// Blocks wider than this are decoded for a whole row of tiles at once.
const WIDE: usize = 2048;

impl App {
    fn new(context: &egui::Context) -> Self {
        App {
            map: Map::default(),
            shown: HashMap::new(),
            reader: Reader::new(context),
            tiles: Tiles::default(),
            division: None,
            view: None,
            history: History::default(),
            canvas: Rect::ZERO,
            last_number: 0,
            waiting: VecDeque::new(),
            opening: None,
            reloading: Vec::new(),
            asking: None,
            to_build: VecDeque::new(),
            building: None,
            moving: None,
            panels: [Panel::new("Layers"), Panel::new("Results")],
            renaming: None,
            crs_choice: None,
            messages: Vec::new(),
        }
    }

    /// `frame` is the window itself, which the tests do not have.
    fn show(&mut self, ui: &mut Ui, frame: Option<&eframe::Frame>) {
        let context = ui.ctx().clone();
        let dropped = context.input(|input| {
            let files = input.raw.dropped_files.iter();
            files.map(|file| file.path().to_owned()).collect::<Vec<_>>()
        });
        self.waiting.extend(dropped);
        self.receive(&context);

        let window = ui.max_rect();
        let mut actions = Vec::new();
        let mut panels = std::mem::replace(&mut self.panels, [Panel::new(""), Panel::new("")]);
        panels::show_docked(ui, &mut panels, &mut |index, ui| {
            self.show_panel(index, ui, &mut actions);
        });
        egui::CentralPanel::no_frame().show(ui, |ui| self.show_map(ui, frame));
        panels::show_floating(&context, window, &mut panels, &mut |index, ui| {
            self.show_panel(index, ui, &mut actions);
        });
        self.panels = panels;

        if let Some(mut choice) = self.crs_choice.take()
            && choice.show(&context, &self.map, &mut actions)
        {
            self.crs_choice = Some(choice);
        }
        for action in actions {
            self.act(action, &context);
        }
        if context.input(|input| input.modifiers.command && input.key_pressed(Key::O)) {
            self.ask_for_files(&context, frame);
        }
    }

    fn show_panel(&mut self, index: usize, ui: &mut Ui, actions: &mut Vec<Action>) {
        if index == 1 {
            ui.weak("Nothing to show yet.");
            return;
        }
        let name = |file: &PathBuf| {
            let name = file.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        let opening = self.opening.iter().map(|(file, _)| file);
        layers::Panel {
            opening: opening.chain(&self.waiting).map(name).collect(),
            map: &mut self.map,
            shown: &self.shown,
            building: self.building.as_ref(),
            renaming: &mut self.renaming,
            actions,
        }
        .show(ui);
    }

    /// Takes in what the threads have finished, and starts what is next.
    fn receive(&mut self, context: &egui::Context) {
        let news = self.tiles.take(
            context,
            || self.reader.next_drawn(),
            |layer| self.shown.get(&layer).map(|shown| shown.number),
        );
        for (layer, problem) in news.problems {
            if let Some(shown) = self.shown.get_mut(&layer) {
                let problem = || format!("Part of it cannot be read: {problem}");
                shown.problem.get_or_insert_with(problem);
            }
        }
        if news.has_more {
            context.request_repaint();
        }
        self.receive_moved(context);
        self.receive_reloaded(context);
        self.receive_overviews(context);

        if let Some(job) = self.asking.take() {
            match job.result() {
                None => self.asking = Some(job),
                Some(Some(Ok(files))) => self.waiting.extend(files),
                Some(Some(Err(message))) => self.messages.push(message),
                Some(None) => self
                    .messages
                    .push("The file dialog stopped unexpectedly".into()),
            }
        }
        if let Some((file, job)) = self.opening.take() {
            match job.result() {
                None => self.opening = Some((file, job)),
                Some(Some(Ok(opened))) => self.add(opened, context),
                Some(Some(Err(message))) => self.messages.push(message),
                Some(None) => self
                    .messages
                    .push(format!("Opening {} stopped unexpectedly", file.display())),
            }
        }
        // While the map moves to another coordinate system, a new layer would be placed in the old one.
        if self.opening.is_none()
            && self.moving.is_none()
            && let Some(file) = self.waiting.pop_front()
        {
            let (path, map) = (file.clone(), self.map.crs.clone());
            let job = Job::start(context, move || jobs::open(&path, None, map.as_ref()));
            self.opening = Some((file, job));
        }
    }

    fn receive_reloaded(&mut self, context: &egui::Context) {
        let mut finished = Vec::new();
        self.reloading.retain(|(layer, job)| match job.result() {
            None => true,
            Some(result) => {
                finished.push((*layer, result));
                false
            }
        });
        for (layer, result) in finished {
            match result.unwrap_or_else(|| Err("Opening it stopped unexpectedly".into())) {
                Ok(opened) => {
                    let temporary = (self.shown.get(&layer)).and_then(|it| it.temporary.clone());
                    self.refresh(layer, opened, temporary, context);
                }
                Err(message) => {
                    if let Some(shown) = self.shown.get_mut(&layer) {
                        shown.problem = Some(message);
                    }
                }
            }
        }
    }

    fn receive_overviews(&mut self, context: &egui::Context) {
        if let Some(build) = self.building.take() {
            match build.job.result() {
                None => self.building = Some(build),
                Some(Some(Built::Done { overviews, opened })) => {
                    self.refresh(build.layer, *opened, overviews, context);
                }
                Some(Some(Built::Stopped)) => {
                    self.go_without(build.layer, "building them was stopped".into());
                }
                Some(Some(Built::Failed(message))) => self.go_without(build.layer, message),
                Some(None) => {
                    self.go_without(build.layer, "building them stopped unexpectedly".into());
                }
            }
        }
        while self.building.is_none()
            && let Some((layer, replace)) = self.to_build.pop_front()
        {
            if let Some(shown) = self.shown.get(&layer) {
                let (file, map) = (shown.file.clone(), self.map.crs.clone());
                let closer = self.reader.closer();
                let build = Build::start(context, layer, file, replace, map, closer);
                self.building = Some(build);
            }
        }
    }

    fn go_without(&mut self, layer: LayerId, reason: String) {
        if let Some(shown) = self.shown.get_mut(&layer) {
            shown.overviews = Overviews::Missing(reason);
            // The layer may have been taken from the reader, to replace what is beside the file.
            self.read_anew(layer);
        }
    }

    fn receive_moved(&mut self, context: &egui::Context) {
        let Some((crs, job)) = self.moving.take() else {
            return;
        };
        match job.result() {
            None => self.moving = Some((crs, job)),
            Some(None) => self
                .messages
                .push("Changing the coordinate system stopped unexpectedly".into()),
            Some(Some(positions)) => {
                let old = self.map.crs.replace(crs.clone());
                self.tiles.clear();
                self.division = None;
                for (layer, position) in positions {
                    if let Some(shown) = self.shown.get_mut(&layer) {
                        shown.position = position;
                        self.read_anew(layer);
                    }
                }
                self.view = self.view.and_then(|view| view.moved(&old?, &crs));
                self.history = History::default();
                context.request_repaint();
            }
        }
    }

    /// Adds a file that has been opened as a layer.
    fn add(&mut self, opened: Opened, context: &egui::Context) {
        let info = opened.info.clone();
        let file = info.path.clone();
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        let layer = self.map.add(name, LayerData::Raster(Box::new(info)));
        let shown = Shown {
            file,
            look: opened.look.clone(),
            temporary: None,
            overviews: Overviews::Fine,
            position: opened.position.clone(),
            has_position: true,
            has_crs: true,
            has_wide_blocks: false,
            number: 0,
            problem: None,
        };
        self.shown.insert(layer, shown);
        if opened.needs_overviews {
            self.to_build.push_back((layer, false));
        }
        self.refresh(layer, opened, None, context);
    }

    /// Shows a layer as its file has just been found to be.
    fn refresh(
        &mut self,
        layer: LayerId,
        opened: Opened,
        temporary: Option<Arc<TemporaryOverviews>>,
        context: &egui::Context,
    ) {
        let is_asked = (self.building.as_ref()).is_some_and(|build| build.layer == layer)
            || self.to_build.iter().any(|(next, _)| *next == layer);
        // A layer that has been removed meanwhile.
        let Some(shown) = self.shown.get_mut(&layer) else {
            return;
        };
        shown.look = opened.look;
        shown.position = opened.position;
        shown.has_position = opened.has_position;
        shown.has_crs = opened.info.crs.is_some();
        let blocks = opened
            .info
            .bands
            .first()
            .map_or(0, |band| band.block_size.0);
        shown.has_wide_blocks = blocks > WIDE;
        shown.problem = None;
        shown.overviews = match (&temporary, &shown.overviews) {
            _ if is_asked => Overviews::Asked,
            (Some(temporary), _) => Overviews::Temporary(temporary.reason.to_string()),
            _ if opened.has_old_overviews => Overviews::Old,
            _ if !opened.needs_overviews => Overviews::Fine,
            (None, Overviews::Missing(reason)) => Overviews::Missing(reason.clone()),
            _ => Overviews::Missing("the file has none".into()),
        };
        shown.temporary = temporary;
        if let Some(layer) = self.map.layer_mut(layer) {
            layer.data = LayerData::Raster(Box::new(opened.info));
        }
        self.read_anew(layer);
        context.request_repaint();
    }

    /// Has the reader draw a layer again, from what is known about it now.
    fn read_anew(&mut self, layer: LayerId) {
        let Some(shown) = self.shown.get_mut(&layer) else {
            return;
        };
        self.last_number += 1;
        shown.number = self.last_number;
        let source = shown.position.is_ok().then(|| Source {
            number: shown.number,
            file: shown.file.clone(),
            overviews: shown.temporary.clone(),
            look: shown.look.clone(),
            map: self.map.crs.clone(),
            has_wide_blocks: shown.has_wide_blocks,
        });
        self.reader.set_source(layer, source);
    }

    fn act(&mut self, action: Action, context: &egui::Context) {
        match action {
            Action::ZoomTo(layer) => {
                if let Some(position) = self.position(layer) {
                    self.view = Some(View::of(&position.extent, self.canvas.size()));
                }
            }
            Action::ActualSize(layer) => self.show_actual_size(layer, context),
            Action::Move(layer, place) => self.map.move_to(layer, place),
            Action::Remove(layer) => self.remove(layer),
            Action::Reload(layer) => self.reload(layer, context),
            Action::BuildAgain(layer) => {
                if let Some(shown) = self.shown.get_mut(&layer) {
                    let replace = matches!(shown.overviews, Overviews::Old);
                    shown.overviews = Overviews::Asked;
                    self.to_build.push_back((layer, replace));
                }
            }
            Action::StopBuilding => {
                if let Some(build) = &self.building {
                    build.stop();
                }
            }
            Action::GiveUpOpening => self.opening = None,
            Action::ChooseCrs => self.crs_choice = Some(CrsChoice::new(&self.map)),
            Action::UseCrs(crs) => self.change_crs(crs, context),
        }
        context.request_repaint();
    }

    fn reload(&mut self, layer: LayerId, context: &egui::Context) {
        let Some(shown) = self.shown.get(&layer) else {
            return;
        };
        let (file, temporary) = (shown.file.clone(), shown.temporary.clone());
        let map = self.map.crs.clone();
        let job = Job::start(context, move || {
            jobs::open(&file, temporary.as_deref(), map.as_ref())
        });
        self.reloading.retain(|(other, _)| *other != layer);
        self.reloading.push((layer, job));
    }

    fn remove(&mut self, layer: LayerId) {
        self.map.remove(layer);
        self.shown.remove(&layer);
        self.reader.set_source(layer, None);
        self.tiles.remove(layer);
        self.to_build.retain(|(other, _)| *other != layer);
        self.reloading.retain(|(other, _)| *other != layer);
        if let Some(build) = self.building.as_ref().filter(|build| build.layer == layer) {
            build.stop();
        }
        if self.map.layers().is_empty() {
            self.view = None;
            self.division = None;
            self.history = History::default();
        }
    }

    /// Gives the map another coordinate system, once every layer has found its place in it.
    fn change_crs(&mut self, crs: Crs, context: &egui::Context) {
        if self.map.crs.as_ref() == Some(&crs) {
            return;
        }
        let layers: Vec<_> = (self.shown.iter())
            .map(|(layer, shown)| (*layer, shown.file.clone(), shown.temporary.clone()))
            .collect();
        let map = crs.clone();
        let place =
            move |(layer, file, overviews): (LayerId, PathBuf, Option<Arc<TemporaryOverviews>>)| {
                let position = jobs::place(&file, overviews.as_deref(), Some(&map));
                (layer, position)
            };
        let job = Job::start(context, move || layers.into_iter().map(place).collect());
        self.moving = Some((crs, job));
    }

    fn position(&self, layer: LayerId) -> Option<Position> {
        self.shown.get(&layer)?.position.as_ref().ok().copied()
    }

    /// The part of the map that holds every layer.
    fn everything(&self) -> Option<Area> {
        (self.map.layers().iter())
            .filter_map(|layer| self.position(layer.id()))
            .map(|position| position.extent)
            .reduce(|all, extent| all.with(&extent))
    }

    fn ask_for_files(&mut self, context: &egui::Context, frame: Option<&eframe::Frame>) {
        if self.asking.is_some() {
            return;
        }
        let mut dialog = rfd::FileDialog::new()
            .set_title("Open GeoTIFF files")
            .add_filter("GeoTIFF files", &["tif", "tiff", "TIF", "TIFF"])
            .add_filter("All files", &["*"]);
        if let Some(frame) = frame {
            dialog = dialog.set_parent(frame);
        }
        self.asking = Some(Job::start(context, move || open_dialog::ask(dialog)));
    }

    /// Half-built overviews are deleted by the thread that builds them, so it gets the time to do that. Temporary ones are
    /// deleted once no thread has them open.
    fn close(&mut self) {
        if let Some(build) = &self.building {
            build.stop();
        }
        self.reader.stop(Duration::from_secs(3));
        if let Some(build) = self.building.take() {
            build.job.wait(Duration::from_secs(5));
        }
        self.reloading.clear();
        self.shown.clear();
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.show(ui, Some(frame));
    }

    fn on_exit(&mut self) {
        self.close();
    }
}

fn open_raster(
    file: &Path,
    overviews: Option<&TemporaryOverviews>,
) -> Result<geotiffication_core::Raster, String> {
    match overviews {
        Some(overviews) => geotiffication_core::Raster::open_with(file, overviews),
        None => geotiffication_core::Raster::open(file),
    }
    .map_err(|error| error.to_string())
}
