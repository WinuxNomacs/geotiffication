//! Making a new file from layers: what the panels for that have in common. Both let the user choose the area, the pixels and
//! the storage, say what the file will be like, and write it while the user goes on.

mod form;

use std::path::{Path, PathBuf};

use eframe::egui::{self, Ui};
use geotiffy_core::{
    Area, Contours, ConvertOptions, Crs, Joining, LayerId, Levels, LineFile, Named, Outlook,
    Raster, RasterInfo, Shape, Task, Terrain, compute, convert, join, preview, preview_computed,
    preview_contours, preview_joined, write_contours,
};

use super::files::{InUse, LayerFile};
use super::jobs::{Job, Progress};
use super::layers::{Action, note, warning};
use super::measuring::Measuring;
use super::saving;
use super::sources::Source;
use super::status::number_text;
use form::{Form, Keep};
pub use form::{
    Polygons, USUAL_SMOOTHING, field, numbers_of, radius_of_smoothing, smoothing_of_filled,
};

/// The panel that a new file is described in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Maker {
    Export,
    Analysis,
}

impl Maker {
    pub const ALL: [Maker; 2] = [Maker::Export, Maker::Analysis];
}

/// What becomes of the layers.
#[derive(Debug, Clone, PartialEq)]
pub enum Recipe {
    Convert,
    Join(Joining),
    Compute {
        task: Box<Task>,
        /// What a formula can call the layers, and the place of each among the sources. For those that it does not use, that
        /// of any.
        names: Vec<(String, usize)>,
    },
    /// Lines and not a raster.
    Contours {
        band: usize,
        levels: Levels,
        kind: LineFile,
    },
}

impl Recipe {
    fn preview(&self, sources: &[Raster], options: &ConvertOptions) -> Result<Outlook, String> {
        match self {
            Recipe::Convert => preview(&sources[0], options),
            Recipe::Join(joining) => preview_joined(sources, *joining, options),
            Recipe::Compute { task, names } => {
                preview_computed(task, &named(names, sources), options)
            }
            Recipe::Contours { band, .. } => preview_contours(&sources[0], *band, options),
        }
        .map_err(|error| error.to_string())
    }
}

fn named<'a>(names: &'a [(String, usize)], sources: &'a [Raster]) -> Vec<Named<'a>> {
    let named = names.iter().map(|(name, source)| Named {
        name,
        raster: &sources[*source],
    });
    named.collect()
}

/// Everything that the new file depends on.
#[derive(Clone, PartialEq)]
struct Request {
    recipe: Recipe,
    sources: Vec<Source>,
    form: Form,
    /// What the map shows, or what is drawn on it.
    seen: Option<Shape>,
    /// That of the map, which `seen` has the coordinates of.
    map: Option<Crs>,
}

/// A file being written.
pub struct Writing {
    /// What the user is told that it is.
    doing: String,
    /// Whether it shows what several layers show already.
    pub is_joined: bool,
    pub progress: Progress,
    pub job: Job<Made>,
}

pub enum Made {
    /// No file was chosen, or the user stopped it.
    Nothing,
    Done(PathBuf),
    /// Lines, which become a vector layer.
    Drawn(PathBuf, Contours, Option<Crs>),
    Failed(String),
}

/// What to write, from the moment the user asked for it.
pub struct Order {
    recipe: Recipe,
    sources: Vec<LayerFile>,
    options: ConvertOptions,
    /// The names of the layers, with their files.
    pub layers: Vec<(String, PathBuf)>,
}

impl Order {
    fn is_joined(&self) -> bool {
        matches!(self.recipe, Recipe::Join(_))
    }

    /// What the user is told while it is being written.
    fn doing(&self) -> String {
        let from = match &self.sources[..] {
            [source] => {
                let name = source.path().file_name().unwrap_or_default();
                name.to_string_lossy().into_owned()
            }
            several => format!("{} layers", several.len()),
        };
        match &self.recipe {
            Recipe::Convert | Recipe::Join(_) => format!("Exporting from {from}"),
            Recipe::Compute { task, .. } => match **task {
                Task::Calculate(_) => format!("Calculating from {from}"),
                Task::Reclassify { .. } => format!("Reclassifying {from}"),
                Task::RemovePatches { .. } => format!("Removing small patches from {from}"),
                Task::Terrain { .. } => format!("Working out the terrain of {from}"),
                Task::Colour(_) => format!("Colouring {from}"),
            },
            Recipe::Contours { .. } => format!("Drawing contours of {from}"),
        }
    }

