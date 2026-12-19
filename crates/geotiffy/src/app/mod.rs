mod about;
mod analysing;
mod background;
mod basemaps;
mod canvas;
mod chart;
mod comparing;
mod computing;
mod downloads;
mod editing;
mod exporting;
mod files;
#[cfg(windows)]
mod helper_window;
mod identify;
mod jobs;
mod layers;
mod legend;
#[cfg(target_os = "macos")]
mod macos;
mod making;
mod measuring;
mod open_dialog;
mod panels;
mod projects;
mod reader;
mod saving;
mod settings;
#[cfg(any(windows, target_os = "macos"))]
mod shutdown;
mod sources;
mod status;
mod styling;
mod summing;
#[cfg(test)]
mod tests;
mod tiles;
mod vectors;
mod view;

use std::collections::{HashMap, VecDeque};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eframe::egui::{self, Key, Rect, Ui};
use geotiffy_core::{
    Area, Channel, Crs, Features, LayerData, LayerId, Map, PROJECT_ENDING, Project, RasterLayer,
    Reclassification, Row, Ruler, STYLE_SUFFIX, Style, Table, Within,
};

use about::About;
use analysing::Analysing;
use basemaps::Basemaps;
use comparing::Comparing;
use editing::Editor;
use exporting::Exporting;
use files::LayerFile;
use identify::{Asked, Identified};
use jobs::{Build, Built, Job, Opened, Position, Progress};
use layers::{Action, CrsChoice, PolygonsFor};
use making::{Around, Made, Maker, Making, Polygons};
use measuring::{Measured, Measuring};
use panels::Panel;
use reader::{Reader, Source, Version, What};
use sources::candidates;
use styling::Styling;
use tiles::{Division, Tiles};
use view::{History, View};

/// Opens the window, with a file or empty, and ends the program when it is closed.
pub fn run(file: Option<PathBuf>) -> Result<(), Box<dyn Error>> {
    crate::console::close_if_ours();
    let settings_file = geotiffy_core::settings_file();
    let problem = settings_file.as_deref().and_then(settings::problem_with);
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Geotiffy")
            .with_icon(icon())
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([480.0, 320.0]),
        persistence_path: settings_file,
        ..Default::default()
    };
    choose_graphics(&mut options);
    #[cfg(target_os = "macos")]
    macos::prepare();
    eframe::run_native(
        "geotiffy",
        options,
        Box::new(|context| {
            #[cfg(windows)]
            {
                use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
                helper_window::protect(helper_window::HELPER);
                if let Ok(handle) = context.window_handle()
                    && let RawWindowHandle::Win32(handle) = handle.as_raw()
                {
                    shutdown::watch(handle.hwnd.get() as _, &context.egui_ctx);
                }
            }
            #[cfg(target_os = "macos")]
            {
                shutdown::watch(&context.egui_ctx);
                macos::files::watch(&context.egui_ctx);
                macos::menu::set();
            }
            let mut app = App::new(&context.egui_ctx);
            let settings =
                (context.storage).and_then(|storage| eframe::get_value(storage, settings::KEY));
            app.use_settings(settings.unwrap_or_default());
            app.messages.extend(problem);
            app.waiting.extend(file);
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| format!("cannot open a window: {error}"))?;
    // All that writes has ended, but a thread may still be reading. An ordinary exit takes away the global data of GDAL and
    // PROJ while it uses them, which can crash.
    // SAFETY: ends the program at once.
    unsafe { libc::_exit(0) }
}

/// On Windows the taskbar, on Linux without Wayland the title bar. Wayland takes it from the menu entry instead.
fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../../../assets/icon.png"))
        .expect("a picture of our own")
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
    /// What the window knows about each raster layer of the map.
    shown: HashMap<LayerId, Shown>,
    /// And about each layer of points, lines and polygons.
    vectors: HashMap<LayerId, vectors::VectorShown>,
    /// Vector layers that are being read again, or placed again on the map.
    vector_jobs: Vec<vectors::VectorJob>,
    /// Files that tools wrote without a word of their coordinate system in them, such as contours in DXF.
    written_in: Vec<(PathBuf, Crs)>,
    /// Whether the tiles are laid out for vector layers alone.
    division_is_of_vectors: bool,
    /// Of the screen, as when the vector layers were last drawn.
    pixels_per_point: f32,
    reader: Reader,
    tiles: Tiles,
    basemaps: Basemaps,
    division: Option<Division>,
    /// `None` until there is something to show.
    view: Option<View>,
    history: History,
    /// The place of the map in the window, in the last frame.
    canvas: Rect,
    last_number: u64,

    waiting: VecDeque<PathBuf>,
    opening: Option<(PathBuf, Job<Result<Opened, String>>)>,
    /// A vector file that is being opened, in the place of `opening`.
    opening_vector: Option<vectors::Opening>,
    /// The layers of a project that are opened next, before what waits.
    project_layers: VecDeque<projects::Queued>,
    /// The layer of a project that is being opened.
    opening_layer: Option<projects::Queued>,
    loading_project: Option<(PathBuf, Job<Result<Project, String>>)>,
    /// A project that replaces the map once the user agrees.
    next_project: Option<projects::Next>,
    /// The project that the map was opened from or saved as.
    project: Option<projects::Current>,
    /// Raised when the map is emptied, so that what was begun for an older one is known.
    map_number: u64,
    /// What the user is asked about, since it would lose changes to the project.
    project_question: Option<Leaving>,
    saving_project: Option<projects::Saving>,
    /// A layer whose file is missing, and the file the user chose for it.
    finding_file: Option<(LayerId, Job<Chosen>)>,
    /// The files and projects opened last, the last one first.
    recent: Vec<PathBuf>,
    /// The folder that each file dialog was last left in.
    folders: open_dialog::Folders,
    reloading: Vec<(LayerId, Job<Result<Opened, String>>)>,
    asking: Option<Job<Result<Vec<PathBuf>, String>>>,
    /// Layers, and whether overviews that they have already are to be replaced.
    to_build: VecDeque<(LayerId, bool)>,
    building: Option<Build>,
    moving: Option<(Crs, Job<Vec<Moved>>)>,

    panels: [Panel; PANELS],
    /// Those of the last frame, for what is drawn while they are being shown.
    panels_open: [bool; PANELS],
    styling: Styling,
    exporting: Exporting,
    analysing: Analysing,
    editing: Editor,
    /// What the user is asked about, since it would lose edits that are not saved.
    question: Option<Leaving>,
    /// What to do once they are saved.
    after_saving: Option<Leaving>,
    /// The user has said that the window may close.
    may_close: bool,
    /// The panel to take polygons for.
    choosing_polygons: Option<(PolygonsFor, Job<ChosenPolygons>)>,
    loading_table: Option<Job<LoadedTable>>,
    /// The layer whose ranges are being found, and those that are next, with the part of the map that was seen.
    finding: Option<(LayerId, Job<Result<Style, String>>)>,
    to_find: VecDeque<(LayerId, Option<Area>)>,
    renaming: layers::Renaming,
    crs_choice: Option<CrsChoice>,
    messages: Vec<String>,
    about: Option<About>,

    /// Measures in the coordinate system beside it, which is that of the map in the last frame.
    ruler: Option<(Option<Crs>, Ruler)>,
    /// What the coordinate system beside it is made for, which a basemap can show.
    world: Option<(Crs, Option<Area>)>,
    /// The scale of the view beside it.
    scale: Option<(View, Option<f64>)>,
    /// The place on the map under the pointer, in the last frame.
    pointer: Option<(f64, f64)>,
    /// Whether something else than the map got the keys in the last frame.
    had_keys: bool,
    measuring: Option<Measuring>,
    measured: Option<Measured>,
    identified: Option<Identified>,
    /// Two layers that are beside each other on the map.
    comparing: Option<Comparing>,
    saving: Option<Saving>,
    /// Styles and tables.
    saving_files: Vec<Saving>,
    /// Styles that are being loaded or looked for, with the layers they are for.
    fetching_styles: Vec<(LayerId, Job<Fetched>)>,
}

