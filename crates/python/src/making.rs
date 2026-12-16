//! The tools that make a new file. Each returns a sentence when places in the result can be off, after a change of coordinate
//! system that is not exact.

use std::path::{Path, PathBuf};

use geotiffy_core::{
    ConvertOptions, FillGaps, Formula, Joining, Levels, Light, Named, Outlook, Patches,
    Reclassification, Row, Task, Terrain,
};
use pyo3::prelude::*;

use crate::options::{Options, unknown};
use crate::raster::{self, Opened, Raster, Source};
use crate::{failed, job};

type Progress = Option<Py<PyAny>>;

fn note(outlook: geotiffy_core::Result<Outlook>) -> Option<String> {
    let accuracy = outlook.ok()?.accuracy?;
    (!accuracy.is_exact()).then(|| accuracy.to_string())
}

/// `fill` is how far data may lie from the gaps to fill, and the radius within which those are smoothed.
#[pyfunction]
pub fn convert(
    py: Python,
    raster: &Raster,
    result: PathBuf,
    options: Options,
    fill: Option<(usize, Option<usize>)>,
    progress: Progress,
) -> PyResult<Option<String>> {
    raster.open.with(py, |open| {
        let options = ConvertOptions {
            fill_gaps: fill.map(|(distance, smoothing)| FillGaps {
                distance,
                smoothing,
            }),
            ..options.read()?
        };
        job::run(progress, |on_progress| {
            geotiffy_core::convert(&open.raster, &result, &options, on_progress)
        })?;
        Ok((options.crs.as_ref())
            .and_then(|_| note(geotiffy_core::preview(&open.raster, &options))))
    })?
}

#[pyfunction]
pub fn join(
    py: Python,
    sources: Vec<raster::Named>,
    as_bands: bool,
    result: PathBuf,
    options: Options,
    progress: Progress,
) -> PyResult<Option<String>> {
    let joining = match as_bands {
        true => Joining::AsBands,
        false => Joining::OnTop,
    };
    let sources = found(py, &sources)?;
    py.detach(|| {
        let options = options.read()?;
        let sources = opened(&sources)?;
        job::run(progress, |on_progress| {
            geotiffy_core::join(&sources, joining, &result, &options, on_progress)
        })?;
        let outlook = geotiffy_core::preview_joined(&sources, joining, &options);
        Ok(note(outlook))
    })
}

fn found(py: Python, sources: &[raster::Named]) -> PyResult<Vec<Source>> {
    (sources.iter()).map(|source| source.source(py)).collect()
}

fn opened(sources: &[Source]) -> PyResult<Vec<geotiffy_core::Raster>> {
    (sources.iter())
        .map(|source| source.open().map_err(failed))
        .collect()
}

/// `files` are the names that the formula knows them by, and where they are.
#[pyfunction]
pub fn calculate(
    py: Python,
    formula: &str,
    files: Vec<(String, raster::Named)>,
    result: PathBuf,
    options: Options,
    progress: Progress,
) -> PyResult<Option<String>> {
    let (names, files): (Vec<_>, Vec<_>) = files.into_iter().unzip();
    let files = found(py, &files)?;
    py.detach(|| {
        let formula = Formula::parse(formula).map_err(|mistake| failed(mistake.into()))?;
        let rasters = opened(&files)?;
        let named: Vec<Named> = (names.iter().zip(&rasters))
            .map(|(name, raster)| Named { name, raster })
            .collect();
        compute(
            &Task::Calculate(formula),
            &named,
            &result,
            options,
            progress,
        )
    })
}

fn compute(
    task: &Task,
    files: &[Named],
    result: &Path,
    options: Options,
    progress: Progress,
) -> PyResult<Option<String>> {
    let options = options.read()?;
    job::run(progress, |on_progress| {
        geotiffy_core::compute(task, files, result, &options, on_progress)
    })?;
    Ok(note(geotiffy_core::preview_computed(task, files, &options)))
}

/// Computes something from one file. `task` can look at it first.
fn compute_one(
    py: Python,
    raster: &Raster,
    task: impl FnOnce(&Opened) -> PyResult<Task> + Send,
    result: &Path,
    options: Options,
    progress: Progress,
) -> PyResult<Option<String>> {
    raster.open.with(py, |open| {
        let files = [Named {
            name: "",
            raster: &open.raster,
        }];
        compute(&task(open)?, &files, result, options, progress)
    })?
}

/// The old values, each a range or one value, and the new one; or the file that holds them.
#[derive(FromPyObject)]
pub enum Rows {
    File(PathBuf),
    Listed(Vec<(Option<f64>, Option<f64>, Option<f64>)>),
}