    pub fn suggested_name(&self) -> String {
        let stem = self.sources[0].path().file_stem().unwrap_or_default();
        let after = |ending: &str| format!("{}-{ending}.tif", stem.to_string_lossy());
        match &self.recipe {
            Recipe::Convert => after("export"),
            Recipe::Join(Joining::OnTop) => "merged.tif".into(),
            Recipe::Join(Joining::AsBands) => "stacked.tif".into(),
            Recipe::Compute { task, .. } => match **task {
                Task::Calculate(_) => "calculated.tif".into(),
                Task::Reclassify { .. } => after("classes"),
                Task::RemovePatches { .. } => after("cleaned"),
                Task::Terrain { terrain, .. } => after(match terrain {
                    Terrain::Slope { .. } => "slope",
                    Terrain::Aspect => "aspect",
                    Terrain::Hillshade(_) => "hillshade",
                    Terrain::Ruggedness => "ruggedness",
                    Terrain::Roughness => "roughness",
                    Terrain::Position => "position",
                }),
                Task::Colour(_) => after("colours"),
            },
            Recipe::Contours { kind, .. } => {
                format!("{}-contours.{}", stem.to_string_lossy(), kind.endings()[0])
            }
        }
    }

    /// What kind of file it is, and the endings it can have.
    pub fn kind(&self) -> (&'static str, &'static [&'static str]) {
        match &self.recipe {
            Recipe::Contours { kind, .. } => (lines_text(*kind), kind.endings()),
            _ => ("GeoTIFF", &["tif", "tiff"]),
        }
    }

    /// The name to write to, and whether it may replace a file: the user was asked about the one that was chosen, which can
    /// lack its ending.
    pub fn name(&self, chosen: PathBuf) -> (PathBuf, bool) {
        match &self.recipe {
            Recipe::Contours { kind, .. } => {
                let (file, was_asked) = saving::lines_name(chosen, *kind);
                // A Shapefile is several files, and the user was asked about one of them.
                let is_there = file.exists();
                (file, was_asked && is_there)
            }
            _ => saving::tif_name(chosen),
        }
    }

    pub fn run(mut self, result: &Path, overwrite: bool, progress: &Progress) -> Made {
        if let Some(problem) = is_shown(result, &self.layers) {
            return Made::Failed(problem);
        }
        self.options.overwrite = overwrite;
        let options = &self.options;
        let on_progress = &mut |done| progress.report(done);
        let outcome = open_all(&self.sources);
        let (_in_use, sources) = match outcome {
            Ok(opened) => opened,
            Err(message) => return Made::Failed(message),
        };
        let outcome = (|| {
            match &self.recipe {
                Recipe::Convert => convert(&sources[0], result, options, on_progress),
                Recipe::Join(joining) => join(&sources, *joining, result, options, on_progress),
                Recipe::Compute { task, names } => {
                    let files = named(names, &sources);
                    compute(task, &files, result, options, on_progress)
                }
                Recipe::Contours { band, levels, .. } => {
                    let source = &sources[0];
                    // As the engine draws them: in the system asked for, or else in that of the raster.
                    let crs = (options.crs.clone()).or_else(|| source.info().crs.clone());
                    return write_contours(source, *band, levels, result, options, on_progress)
                        .map(|contours| Made::Drawn(result.to_owned(), contours, crs));
                }
            }
            .map(|()| Made::Done(result.to_owned()))
        })();
        match outcome {
            Ok(made) => made,
            Err(error) if error.is_cancelled() => Made::Nothing,
            Err(error) => Made::Failed(error.to_string()),
        }
    }
}

/// Says why a file cannot be written, when one of these layers shows it. Windows would refuse at the very end, and elsewhere
/// the map would show a mix of both files.
pub fn is_shown(result: &Path, layers: &[(String, PathBuf)]) -> Option<String> {
    let result_file = result.canonicalize().ok()?;
    let same = |file: &Path| file.canonicalize().is_ok_and(|file| file == result_file);
    let (layer, _) = layers.iter().find(|(_, file)| same(file))?;
    Some(format!(
        "{} is shown as the layer {layer}. Choose another name, or remove that layer first.",
        result.display()
    ))
}

/// What says that they are in use comes first, so that it is dropped last.
fn open_all(files: &[LayerFile]) -> Result<(Vec<InUse>, Vec<Raster>), String> {
    files.iter().map(LayerFile::open).collect()
}

type Foretold = Result<Outlook, String>;

/// What a form is about: what is done, and to which layer where there is only one.
pub type Subject = (&'static str, Option<LayerId>);

/// What the panels need to know about the map.
#[derive(Clone, Copy)]
pub struct Around<'a> {
    pub map: Option<&'a Crs>,
    /// The part of the map that is seen.
    pub view: Option<Area>,
}

/// The file that the result is like where nothing else is chosen.
#[derive(Clone, Copy)]
pub struct Model<'a> {
    pub name: &'a str,
    pub info: &'a RasterInfo,
}