struct Saving {
    /// What to tell the user, or `None` when no file was chosen.
    job: Job<Result<Option<String>, String>>,
    /// The user has chosen a file, and it is being written.
    is_writing: Arc<AtomicBool>,
}

const PANELS: usize = 7;

/// The places of some panels among the others.
const LAYERS: usize = 0;
const STYLE: usize = 2;
const EXPORT: usize = 3;
const ANALYSE: usize = 4;
const CHART: usize = 5;
const EDIT: usize = 6;

/// What gives up the edits of layers.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Leaving {
    Remove(LayerId),
    Reload(LayerId),
    Close,
    /// Empties the map.
    New,
    /// Opens the project that is next in place of the map.
    OpenProject,
}

/// `None` when no file was chosen.
type ChosenPolygons = Result<Option<Polygons>, String>;

/// `None` when no file was chosen.
type Chosen = Result<Option<PathBuf>, String>;

/// `None` when no file was chosen.
type LoadedTable = Result<Option<Vec<Row>>, String>;

/// `None` when no file was chosen.
type Fetched = Result<Option<Style>, String>;

type Moved = (LayerId, Result<Position, String>);

struct Shown {
    file: LayerFile,
    overviews: Overviews,
    position: Result<Position, String>,
    has_position: bool,
    has_crs: bool,
    has_wide_blocks: bool,
    /// Of the source that the reader has now.
    version: Version,
    problem: Option<String>,
    /// Why the style kept beside the file is not used.
    style_problem: Option<String>,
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

/// Why a layer has no place on the map for a moment, after the map has got another coordinate system.
const PLACING: &str = "It is being placed on the map.";

/// Blocks wider than this are decoded for a whole row of tiles at once.
const WIDE: usize = 2048;

impl App {
    fn new(context: &egui::Context) -> Self {
        App {
            map: Map::default(),
            shown: HashMap::new(),
            vectors: HashMap::new(),
            vector_jobs: Vec::new(),
            written_in: Vec::new(),
            division_is_of_vectors: false,
            pixels_per_point: 1.0,
            opening_vector: None,
            reader: Reader::new(context),
            tiles: Tiles::default(),
            basemaps: Basemaps::new(),
            division: None,
            view: None,
            history: History::default(),
            canvas: Rect::ZERO,
            last_number: 0,
            waiting: VecDeque::new(),
            project_layers: VecDeque::new(),
            opening_layer: None,
            loading_project: None,
            next_project: None,
            project: None,
            map_number: 0,
            project_question: None,
            saving_project: None,
            finding_file: None,
            recent: Vec::new(),
            folders: open_dialog::Folders::default(),
            opening: None,
            reloading: Vec::new(),
            asking: None,
            to_build: VecDeque::new(),
            building: None,
            moving: None,
            panels: [
                Panel::with_submenu("Layers", "Add a basemap"),
                Panel::new("Results"),
                Panel::closed("Style"),
                Panel::closed("Export"),
                Panel::closed("Analyse"),
                Panel::for_chart("Chart"),
                Panel::closed("Edit"),
            ],
            panels_open: [false; PANELS],
            styling: Styling::default(),
            exporting: Exporting::new(),
            analysing: Analysing::new(),
            editing: Editor::new(),
            question: None,
            after_saving: None,
            may_close: false,
            choosing_polygons: None,
            loading_table: None,
            finding: None,
            to_find: VecDeque::new(),
            renaming: None,
            crs_choice: None,
            messages: Vec::new(),
            about: None,
            ruler: None,
            world: None,
            scale: None,
            pointer: None,
            had_keys: false,
            measuring: None,
            measured: None,
            identified: None,
            comparing: None,
            saving: None,
            saving_files: Vec::new(),
            fetching_styles: Vec::new(),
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
        #[cfg(target_os = "macos")]
        self.waiting.extend(macos::files::take());
        self.follow_pixels(context.pixels_per_point());
        self.receive(&context);
        self.prepare_ruler();

        let bar = egui::Panel::bottom("status")
            .resizable(false)
            .exact_size(status::HEIGHT)
            .show(ui, |ui| ui.max_rect())
            .inner;
        let window = ui.available_rect_before_wrap();
        let mut actions = Vec::new();
        let mut panels = std::mem::replace(&mut self.panels, [""; PANELS].map(Panel::new));
        self.panels_open = panels.each_ref().map(|panel| panel.is_open);
        if !self.panels_open[EXPORT] {
            self.exporting.making.rest();
        }
        if !self.panels_open[ANALYSE] {
            self.analysing.computing.making.rest();
        }
        if !self.is_analysing() {
            self.analysing.rest();
        }
        if !self.panels_open[EDIT] {
            self.editing.stop_drawing();
        }
        panels[LAYERS].submenu.1 = self.basemap_choices();
        panels::show_docked(ui, &mut panels, &mut |index, ui| {
            self.show_panel(index, ui, &mut actions);
        });
        egui::CentralPanel::no_frame().show(ui, |ui| self.show_map(ui, frame));
        panels::show_floating(&context, window, &mut panels, &mut |index, ui| {
            self.show_panel(index, ui, &mut actions);
        });
        self.panels = panels;
        if let Some(chosen) = self.panels[LAYERS].chosen.take() {
            self.choose_basemap(chosen);
            context.request_repaint();
        }
        // After the map, so that it belongs to the view that is seen.
        self.show_status(
            &mut ui.new_child(egui::UiBuilder::new().max_rect(bar)),
            &mut actions,
        );

        if let Some(mut choice) = self.crs_choice.take()
            && choice.show(&context, &self.map, &mut actions)
        {
            self.crs_choice = Some(choice);
        }
        self.ask_before_leaving(&context);
        self.ask_about_project(&context);
        self.show_about(&context);
        self.show_basemap_windows(&context);
        actions.extend(self.editing_key(&context));
        for action in actions {
            self.act(action, &context, frame);
        }
        if context.input(|input| input.modifiers.command && input.key_pressed(Key::O)) {
            self.ask_for_files(&context, frame);
        }
        self.had_keys = context
            .memory(|memory| memory.focused().is_some() || memory.top_modal_layer().is_some())
            || egui::Popup::is_any_open(&context);
    }

    /// Whether Escape, Enter and Backspace are for the map. A field that they end, or a list that they close, has let go of them
    /// by the time the map is drawn, so it counts who had them in the last frame too.
    fn map_has_keys(&self, context: &egui::Context) -> bool {
        !self.had_keys && context.memory(|memory| memory.focused().is_none())
    }

    fn show_panel(&mut self, index: usize, ui: &mut Ui, actions: &mut Vec<Action>) {
        match index {
            1 => return self.show_results(ui, actions),
            STYLE => {
                let finding = self.finding.iter().map(|(layer, _)| layer);
                let finding: Vec<_> = finding
                    .chain(self.to_find.iter().map(|(it, _)| it))
                    .collect();
                return self.styling.show(ui, &self.map, &finding, actions);
            }
            EXPORT => {
                let rasters = candidates(&self.map, &self.shown);
                let around = Around {
                    map: self.map.crs(),
                    view: self.view.map(|view| view.area(self.canvas)),
                };
                let was_drawing = self.exporting.making.is_drawing();
                self.exporting.show(ui, &rasters, around, actions);
                if !was_drawing && self.exporting.making.is_drawing() {
                    self.stop_drawing_but(Some(EXPORT));
                }
                return;
            }
            ANALYSE => {
                let rasters = candidates(&self.map, &self.shown);
                let around = Around {
                    map: self.map.crs(),
                    view: self.view.map(|view| view.area(self.canvas)),
                };
                let was_drawing = self.analysing.computing.making.is_drawing();
                self.analysing.show(ui, &rasters, around, actions);
                if !was_drawing && self.analysing.computing.making.is_drawing() {
                    self.stop_drawing_but(Some(ANALYSE));
                }
                return;
            }
            EDIT => return self.show_editor(ui, actions),
            CHART => {
                let rasters = candidates(&self.map, &self.shown);
                return self.analysing.show_chart(ui, &rasters);
            }
            _ => {}
        }
        let name = |file: &Path| {
            let name = file.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        let opening = self.opening.iter().map(|(file, _)| file.as_path());
        let opening = opening.chain(self.opening_vector.iter().map(|it| it.file.as_path()));
        let of_project = (self.project_layers.iter()).filter_map(|queued| queued.layer.file());
        let lent = self.lent_styles();
        layers::Panel {
            lent,
            opening: opening
                .chain(of_project)
                .chain(self.waiting.iter().map(PathBuf::as_path))
                .map(name)
                .collect(),
            map: &mut self.map,
            shown: &self.shown,
            vectors: &self.vectors,
            basemaps: &self.basemaps,
            building: self.building.as_ref(),
            editing: &self.editing,
            renaming: &mut self.renaming,
            actions,
        }
        .show(ui);
    }

    /// Whether a panel is open that shows what the analysis finds.
    fn is_analysing(&self) -> bool {
        self.panels_open[ANALYSE] || self.panels_open[CHART]
    }

    fn show_results(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        if self.analysing.summing.has_results() {
            let rasters = candidates(&self.map, &self.shown);
            (self.analysing.summing).show_results(ui, &rasters, actions);
            ui.separator();
        }
        let measured = self.measuring.as_ref().zip(self.measured.as_ref());
        if let Some((measuring, measured)) = measured {
            measuring::show(ui, measuring, measured);
        }
        if let Some(identified) = &self.identified {
            if measured.is_some() {
                ui.separator();
            }
            let compared = (self.comparing.as_ref()).map(|it| [it.left, it.right]);
            identified.show(ui, &self.map, compared);
        } else if measured.is_none() {
            let hint = match self.map.layers().is_empty() {
                true => "Nothing to show yet.",
                false => "Click on the map to see the values there.",
            };
            ui.weak(hint);
        }
    }

    fn show_status(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let ruler = self.ruler.as_ref().map(|(_, ruler)| ruler);
        let is_known = |(view, _): &(View, Option<f64>)| Some(*view) == self.view;
        if !self.scale.as_ref().is_some_and(is_known) {
            let scale = |view| (view, ruler.and_then(|ruler| status::scale(ruler, view)));
            self.scale = self.view.map(scale);
        }
        let status = status::Status {
            pointer: self.pointer,
            view: self.view,
            crs: self.shown_crs(),
            ruler,
            scale: self.scale.and_then(|(_, scale)| scale),
        };
        status.show(ui, actions);
    }

    fn prepare_ruler(&mut self) {
        let is_ready =
            (self.ruler.as_ref()).is_some_and(|(crs, _)| crs.as_ref() == self.shown_crs());
        if !is_ready {
            let crs = self.shown_crs().cloned();
            // A system that is incomplete has no place on the earth: then the map is flat.
            let ruler = Ruler::new(crs.as_ref()).or_else(|_| Ruler::new(None));
            self.ruler = ruler.ok().map(|ruler| (crs, ruler));
            self.scale = None;
        }
        let has_basemap =
            |layer: &geotiffy_core::Layer| matches!(layer.data, LayerData::Basemap(_));
        let crs = self.shown_crs().cloned();
        if self.map.layers().iter().any(has_basemap)
            && self.world.as_ref().map(|(known, _)| known) != crs.as_ref()
        {
            self.world = crs.map(|crs| {
                let extent = crs.extent();
                (crs, extent)
            });
        }
    }

    /// Takes in what the threads have finished, and starts what is next.
    fn receive(&mut self, context: &egui::Context) {
        let news = self.tiles.take(
            context,
            || self.reader.next_drawn(),
            |layer| {
                let raster = self.shown.get(&layer).map(|shown| shown.version);
                raster.or_else(|| self.vectors.get(&layer).map(|shown| shown.version))
            },
        );
        for (layer, problem) in news.problems {
            if let Some(shown) = self.shown.get_mut(&layer) {
                let problem = || format!("Part of it cannot be read: {problem}");
                shown.problem.get_or_insert_with(problem);
            } else if let Some(shown) = self.vectors.get_mut(&layer) {
                let problem = || format!("Part of it cannot be drawn: {problem}");
                shown.problem.get_or_insert_with(problem);
            }
        }
        if news.has_more {
            context.request_repaint();
        }
        self.basemaps.receive(context);
        self.receive_moved(context);
        self.receive_reloaded(context);
        self.receive_vector_jobs(context);
        self.receive_overviews(context);
        self.receive_edits(context);
        self.receive_styles();
        self.receive_ranges(context);
        self.receive_made(context);
        self.receive_projects(context);
        self.give_up_unwanted_project();
        self.receive_found_file();
        self.analysing.summing.receive(context);
        if self.is_analysing() {
            let rasters = candidates(&self.map, &self.shown);
            (self.analysing).ask(context, &rasters, self.map.crs());
        }
        if let Some(identified) = &mut self.identified {
            identified.receive();
        }
        if let Some(saving) = self.saving.take() {
            match saving.job.result() {
                None => self.saving = Some(saving),
                Some(Some(Ok(message))) => self.messages.extend(message),
                Some(Some(Err(message))) => self.messages.push(message),
                Some(None) => self
                    .messages
                    .push("Saving the picture stopped unexpectedly".into()),
            }
        }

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
            let failed = match job.result() {
                None => {
                    self.opening = Some((file.clone(), job));
                    None
                }
                Some(Some(Ok(opened))) => {
                    let added = self.add(opened, context);
                    match self.opening_layer.take() {
                        Some(queued) => self.opened_queued(queued, Some(added)),
                        None => self.opened(&file),
                    }
                    None
                }
                Some(Some(Err(message))) => Some(message),
                Some(None) => Some(format!("Opening {} stopped unexpectedly", file.display())),
            };
            match (failed, self.opening_layer.take()) {
                // A layer of a project keeps its place.
                (Some(message), Some(queued)) => self.not_opened(queued, message),
                (Some(message), None) => {
                    self.forget(&file);
                    self.messages.push(message);
                }
                (None, queued) => self.opening_layer = queued,
            }
        }
        self.receive_opened_vector(context);
        // While the map moves to another coordinate system, a new layer would be placed in the old one. A project replaces
        // the map, so what comes after it waits.
        let is_free = self.opening.is_none()
            && self.opening_vector.is_none()
            && self.moving.is_none()
            && self.loading_project.is_none()
            && self.next_project.is_none();
        if !is_free {
            return;
        }
        if let Some(queued) = self.project_layers.pop_front() {
            self.open_queued(queued, context);
        } else if let Some(file) = self.waiting.pop_front() {
            if Project::is_project(&file) {
                return self.load_project(file, context);
            }
            if Features::is_named_so(&file) {
                return self.open_vector(file, None, context);
            }
            let (path, map) = (file.clone(), self.crs_for_a_raster());
            let job = Job::start(context, move || {
                jobs::open(&LayerFile::new(path), map.as_ref(), None)
            });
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
                    self.analysing.forget(layer);
                    self.refresh(layer, opened, context);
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
                Some(Some(Built::Done(opened))) => {
                    for layer in self.with_same_file(build.layer) {
                        self.editing.forget_unedited(layer);
                    }
                    self.refresh(build.layer, *opened, context);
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
                let (file, map) = (shown.file.clone(), self.map.crs().cloned());
                let style = self.style(layer).cloned();
                let closer = self.reader.closer();
                let build = Build::start(context, layer, file, replace, map, style, closer);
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
                let old = self.shown_crs().cloned();
                self.map.set_crs(Some(crs.clone()));
                self.tiles.clear();
                self.division = None;
                let mut others: Vec<LayerId> = self.shown.keys().copied().collect();
                for (layer, position) in positions {
                    if let Some(shown) = self.shown.get_mut(&layer) {
                        shown.position = position;
                        self.read_anew(layer);
                        others.retain(|other| *other != layer);
                    }
                }
                // Those that were added meanwhile.
                for layer in others {
                    if let Some(shown) = self.shown.get_mut(&layer) {
                        shown.position = Err(PLACING.into());
                        self.read_anew(layer);
                    }
                    self.reload(layer, context);
                }
                self.place_vectors_again(context);
                self.follow_crs(old, &crs, context);
            }
        }
    }

    /// Takes the view, and what was drawn or clicked on the map, from the coordinate system that the map was shown in to
    /// the one it has now.
    fn follow_crs(&mut self, old: Option<Crs>, crs: &Crs, context: &egui::Context) {
        if let Some(old) = &old {
            if let Some(measuring) = &mut self.measuring {
                measuring.move_to(old, crs);
            }
            for maker in Maker::ALL {
                if let Some(drawing) = &mut self.making(maker).drawing {
                    drawing.move_to(old, crs);
                }
            }
            if let Some(drawing) = &mut self.editing.drawing {
                drawing.move_to(old, crs);
            }
            for drawing in self.analysing.drawings().into_iter().flatten() {
                drawing.move_to(old, crs);
            }
            let identified = self.identified.take();
            self.identified = identified.and_then(|it| it.moved(old, crs));
        }
        self.view = self.view.and_then(|view| view.moved(&old?, crs));
        if let Some((identified, view)) = self.identified.as_mut().zip(self.view) {
            identified.name_place(view.scale);
        }
        self.history = History::default();
        context.request_repaint();
    }

    /// The coordinate system to place a raster in that is about to be opened. `None` while a vector layer set that of the
    /// map: a raster that has one replaces it, and so lies at its own coordinates.
    fn crs_for_a_raster(&self) -> Option<Crs> {
        match self.map.will_follow_a_raster() {
            true => None,
            false => self.map.crs().cloned(),
        }
    }

    /// Adds a file that has been opened as a layer.
    fn add(&mut self, opened: Opened, context: &egui::Context) -> LayerId {
        let (info, style) = (opened.info.clone(), opened.style.clone());
        let mut file = opened.file.clone();
        if let Some(other) = (self.shown.values()).find(|it| it.file.is_same_file(&file)) {
            file.share_gate(&other.file);
        }
        let name = info.path.file_stem().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        // The raster sets the system of a map that held only basemaps, so what was seen before has no meaning in it. A
        // project brings its own view.
        if self.map.crs().is_none() && basemaps::is_bare(&self.map) && self.opening_layer.is_none()
        {
            self.start_over();
        }
        let data = LayerData::Raster(Box::new(RasterLayer { info, style }));
        let before = self.map.crs().cloned();
        let shown_before = self.shown_crs().cloned();
        let layer = self.map.add(name, data);
        let mut opened = Opened { file, ..opened };
        if let (Some(_), Some(now)) = (&before, self.map.crs().cloned())
            && before.as_ref() != Some(&now)
        {
            // This raster replaced what a vector layer had set. It was placed at its own coordinates, which are those of
            // the map now, and everything else follows.
            opened.map = Some(now.clone());
            self.tiles.clear();
            self.division = None;
            self.place_vectors_again(context);
            self.follow_crs(shown_before, &now, context);
        }
        if opened.info.crs.is_none() {
            // Without a coordinate system it lies at its own numbers on any map, so it is placed as the map is now.
            opened.map = self.map.crs().cloned();
        }
        let shown = Shown {
            file: opened.file.clone(),
            overviews: Overviews::Fine,
            position: opened.position.clone(),
            has_position: true,
            has_crs: true,
            has_wide_blocks: false,
            version: Version { file: 0, style: 0 },
            problem: None,
            style_problem: opened.style_problem.clone(),
        };
        self.shown.insert(layer, shown);
        if opened.needs_overviews {
            self.to_build.push_back((layer, false));
        }
        self.refresh(layer, opened, context);
        layer
    }

    /// Shows a layer as its file has just been found to be.
    fn refresh(&mut self, layer: LayerId, opened: Opened, context: &egui::Context) {
        // What was asked for before knows less.
        self.reloading.retain(|(other, _)| *other != layer);
        let is_asked = (self.building.as_ref()).is_some_and(|build| build.layer == layer)
            || self.to_build.iter().any(|(next, _)| *next == layer);
        // A layer that has been removed meanwhile.
        let Some(shown) = self.shown.get_mut(&layer) else {
            return;
        };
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
        shown.overviews = match (opened.file.overviews(), &shown.overviews) {
            _ if is_asked => Overviews::Asked,
            (Some(temporary), _) => Overviews::Temporary(temporary.reason.to_string()),
            _ if opened.has_old_overviews => Overviews::Old,
            _ if !opened.needs_overviews => Overviews::Fine,
            (None, Overviews::Missing(reason)) => Overviews::Missing(reason.clone()),
            _ => Overviews::Missing("the file has none".into()),
        };
        shown.file = opened.file;
        // As with a first layer. The others have no system either, so they stay where they are.
        if self.map.crs().is_none() {
            self.map.set_crs(opened.info.crs.clone());
        }
        if let Some(LayerData::Raster(raster)) = self.map.layer_mut(layer).map(|it| &mut it.data) {
            raster.info = opened.info;
            if let Err(error) = raster.style.check(&raster.info) {
                let file = raster.info.path.display();
                (self.messages).push(format!("{file} is shown in its first style again: {error}"));
                raster.style = opened.style;
            } else if !raster.style.take_ranges(&opened.style) {
                // It has changed since the file was asked.
                self.to_find.push_back((layer, None));
            }
        }
        if opened.map.as_ref() != self.map.crs() {
            // The map has got another system while the file was being opened.
            if let Some(shown) = self.shown.get_mut(&layer) {
                shown.position = Err(PLACING.into());
            }
            self.reload(layer, context);
        }
        self.read_anew(layer);
        // What was found out at the clicked place may be different now.
        if let Some((identified, view)) = self.identified.as_ref().zip(self.view) {
            self.identify(identified.place(), view, context);
        }
        context.request_repaint();
    }

    /// Has the reader open the file of a layer again and draw it, from what is known about it now.
    fn read_anew(&mut self, layer: LayerId) {
        self.last_number += 1;
        if let Some(shown) = self.shown.get_mut(&layer) {
            shown.version.file = self.last_number;
        }
        self.draw_anew(layer);
    }

    /// Has the reader draw a layer again in the style it has now.
    fn draw_anew(&mut self, layer: LayerId) {
        self.draw_alone_anew(layer);
        if let Some(other) = self.coloured_with(layer) {
            self.draw_alone_anew(other);
        }
    }

    fn draw_alone_anew(&mut self, layer: LayerId) {
        let Some(style) = self.drawn_style(layer) else {
            return;
        };
        let Some(shown) = self.shown.get_mut(&layer) else {
            return;
        };
        self.last_number += 1;
        shown.version.style = self.last_number;
        let source = shown.position.is_ok().then(|| Source {
            version: shown.version,
            what: What::Raster {
                file: shown.file.clone(),
                style: Box::new(style),
                map: self.map.crs().cloned(),
                has_wide_blocks: shown.has_wide_blocks,
            },
        });
        // While the file is being replaced it stays closed. Then the layer is read anew.
        let gate = shown.file.gate().clone();
        gate.unless_shut(|| self.reader.set_source(layer, source));
    }

    fn act(&mut self, action: Action, context: &egui::Context, frame: Option<&eframe::Frame>) {
        match action {
            Action::ZoomTo(layer) => {
                if let Some(extent) = self.extent(layer) {
                    self.view = Some(View::of(&extent, self.canvas.size()));
                }
            }
            Action::ActualSize(layer) => self.show_actual_size(layer, context),
            Action::Move(layer, place) => self.map.move_to(layer, place),
            Action::Remove(layer) => self.leave(Leaving::Remove(layer), context),
            Action::Reload(layer) => self.leave(Leaving::Reload(layer), context),
            Action::BuildAgain(layer) => {
                if let Some(shown) = self.shown.get_mut(&layer) {
                    let replace = matches!(shown.overviews, Overviews::Old);
                    shown.overviews = Overviews::Asked;
                    self.to_build.push_back((layer, replace));
                }
            }
            Action::StopBuilding => {
                if let Some(build) = &self.building {
                    build.progress.stop();
                }
            }
            Action::GiveUpOpening => {
                self.opening = None;
                self.give_up_vector();
                if let Some(queued) = self.opening_layer.take() {
                    self.not_opened(queued, "Its opening was stopped.".into());
                }
            }
            Action::FindFile(layer) => self.find_file(layer, context, frame),
            Action::AgreeToBasemap(key) => {
                self.basemaps.agreed.insert(key);
            }
            Action::AddService(layer) => self.add_service_of(layer),
            Action::TryBasemapAgain(layer) => self.basemaps.try_again(layer),
            Action::ChooseCrs => self.crs_choice = Some(CrsChoice::new(&self.map)),
            Action::UseCrs(crs) => self.change_crs(crs, context),
            Action::ShowStyle(layer) => {
                self.styling.layer = Some(layer);
                self.panels[STYLE].is_open = true;
            }
            Action::ShowExport(layer) => {
                self.exporting.choose(layer);
                self.panels[EXPORT].is_open = true;
            }
            Action::ShowEditor(layer) => {
                self.show_editor_of(layer);
            }
            Action::Edit(layer, step) => self.edit(layer, step, context),
            Action::SaveEditsAs(layer) => self.ask_where_to_save_edits(layer, context, frame),
            Action::Write(maker) => self.ask_where_to_write(maker, context, frame),
            Action::ShowAnalysis(layer) => {
                self.analysing.choose(layer);
                self.panels[ANALYSE].is_open = true;
                self.panels[CHART].is_open |= self.analysing.has_chart();
            }
            Action::Compare(left, right) => self.compare(left, right),
            Action::ShowChart(is_open) => self.panels[CHART].is_open = is_open,
            Action::Draw => {
                self.stop_drawing_but(Some(ANALYSE));
                self.analysing.draw();
            }
            Action::CloseNumbers => self.analysing.summing.close(),
            Action::SaveTable {
                table,
                name,
                sources,
            } => self.save_table(*table, &name, sources, context, frame),
            Action::ChoosePolygons(purpose) => self.choose_polygons(purpose, context, frame),
            Action::LoadTable => self.load_table(context, frame),
            Action::ChangeStyle(layer, style) => self.change_style(layer, *style),
            Action::LookAgain(layer) => self.find_ranges(layer),
            Action::UseStyle(layer, style) => self.use_style(layer, *style),
            Action::SaveStyle(layer) => self.save_style(layer, context),
            Action::SaveStyleAs(layer) => self.save_style_as(layer, context, frame),
            Action::LoadStyle(layer) => self.load_style(layer, context, frame),
            Action::FirstStyle(layer) => {
                if let Some(shown) = self.shown.get(&layer) {
                    let file = shown.file.clone();
                    let find = move || jobs::first_style(&file).map(Some);
                    self.fetching_styles
                        .push((layer, Job::start(context, find)));
                }
            }
        }
        context.request_repaint();
    }

    fn reload(&mut self, layer: LayerId, context: &egui::Context) {
        let Some(shown) = self.shown.get(&layer) else {
            return self.reload_vector(layer, context);
        };
        let file = shown.file.clone();
        let (map, style) = (self.map.crs().cloned(), self.style(layer).cloned());
        let job = Job::start(context, move || {
            jobs::open(&file, map.as_ref(), style.as_ref())
        });
        self.reloading.retain(|(other, _)| *other != layer);
        self.reloading.push((layer, job));
    }

    fn remove(&mut self, layer: LayerId) {
        self.editing.forget(layer);
        let old = self.shown_crs().cloned();
        self.map.remove(layer);
        self.basemaps.forget(layer);
        self.shown.remove(&layer);
        self.forget_vector(layer);
        self.analysing.forget(layer);
        self.reader.set_source(layer, None);
        self.tiles.remove(layer);
        self.to_build.retain(|(other, _)| *other != layer);
        self.reloading.retain(|(other, _)| *other != layer);
        self.to_find.retain(|(other, _)| *other != layer);
        self.fetching_styles.retain(|(other, _)| *other != layer);
        if self
            .finding
            .as_ref()
            .is_some_and(|(other, _)| *other == layer)
        {
            self.finding = None;
        }
        if let Some(build) = self.building.as_ref().filter(|build| build.layer == layer) {
            build.progress.stop();
        }
        if self.map.layers().is_empty() {
            self.start_over();
        } else if basemaps::is_bare(&self.map) && self.shown_crs() != old.as_ref() {
            // The basemap goes on showing the same place.
            let view = self.view.zip(old.as_ref()).zip(self.shown_crs());
            let view = view.and_then(|((view, old), new)| view.moved(old, new));
            self.start_over();
            self.view = view;
        } else if !self.division_is_of_vectors
            && !self.vectors.is_empty()
            && !(self.map.layers().iter()).any(|layer| self.position(layer.id()).is_some())
        {
            // The last raster has gone and vector layers stay: the tiles no longer follow its pixels, and those of the
            // next raster are shown as they are.
            self.lay_tiles_anew();
        }
    }

    /// Forgets what belongs to the places of a map whose coordinate system is gone.
    fn start_over(&mut self) {
        self.view = None;
        self.division = None;
        self.history = History::default();
        self.measuring = None;
        self.editing.drawing = None;
        for drawing in self.analysing.drawings() {
            *drawing = None;
        }
        self.identified = None;
    }

    /// Gives the map another coordinate system, once every layer has found its place in it.
    fn change_crs(&mut self, crs: Crs, context: &egui::Context) {
        // The user's choice is a change to a project, also while its layers still open and would set the system.
        if let Some(current) = &mut self.project {
            current.follows_layers = false;
        }
        if self.map.crs() == Some(&crs) {
            // Chosen all the same: no raster replaces it now.
            self.map.set_crs(Some(crs));
            return;
        }
        let layers: Vec<_> = (self.shown.iter())
            .map(|(layer, shown)| (*layer, shown.file.clone()))
            .collect();
        let map = crs.clone();
        let place =
            move |(layer, file): (LayerId, LayerFile)| (layer, jobs::place(&file, Some(&map)));
        let job = Job::start(context, move || layers.into_iter().map(place).collect());
        self.moving = Some((crs, job));
    }

    fn style(&self, layer: LayerId) -> Option<&Style> {
        match &self.map.layer(layer)?.data {
            LayerData::Raster(raster) => Some(&raster.style),
            _ => None,
        }
    }

    fn set_style(&mut self, layer: LayerId, style: Style) {
        if let Some(LayerData::Raster(raster)) = self.map.layer_mut(layer).map(|it| &mut it.data) {
            raster.style = style;
        }
    }

    /// Draws a layer in another style, once the ranges that it asks for have been found.
    fn change_style(&mut self, layer: LayerId, mut style: Style) {
        let Some(before) = self.style(layer) else {
            return;
        };
        let has_ranges = style.take_ranges(before);
        let is_drawn = style.looks_like(before);
        self.set_style(layer, style);
        match has_ranges {
            // Only a name is different.
            true if is_drawn => {}
            true => self.draw_anew(layer),
            false => self.find_ranges(layer),
        }
    }

    /// Gives a layer a style from elsewhere, if it suits the file.
    fn use_style(&mut self, layer: LayerId, style: Style) {
        let Some(LayerData::Raster(raster)) = self.map.layer(layer).map(|it| &it.data) else {
            return;
        };
        match style.check(&raster.info) {
            Ok(()) => self.change_style(layer, style),
            Err(error) => {
                let file = raster.info.path.display();
                self.messages
                    .push(format!("{file} keeps its style: {error}"));
            }
        }
    }

    fn receive_styles(&mut self) {
        let mut finished = Vec::new();
        self.saving_files
            .retain(|saving| match saving.job.result() {
                None => true,
                Some(result) => {
                    let stopped = || Err("Saving the file stopped unexpectedly".into());
                    finished.push(result.unwrap_or_else(stopped));
                    false
                }
            });
        for result in finished {
            self.messages.extend(result.unwrap_or_else(Some));
        }
        let mut fetched = Vec::new();
        self.fetching_styles
            .retain(|(layer, job)| match job.result() {
                None => true,
                Some(result) => {
                    let stopped = || Err("Loading the style stopped unexpectedly".into());
                    fetched.push((*layer, result.unwrap_or_else(stopped)));
                    false
                }
            });
        for (layer, result) in fetched {
            match result {
                Ok(Some(style)) => self.use_style(layer, style),
                Ok(None) => {}
                Err(message) => self.messages.push(message),
            }
        }
    }

    /// Writes the style beside the file. It is ours to replace there.
    fn save_style(&mut self, layer: LayerId, context: &egui::Context) {
        let Some(style) = self.style(layer).cloned() else {
            return;
        };
        let Some(shown) = self.shown.get_mut(&layer) else {
            return;
        };
        shown.style_problem = None;
        let raster = shown.file.path().to_owned();
        let job = Job::start(context, move || {
            let file = Style::beside(&raster);
            match style.save(&file, &[&raster], true) {
                Ok(()) => Ok(Some(format!(
                    "Saved {}. The file opens in this style from now on.",
                    file.display()
                ))),
                Err(error) => Err(format!(
                    "{error}. The layer keeps its style until the window closes. To keep it, choose \"Save as\" and another folder."
                )),
            }
        });
        let is_writing = Arc::new(AtomicBool::new(true));
        self.saving_files.push(Saving { job, is_writing });
    }

    fn save_style_as(
        &mut self,
        layer: LayerId,
        context: &egui::Context,
        frame: Option<&eframe::Frame>,
    ) {
        let (Some(style), Some(shown)) = (self.style(layer).cloned(), self.shown.get(&layer))
        else {
            return;
        };
        let raster = shown.file.path().to_owned();
        let name = raster.file_stem().unwrap_or_default().to_string_lossy();
        let dialog = style_dialog(frame).set_file_name(format!("{name}{STYLE_SUFFIX}"));
        let is_writing = Arc::new(AtomicBool::new(false));
        let writing = is_writing.clone();
        let folders = self.folders.clone();
        let job = Job::start(context, move || {
            let Some(chosen) = open_dialog::ask_where_to_save(dialog, "Save the style", &folders)?
            else {
                return Ok(None);
            };
            writing.store(true, Ordering::Relaxed);
            let (file, overwrite) = saving::style_name(chosen);
            match style.save(&file, &[&raster], overwrite) {
                Ok(()) => Ok(Some(format!("Saved {}.", file.display()))),
                Err(error) => Err(error.to_string()),
            }
        });
        self.saving_files.push(Saving { job, is_writing });
    }

    fn save_table(
        &mut self,
        table: Table,
        name: &str,
        sources: Vec<PathBuf>,
        context: &egui::Context,
        frame: Option<&eframe::Frame>,
    ) {
        let mut dialog = rfd::FileDialog::new()
            .set_file_name(saving::possible_name(name))
            .add_filter("CSV tables", &["csv"]);
        if let Some(frame) = frame {
            dialog = dialog.set_parent(frame);
        }
        let folders = self.folders.clone();
        self.write_table(table, sources, context, move || {
            open_dialog::ask_where_to_save(dialog, "Save as CSV", &folders)
        });
    }

    /// `ask` finds out where to write, in the thread that does the work.
    fn write_table(
        &mut self,
        table: Table,
        sources: Vec<PathBuf>,
        context: &egui::Context,
        ask: impl FnOnce() -> Result<Option<PathBuf>, String> + Send + 'static,
    ) {
        let is_writing = Arc::new(AtomicBool::new(false));
        let writing = is_writing.clone();
        let job = Job::start(context, move || {
            let Some(chosen) = ask()? else {
                return Ok(None);
            };
            writing.store(true, Ordering::Relaxed);
            let (file, overwrite) = saving::csv_name(chosen);
            let sources: Vec<&Path> = sources.iter().map(PathBuf::as_path).collect();
            match table.save(&file, &sources, overwrite) {
                Ok(()) => Ok(Some(format!("Saved {}.", file.display()))),
                Err(error) => Err(error.to_string()),
            }
        });
        self.saving_files.push(Saving { job, is_writing });
    }

    fn load_style(
        &mut self,
        layer: LayerId,
        context: &egui::Context,
        frame: Option<&eframe::Frame>,
    ) {
        let dialog = style_dialog(frame);
        let folders = self.folders.clone();
        let job = Job::start(context, move || {
            match open_dialog::ask(dialog, "Load a style", &folders)?.first() {
                Some(file) => Style::load(file)
                    .map(Some)
                    .map_err(|error| error.to_string()),
                None => Ok(None),
            }
        });
        self.fetching_styles.push((layer, job));
    }

    fn find_ranges(&mut self, layer: LayerId) {
        self.to_find.retain(|(other, _)| *other != layer);
        let view = self.view.map(|view| view.area(self.canvas));
        self.to_find.push_back((layer, view));
    }

    /// One layer after the other, and each in the style it has by then: the user may be dragging a slider.
    fn receive_ranges(&mut self, context: &egui::Context) {
        if let Some((layer, job)) = self.finding.take() {
            match job.result() {
                None => self.finding = Some((layer, job)),
                Some(result) => {
                    let result = result
                        .unwrap_or_else(|| Err("Finding the range stopped unexpectedly".into()));
                    match (result, self.style(layer).cloned()) {
                        (Ok(found), Some(mut style)) => {
                            let is_next = self.to_find.iter().any(|(next, _)| *next == layer);
                            if !style.take_ranges(&found) && !is_next {
                                self.find_ranges(layer);
                            }
                            self.set_style(layer, style);
                        }
                        (Err(problem), _) => {
                            if let Some(shown) = self.shown.get_mut(&layer) {
                                shown.problem = Some(problem);
                            }
                        }
                        _ => {}
                    }
                    self.draw_anew(layer);
                    context.request_repaint();
                }
            }
        }
        while self.finding.is_none()
            && let Some((layer, view)) = self.to_find.pop_front()
        {
            let (Some(shown), Some(style)) = (self.shown.get(&layer), self.style(layer).cloned())
            else {
                continue;
            };
            let (file, map) = (shown.file.clone(), self.map.crs().cloned());
            // Without its place on the map, which not every layer has, when that does not matter.
            let is_seen = |channel: &Channel| channel.within == Within::View;
            let view = view.filter(|_| style.channels().iter().any(is_seen));
            let job = Job::start(context, move || {
                jobs::find_ranges(&file, map.as_ref(), &style, view)
            });
            self.finding = Some((layer, job));
        }
    }

    /// Where a raster layer lies on the map, and how large its pixels are there.
    fn position(&self, layer: LayerId) -> Option<Position> {
        self.shown.get(&layer)?.position.as_ref().ok().copied()
    }

    /// The part of the map that a layer of a file covers, whatever kind of file it is.
    fn extent(&self, layer: LayerId) -> Option<Area> {
        let raster = self.position(layer).map(|position| position.extent);
        raster.or_else(|| self.vector_extent(layer))
    }

    /// The part of the map that holds every layer.
    fn everything(&self) -> Option<Area> {
        (self.map.layers().iter())
            .filter_map(|layer| self.extent(layer.id()))
            .reduce(|all, extent| all.with(&extent))
            .or_else(|| basemaps::is_bare(&self.map).then(|| self.world())?)
    }

    /// What the coordinate system of the map is made for. `None` without a basemap that could show it.
    fn world(&self) -> Option<Area> {
        let (crs, extent) = self.world.as_ref()?;
        let has_basemap =
            |layer: &geotiffy_core::Layer| matches!(layer.data, LayerData::Basemap(_));
        let is_shown = Some(crs) == self.shown_crs() && self.map.layers().iter().any(has_basemap);
        extent.filter(|_| is_shown)
    }

    /// The layers that can be seen, from the top down.
    fn visible(&self) -> impl Iterator<Item = (&geotiffy_core::Layer, &Shown)> {
        (self.map.layers().iter())
            .filter(|layer| layer.is_visible && layer.opacity > 0.0)
            .filter_map(|layer| Some((layer, self.shown.get(&layer.id())?)))
            .filter(|(_, shown)| shown.position.is_ok())
    }

    /// Looks up what the files hold at a place on the map.
    fn identify(&mut self, place: (f64, f64), view: View, context: &egui::Context) {
        let layers = self.visible().map(|(layer, shown)| Asked {
            layer: layer.id(),
            file: shown.file.clone(),
        });
        let layers = layers.collect();
        let degrees = (self.ruler.as_ref()).and_then(|(_, ruler)| ruler.longitude_latitude(place));
        let text = status::place_text(place, view.scale);
        let map = self.map.crs().cloned();
        self.identified = Some(Identified::start(
            context, place, text, degrees, layers, map,
        ));
    }

    /// What the map shows now, to be drawn again for a picture.
    fn order(&self, pixels_per_point: f32) -> Option<saving::Order> {
        let view = self.view?;
        let (area, width, height) = saving::frame(view, self.canvas.size(), pixels_per_point);
        let line = (self.comparing.as_ref()).and_then(|it| it.line(self.canvas));
        let line = line.map(|ends| ends.map(|end| view.to_map(self.canvas, end)));
        let part = |layer: &geotiffy_core::Layer| {
            let within = match &self.comparing {
                Some(comparing) => Some(comparing.part_of(layer.id(), self.canvas, &area)?),
                None => None,
            };
            let content = match &layer.data {
                LayerData::Raster(_) => {
                    let shown = self.shown.get(&layer.id())?;
                    shown.position.as_ref().ok()?;
                    let style = self.drawn_style(layer.id())?;
                    saving::Content::Raster(shown.file.clone(), Box::new(style))
                }
                LayerData::Basemap(basemap) => {
                    let hidden =
                        self.basemaps
                            .hidden(layer.id(), &basemap.service, self.shown_crs());
                    let (service, level) = self.basemaps.in_view(layer.id())?;
                    hidden
                        .is_none()
                        .then_some(saving::Content::Basemap(service, level))?
                }
                LayerData::Vector(vector) => {
                    let placed = self.vectors.get(&layer.id())?.placed.as_ref().ok()?;
                    let style = vectors::in_pixels(vector.style, pixels_per_point);
                    saving::Content::Vector(placed.clone(), style)
                }
                _ => return None,
            };
            Some(saving::Part {
                content,
                opacity: layer.opacity,
                within,
            })
        };
        let layers = self.map.layers().iter().rev();
        let layers = layers.filter(|layer| layer.is_visible && layer.opacity > 0.0);
        Some(saving::Order {
            layers: layers.filter_map(part).collect(),
            web: self.basemaps.web.clone(),
            map: self.shown_crs().cloned(),
            area,
            width,
            height,
            line,
            scale: pixels_per_point,
        })
    }

    fn save_picture(&mut self, context: &egui::Context, frame: Option<&eframe::Frame>) {
        let Some(order) = self.order(context.pixels_per_point()) else {
            return;
        };
        let mut dialog = rfd::FileDialog::new()
            .set_file_name("map.png")
            .add_filter("PNG pictures", &["png"]);
        if let Some(frame) = frame {
            dialog = dialog.set_parent(frame);
        }
        let is_writing = Arc::new(AtomicBool::new(false));
        let writing = is_writing.clone();
        let folders = self.folders.clone();
        let job = Job::start(context, move || {
            let title = "Save the map as a picture";
            let Some(chosen) = open_dialog::ask_where_to_save(dialog, title, &folders)? else {
                return Ok(None);
            };
            writing.store(true, Ordering::Relaxed);
            let (file, overwrite) = saving::png_name(chosen);
            saving::save(&order, &file, overwrite).map(Some)
        });
        self.saving = Some(Saving { job, is_writing });
    }

    fn making(&mut self, maker: Maker) -> &mut Making {
        match maker {
            Maker::Export => &mut self.exporting.making,
            Maker::Analysis => &mut self.analysing.computing.making,
        }
    }

    fn ask_where_to_write(
        &mut self,
        maker: Maker,
        context: &egui::Context,
        frame: Option<&eframe::Frame>,
    ) {
        let Some(order) = self.order_for(maker) else {
            return;
        };
        let (kind, endings) = order.kind();
        let title = match maker {
            Maker::Export => "Export to a GeoTIFF file",
            Maker::Analysis => "Write to a file",
        };
        let mut dialog = rfd::FileDialog::new()
            .set_file_name(order.suggested_name())
            .add_filter(kind, endings);
        if let Some(frame) = frame {
            dialog = dialog.set_parent(frame);
        }
        let folders = self.folders.clone();
        let ask = move || open_dialog::ask_where_to_save(dialog, title, &folders);
        self.write(maker, order, context, ask);
    }

    /// What the panel describes. `None` while something in it does not fit together.
    fn order_for(&mut self, maker: Maker) -> Option<making::Order> {
        let mut order = self.making(maker).order()?;
        let layers = self.map.layers().iter().filter_map(|layer| {
            let shown = self.shown.get(&layer.id())?;
            Some((layer.name.clone(), shown.file.path().to_owned()))
        });
        // Those of vector layers too: contours are written as such a file, and must not replace one that the map shows.
        order.layers = layers.chain(self.vector_files()).collect();
        Some(order)
    }

    /// `ask` finds out where to write, in the thread that does the work.
    fn write(
        &mut self,
        maker: Maker,
        order: making::Order,
        context: &egui::Context,
        ask: impl FnOnce() -> Result<Option<PathBuf>, String> + Send + 'static,
    ) {
        let work = move |order: making::Order, progress: &Progress| match ask() {
            Ok(Some(chosen)) => {
                let (file, overwrite) = order.name(chosen);
                order.run(&file, overwrite, progress)
            }
            Ok(None) => Made::Nothing,
            Err(message) => Made::Failed(message),
        };
        self.making(maker).write(order, context, work);
    }

    fn choose_polygons(
        &mut self,
        purpose: PolygonsFor,
        context: &egui::Context,
        frame: Option<&eframe::Frame>,
    ) {
        if self.choosing_polygons.is_some() {
            return;
        }
        let mut dialog = rfd::FileDialog::new()
            .add_filter("GeoJSON and Shapefiles", &["geojson", "json", "shp"])
            .add_filter("All files", &["*"]);
        if let Some(frame) = frame {
            dialog = dialog.set_parent(frame);
        }
        let folders = self.folders.clone();
        let job = Job::start(context, move || {
            match open_dialog::ask(dialog, "Choose polygons", &folders)?.first() {
                Some(file) => Polygons::load(file).map(Some),
                None => Ok(None),
            }
        });
        self.choosing_polygons = Some((purpose, job));
    }

    fn load_table(&mut self, context: &egui::Context, frame: Option<&eframe::Frame>) {
        if self.loading_table.is_some() {
            return;
        }
        let mut dialog = rfd::FileDialog::new()
            .add_filter("Tables", &["csv", "tsv", "txt"])
            .add_filter("All files", &["*"]);
        if let Some(frame) = frame {
            dialog = dialog.set_parent(frame);
        }
        let folders = self.folders.clone();
        self.read_table(context, move || {
            open_dialog::ask(dialog, "Load a table of new values", &folders)
        });
    }

    /// `ask` finds out which file, in the thread that reads it.
    fn read_table(
        &mut self,
        context: &egui::Context,
        ask: impl FnOnce() -> Result<Vec<PathBuf>, String> + Send + 'static,
    ) {
        let job = Job::start(context, move || match ask()?.first() {
            Some(file) => Reclassification::load(file)
                .map(Some)
                .map_err(|error| error.to_string()),
            None => Ok(None),
        });
        self.loading_table = Some(job);
    }

    fn receive_made(&mut self, context: &egui::Context) {
        if let Some((purpose, job)) = self.choosing_polygons.take() {
            match job.result() {
                None => self.choosing_polygons = Some((purpose, job)),
                Some(Some(Ok(polygons))) => {
                    if let Some(polygons) = polygons {
                        match purpose {
                            PolygonsFor::File(maker) => self.making(maker).use_polygons(polygons),
                            PolygonsFor::Summing => self.analysing.summing.use_polygons(polygons),
                            PolygonsFor::Editing => self.editing.use_polygons(polygons),
                        }
                    }
                }
                Some(Some(Err(message))) => self.messages.push(message),
                Some(None) => (self.messages).push("Reading polygons stopped unexpectedly".into()),
            }
        }
        if let Some(job) = self.loading_table.take() {
            match job.result() {
                None => self.loading_table = Some(job),
                Some(Some(Ok(rows))) => {
                    if let Some(rows) = rows {
                        self.analysing.computing.use_rows(&rows);
                    }
                }
                Some(Some(Err(message))) => self.messages.push(message),
                Some(None) => (self.messages).push("Reading a table stopped unexpectedly".into()),
            }
        }
        for maker in Maker::ALL {
            self.making(maker).foretell(context);
            let Some(writing) = self.making(maker).writing.take() else {
                continue;
            };
            let (wrote, the_work) = match maker {
                Maker::Export => ("Exported", "The export"),
                Maker::Analysis => ("Wrote", "Writing the file"),
            };
            match writing.job.result() {
                None => {
                    // So that the bar moves.
                    context.request_repaint_after(Duration::from_millis(100));
                    self.making(maker).writing = Some(writing);
                }
                Some(Some(Made::Done(file))) => {
                    if writing.is_joined {
                        self.exporting.remember_joined(file.clone());
                    }
                    (self.messages).push(format!("{wrote} {}.", file.display()));
                    self.waiting.push_back(file);
                }
                Some(Some(Made::Drawn(file, contours, crs))) => {
                    self.messages.push(making::drawn_text(&file, &contours));
                    self.written_in.retain(|(written, _)| *written != file);
                    self.written_in.extend(crs.map(|crs| (file.clone(), crs)));
                    self.waiting.push_back(file);
                }
                Some(Some(Made::Nothing)) => {}
                Some(Some(Made::Failed(message))) => self.messages.push(message),
                Some(None) => (self.messages).push(format!("{the_work} stopped unexpectedly")),
            }
        }
    }

    fn ask_for_files(&mut self, context: &egui::Context, frame: Option<&eframe::Frame>) {
        if self.asking.is_some() {
            return;
        }
        let mut endings = projects::raster_endings();
        endings.extend(projects::vector_endings());
        endings.extend([PROJECT_ENDING.to_owned(), PROJECT_ENDING.to_uppercase()]);
        let mut dialog = rfd::FileDialog::new()
            .add_filter("Rasters, vector files and projects", &endings)
            .add_filter("All files", &["*"]);
        if let Some(frame) = frame {
            dialog = dialog.set_parent(frame);
        }
        let folders = self.folders.clone();
        self.asking = Some(Job::start(context, move || {
            open_dialog::ask(dialog, "Open files", &folders)
        }));
    }

    /// Half-built overviews and exports are deleted by the thread that makes them, so it gets the time to do that. Temporary ones are
    /// deleted once no thread has them open.
    fn close(&mut self) {
        if let Some(build) = &self.building {
            build.progress.stop();
        }
        self.exporting.making.stop();
        self.analysing.stop();
        self.editing.close();
        self.reader.stop(Duration::from_secs(3));
        for saving in self
            .saving
            .take()
            .into_iter()
            .chain(self.saving_files.drain(..))
        {
            if saving.is_writing.load(Ordering::Relaxed) {
                saving.job.wait(Duration::from_secs(5));
            }
        }
        if let Some(saving) = self.saving_project.take()
            && saving.is_writing.load(Ordering::Relaxed)
        {
            saving.job.wait(Duration::from_secs(5));
        }
        if let Some(build) = self.building.take() {
            build.job.wait(Duration::from_secs(5));
        }
        // One that still asks where to write has nothing to delete.
        for maker in Maker::ALL {
            if let Some(writing) = self.making(maker).writing.take()
                && writing.progress.done() > 0.0
            {
                writing.job.wait(Duration::from_secs(5));
            }
        }
        self.reloading.clear();
        self.shown.clear();
        // Nothing of these writes, so there is nothing to wait for.
        self.give_up_vector();
        self.vector_jobs.clear();
        self.vectors.clear();
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.show(ui, Some(frame));
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, settings::KEY, &self.settings());
    }

    fn on_exit(&mut self) {
        self.close();
    }
}

/// The program ends in `run`, with threads that may still read. A test ends in the ordinary way, which crashes now and then while a
/// thread uses GDAL, and leaves the temporary files of edits behind.
#[cfg(test)]
impl Drop for App {
    fn drop(&mut self) {
        self.close();
        jobs::Running::wait_for_all(Duration::from_secs(2));
    }
}

fn style_dialog(frame: Option<&eframe::Frame>) -> rfd::FileDialog {
    let dialog = rfd::FileDialog::new().add_filter("Styles", &["json"]);
    match frame {
        Some(frame) => dialog.set_parent(frame),
        None => dialog,
    }
}