#[pyfunction]
#[allow(clippy::too_many_arguments)]
pub fn reclassify(
    py: Python,
    raster: &Raster,
    result: PathBuf,
    rows: Rows,
    keeps_others: bool,
    band: usize,
    options: Options,
    progress: Progress,
) -> PyResult<Option<String>> {
    let task = |_: &Opened| {
        let rows = match rows {
            Rows::File(file) => Reclassification::load(&file).map_err(failed)?,
            Rows::Listed(rows) => (rows.into_iter())
                .map(|(from, to, new)| Row { from, to, new })
                .collect(),
        };
        let table = Reclassification::new(rows, keeps_others).map_err(failed)?;
        Ok(Task::Reclassify { band, table })
    };
    compute_one(py, raster, task, &result, options, progress)
}

#[pyfunction]
#[allow(clippy::too_many_arguments)]
pub fn sieve(
    py: Python,
    raster: &Raster,
    result: PathBuf,
    smallest: usize,
    with_corners: bool,
    band: usize,
    options: Options,
    progress: Progress,
) -> PyResult<Option<String>> {
    let patches = Patches {
        smallest,
        with_corners,
    };
    let task = |_: &Opened| Ok(Task::RemovePatches { band, patches });
    compute_one(py, raster, task, &result, options, progress)
}

/// `light` is its direction, its height and the exaggeration of the ground.
#[pyfunction]
#[allow(clippy::too_many_arguments)]
pub fn terrain(
    py: Python,
    raster: &Raster,
    what: &str,
    result: PathBuf,
    in_percent: bool,
    light: (f64, f64, f64),
    band: usize,
    options: Options,
    progress: Progress,
) -> PyResult<Option<String>> {
    let terrain = match what {
        "slope" => Terrain::Slope { in_percent },
        "aspect" => Terrain::Aspect,
        "hillshade" => Terrain::Hillshade(Light {
            direction: light.0,
            height: light.1,
            exaggeration: light.2,
        }),
        "ruggedness" => Terrain::Ruggedness,
        "roughness" => Terrain::Roughness,
        "position" => Terrain::Position,
        _ => {
            let choices = "slope, aspect, hillshade, ruggedness, roughness or position";
            return Err(unknown("terrain", what, choices));
        }
    };
    let task = |_: &Opened| Ok(Task::Terrain { band, terrain });
    compute_one(py, raster, task, &result, options, progress)
}

#[pyfunction]
pub fn colours(
    py: Python,
    raster: &Raster,
    result: PathBuf,
    style: Option<PathBuf>,
    options: Options,
    progress: Progress,
) -> PyResult<Option<String>> {
    let task = |open: &Opened| {
        let style = open.raster.style(style.as_deref()).map_err(failed)?;
        Ok(Task::Colour(style))
    };
    compute_one(py, raster, task, &result, options, progress)
}

/// What [`contours`] has written.
#[derive(IntoPyObject)]
pub struct Drawn {
    lines: usize,
    lowest: f64,
    highest: f64,
    /// The drawing is in degrees, and nothing in it says so.
    has_lost_degrees: bool,
    note: Option<String>,
}

/// With an `interval`, lines are counted from `base`. Otherwise they are `at` some heights.
#[pyfunction]
#[allow(clippy::too_many_arguments)]
pub fn contours(
    py: Python,
    raster: &Raster,
    result: PathBuf,
    band: usize,
    interval: Option<f64>,
    base: f64,
    at: Vec<f64>,
    options: Options,
    progress: Progress,
) -> PyResult<Drawn> {
    let levels = match interval {
        Some(interval) => Levels::Every { interval, base },
        None => Levels::At(at),
    };
    raster.open.with(py, |open| {
        let options = options.read()?;
        let drawn = job::run(progress, |on_progress| {
            let source = &open.raster;
            geotiffy_core::write_contours(source, band, &levels, &result, &options, on_progress)
        })?;
        let outlook = (options.crs.as_ref())
            .map(|_| geotiffy_core::preview_contours(&open.raster, band, &options));
        Ok(Drawn {
            lines: drawn.lines,
            lowest: drawn.lowest,
            highest: drawn.highest,
            has_lost_degrees: drawn.has_lost_degrees,
            note: outlook.and_then(note),
        })
    })?
}

/// The raster then uses its new overviews.
#[pyfunction]
pub fn build_overviews(
    py: Python,
    raster: &Raster,
    overwrite: bool,
    progress: Progress,
) -> PyResult<()> {
    raster.open.reach(py, |slot| {
        let open = slot.as_ref()?;
        let path = open.raster.info().path.clone();
        let built = job::run(progress, |on_progress| {
            open.raster.build_overviews(overwrite, on_progress)
        });
        Some(built.and_then(|overviews| {
            // Those that are there can only be replaced once nothing reads them.
            *slot = None;
            let installed = overviews.install();
            *slot = Some(Opened::open(Source::File(path.clone())).map_err(failed)?);
            match installed.map_err(failed)? {
                None => Ok(()),
                // They would be gone with this script.
                Some(temporary) => Err(crate::Error::new_err(format!(
                    "cannot keep the overviews of {}: {}",
                    path.display(),
                    temporary.reason
                ))),
            }
        }))
    })?
}