/// A new file: what the user has chosen for it, what it will be like, and how far it is written.
pub struct Making {
    maker: Maker,
    subject: Option<Subject>,
    form: Form,
    /// The code of another coordinate system that the user is typing, and why it is of no use.
    code: String,
    code_problem: Option<String>,
    /// What is drawn on the map to be kept.
    pub drawing: Option<Measuring>,
    request: Option<Request>,
    /// What the last request will make.
    foretold: Option<(Request, Foretold)>,
    foretelling: Option<(Request, Job<Foretold>)>,
    pub writing: Option<Writing>,
}

impl Making {
    pub fn new(maker: Maker) -> Self {
        Making {
            maker,
            subject: None,
            form: Form::new(),
            code: String::new(),
            code_problem: None,
            drawing: None,
            request: None,
            foretold: None,
            foretelling: None,
            writing: None,
        }
    }

    /// Begins with a new form when it is about something else than the last one. `bands` is how many there are to choose from.
    pub fn begin(&mut self, subject: Subject, bands: usize) {
        if self.subject != Some(subject) {
            self.subject = Some(subject);
            self.form = Form::new();
            self.drawing = None;
        }
        // A file that was replaced can have other bands.
        if self.form.bands.len() != bands {
            self.form.bands = (1..=bands).map(|band| (band, true)).collect();
        }
    }

    pub fn start_over(&mut self) {
        self.subject = None;
    }

