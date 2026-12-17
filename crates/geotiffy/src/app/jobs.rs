//! Work that takes longer than a frame: opening files, placing layers on a map, and building overviews. Each piece runs
//! on its own thread and hands its result over once.

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eframe::egui;
use geotiffy_core::{
    Area, Crs, LayerId, OnProgress, PlacedRaster, Raster, RasterInfo, Style, TemporaryOverviews,
};

use super::files::LayerFile;
use super::reader::Closer;

pub struct Job<T> {
    result: Receiver<T>,
    thread: JoinHandle<()>,
}

impl<T: Send + 'static> Job<T> {
    pub fn start(context: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Self {
        let (sender, result) = channel();
        let context = context.clone();
        #[cfg(test)]
        let running = Running::new();
        let thread = thread::spawn(move || {
            #[cfg(test)]
            let _running = running;
            // Also when the work panics, so that the window notices.
            let _repaint = Repaint(context);
            // Fails only when nobody waits for it any more.
            let _ = sender.send(work());
        });
        Job { result, thread }
    }

    /// `None` while it is running. `Some(None)` when it ended without a result, which only a panic does.
    pub fn result(&self) -> Option<Option<T>> {
        match self.result.try_recv() {
            Ok(result) => Some(Some(result)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(None),
        }
    }

    /// Waits until the thread has ended, but not forever.
    pub fn wait(&self, within: Duration) {
        let deadline = Instant::now() + within;
        while !self.thread.is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Counts the jobs, with those whose result nobody wants any more.
#[cfg(test)]
pub struct Running;

#[cfg(test)]
static RUNNING: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
impl Running {
    fn new() -> Self {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        Running
    }

    /// Waits until none is left, but not forever: a dialog that nobody answers stays.
    pub fn wait_for_all(within: Duration) {
        let deadline = Instant::now() + within;
        while RUNNING.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Repaint(egui::Context);

impl Drop for Repaint {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

/// Where a layer lies on the map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    pub extent: Area,
    pub pixel_size: f64,
}

impl Position {
    fn of(raster: &PlacedRaster) -> Self {
        Position {
            extent: raster.extent(),
            pixel_size: raster.pixel_size(),
        }
    }
}

pub struct Opened {
    pub file: LayerFile,
    pub info: RasterInfo,
    /// The one that was given, with its ranges found again, if it suits the file. Otherwise the one kept beside the file, or
    /// else its first one.
    pub style: Style,
    /// Why the style kept beside the file is not used.
    pub style_problem: Option<String>,
    /// On the map, or the reason why it has none there.
    pub position: Result<Position, String>,
    /// The coordinate system of that map.
    pub map: Option<Crs>,
    pub has_position: bool,
    pub needs_overviews: bool,
    pub has_old_overviews: bool,
}

/// Reads what the window needs to know about a file. `map` is the coordinate system of the map. If it has none, the file
/// sets it. `style` is that of its layer, if there is one already.
pub fn open(file: &LayerFile, map: Option<&Crs>, style: Option<&Style>) -> Result<Opened, String> {
    let (_in_use, raster) = file.open()?;
    let info = raster.info().clone();
    let mut style_problem = None;
    let style = match style.map(|style| (style, style.check(&info))) {
        Some((style, Ok(()))) => raster.find_ranges(style),
        // That of a project, or of a layer whose file has changed.
        Some((_, Err(error))) => {
            style_problem = Some(format!("its style does not suit the file: {error}"));
            raster.first_style()
        }
        None => match raster.saved_style() {
            Some(Ok(style)) => Ok(style),
            Some(Err(error)) => {
                style_problem = Some(error.to_string());
                raster.first_style()
            }
            None => raster.first_style(),
        },
    }
    .map_err(|error| format!("cannot read {}: {error}", file.path().display()))?;
    let needs_overviews = raster.needs_overviews();
    let has_old_overviews = file.overviews().is_none() && raster.has_old_overviews();
    let map = map.or(info.crs.as_ref()).cloned();
    let (position, has_position) = match PlacedRaster::new(raster, map.as_ref()) {
        Ok(raster) => (Ok(Position::of(&raster)), raster.has_position()),
        Err(error) => (Err(error.to_string()), true),
    };
    Ok(Opened {
        file: file.clone(),
        info,
        style,
        style_problem,
        position,
        map,
        has_position,
        needs_overviews,
        has_old_overviews,
    })
}

/// Finds the ranges of a style again. `view` is the part of the map that is seen, for those that follow from it.
pub fn find_ranges(
    file: &LayerFile,
    map: Option<&Crs>,
    style: &Style,
    view: Option<Area>,
) -> Result<Style, String> {
    let (_in_use, raster) = file.open()?;
    match view {
        None => raster.find_ranges(style),
        Some(view) => {
            PlacedRaster::new(raster, map).and_then(|raster| raster.find_ranges(style, view))
        }
    }
    .map_err(|error| format!("cannot read {}: {error}", file.path().display()))
}

/// The style that a file has when nothing has been chosen for it.
pub fn first_style(file: &LayerFile) -> Result<Style, String> {
    let (_in_use, raster) = file.open()?;
    (raster.first_style())
        .map_err(|error| format!("cannot read {}: {error}", file.path().display()))
}

/// Finds out where a layer lies on a map with another coordinate system.
pub fn place(file: &LayerFile, map: Option<&Crs>) -> Result<Position, String> {
    let (_in_use, raster) = file.open()?;
    PlacedRaster::new(raster, map)
        .map(|raster| Position::of(&raster))
        .map_err(|error| error.to_string())
}

/// How far a job is. Shared by the thread that does it and the window, which can stop it.
#[derive(Clone, Default)]
pub struct Progress {
    /// The bits of a number from 0 to 1.
    done: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl Progress {
    pub fn report(&self, done: f64) -> ControlFlow<()> {
        self.done.store(done.to_bits(), Ordering::Relaxed);
        match self.is_stopping() {
            true => ControlFlow::Break(()),
            false => ControlFlow::Continue(()),
        }
    }

    pub fn done(&self) -> f32 {
        f64::from_bits(self.done.load(Ordering::Relaxed)) as f32
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// Overviews being built for a layer.
pub struct Build {
    pub layer: LayerId,
    pub progress: Progress,
    pub job: Job<Built>,
}

pub enum Built {
    Done(Box<Opened>),
    Stopped,
    Failed(String),
}

impl Build {
    pub fn start(
        context: &egui::Context,
        layer: LayerId,
        file: LayerFile,
        replace: bool,
        map: Option<Crs>,
        style: Option<Style>,
        closer: Closer,
    ) -> Self {
        let progress = Progress::default();
        let shown = progress.clone();
        let job = Job::start(context, move || {
            let outcome = build(file.path(), replace, layer, &closer, &mut |done| {
                shown.report(done)
            });
            let overviews = match outcome {
                Ok(overviews) => overviews.map(Arc::new),
                Err(error) if error.is_cancelled() => return Built::Stopped,
                Err(error) => {
                    // Another window may have been quicker.
                    let has_some =
                        Raster::open(file.path()).is_ok_and(|raster| !raster.needs_overviews());
                    if replace || !has_some {
                        return Built::Failed(error.to_string());
                    }
                    None
                }
            };
            let file = file.with_overviews(overviews);
            match open(&file, map.as_ref(), style.as_ref()) {
                Ok(opened) => Built::Done(Box::new(opened)),
                Err(message) => Built::Failed(message),
            }
        });
        Build {
            layer,
            progress,
            job,
        }
    }
}

fn build(
    file: &Path,
    replace: bool,
    layer: LayerId,
    closer: &Closer,
    on_progress: OnProgress,
) -> geotiffy_core::Result<Option<TemporaryOverviews>> {
    let raster = Raster::open(file)?;
    let new = raster.build_overviews(replace, on_progress)?;
    drop(raster);
    if replace {
        // Windows does not replace a file that is open. If one still is, that shows when the file is replaced.
        closer.close(layer, Duration::from_secs(10));
    }
    new.install()
}