    /// The bands in their new order, and whether they are kept.
    pub fn bands(&mut self) -> &mut [(usize, bool)] {
        &mut self.form.bands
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
        self.form.polygons = Some(polygons);
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.foretelling.is_none() && self.writing.is_none() && self.is_foretold()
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
            let files: Vec<LayerFile> = asked.sources.into_iter().map(|it| it.file).collect();
            let (_in_use, sources) = open_all(&files)?;
            asked.recipe.preview(&sources, &options)
        });
        self.foretelling = Some((request, job));
    }

    /// What to write now. `None` while something does not fit together.
    pub fn order(&self) -> Option<Order> {
        let request = self.request.as_ref()?;
        Some(Order {
            recipe: request.recipe.clone(),
            sources: request.sources.iter().map(|it| it.file.clone()).collect(),
            options: request.options().ok()?,
            layers: Vec::new(),
        })
    }

    /// `work` writes the file, in a thread of its own.
    pub fn write(
        &mut self,
        order: Order,
        context: &egui::Context,
        work: impl FnOnce(Order, &Progress) -> Made + Send + 'static,
    ) {
        let (doing, is_joined) = (order.doing(), order.is_joined());
        let progress = Progress::default();
        let reported = progress.clone();
        let job = Job::start(context, move || work(order, &reported));
        self.writing = Some(Writing {
            doing,
            is_joined,
            progress,
            job,
        });
    }

    pub fn stop(&self) {
        if let Some(writing) = &self.writing {
            writing.progress.stop();
        }
    }

    /// The panel is closed, or describes nothing, so nothing has to be known any more.
    pub fn rest(&mut self) {
        self.request = None;
        self.stop_drawing();
    }

    /// What the form describes now is to be foretold, and written when the user says so.
    pub fn ask(&mut self, recipe: Recipe, sources: Vec<Source>, around: Around) {
        let seen = match self.form.keep {
            Keep::View => around.view.map(Shape::Area),
            Keep::Rectangle | Keep::Outline => self.drawing.as_ref().and_then(Measuring::shape),
            _ => None,
        };
        self.request = Some(Request {
            recipe,
            sources,
            form: self.form.clone(),
            seen,
            map: around.map.cloned(),
        });
    }

    /// What the file will be like, and the button that writes it.
    pub fn show_end(&mut self, ui: &mut Ui, button: &str, hint: &str, actions: &mut Vec<Action>) {
        self.show_outlook(ui);
        ui.horizontal(|ui| {
            let is_possible = self.is_foretold()
                && matches!(&self.foretold, Some((_, Ok(_))))
                && self.writing.is_none();
            let button = ui.add_enabled(is_possible, egui::Button::new(button));
            if button.on_hover_text(hint).clicked() {
                actions.push(Action::Write(self.maker));
            }
            if self.maker == Maker::Export && ui.button("Start over").clicked() {
                self.start_over();
            }
        });
        self.show_progress(ui);
    }

    fn show_outlook(&self, ui: &mut Ui) {
        match &self.foretold {
            Some((request, Ok(outlook))) => {
                note(ui, &outlook_text(outlook, &request.recipe));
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

    pub fn show_progress(&self, ui: &mut Ui) {
        let Some(writing) = &self.writing else {
            return;
        };
        note(ui, &writing.doing);
        ui.horizontal(|ui| {
            let stop = match self.maker {
                Maker::Export => "Stop the export",
                Maker::Analysis => "Stop writing",
            };
            let stop = egui::Button::new(stop).small();
            let is_running = !writing.progress.is_stopping();
            if ui.add_enabled(is_running, stop).clicked() {
                writing.progress.stop();
            }
            ui.add(egui::ProgressBar::new(writing.progress.done()).show_percentage());
        });
    }
}

pub fn lines_text(kind: LineFile) -> &'static str {
    match kind {
        LineFile::GeoJson => "GeoJSON",
        LineFile::Shapefile => "Shapefile",
        LineFile::Dxf => "DXF, for CAD",
    }
}

/// What the user is told about lines that have been written.
pub fn drawn_text(file: &Path, contours: &Contours) -> String {
    let lines = match contours.lines {
        1 => "1 line".into(),
        count => format!("{count} lines"),
    };
    let heights = match contours.lowest == contours.highest {
        true => format!("at {}", number_text(contours.lowest)),
        false => format!(
            "from {} to {}",
            number_text(contours.lowest),
            number_text(contours.highest)
        ),
    };
    let lost = match contours.has_lost_degrees {
        true => " The drawing is in degrees, which nothing in a DXF file says.",
        false => "",
    };
    format!("Wrote {lines} {heights} to {}.{lost}", file.display())
}

fn outlook_text(outlook: &Outlook, recipe: &Recipe) -> String {
    let digits = |size: f64| {
        let text = format!("{size:.6}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    let (across, down) = (digits(outlook.pixel_width), digits(outlook.pixel_height));
    let size = match across == down {
        true => across,
        false => format!("{across} x {down}"),
    };
    let (width, height) = (outlook.width, outlook.height);
    if matches!(recipe, Recipe::Contours { .. }) {
        return format!("Lines over {width} x {height} pixels of {size}.");
    }
    let bands = match outlook.bands {
        1 => "1 band".into(),
        count => format!("{count} bands"),
    };
    format!(
        "{width} x {height} pixels of {size}, {bands}. {} before compression.",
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
            outlook_text(&outlook, &Recipe::Convert),
            "1200 x 800 pixels of 0.05, 3 bands. 2.9 MB before compression."
        );
        (outlook.pixel_height, outlook.bands) = (10.0, 1);
        outlook.bytes = 7_400_000_000_000_000;
        assert_eq!(
            outlook_text(&outlook, &Recipe::Convert),
            "1200 x 800 pixels of 0.05 x 10, 1 band. 7400.0 TB before compression."
        );
    }
}
