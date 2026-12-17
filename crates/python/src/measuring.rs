//! The tools that find numbers. Values are what those in the file stand for, unless raw ones are asked for.

use std::path::PathBuf;

use geotiffy_core::{Base, Outlines, Profile, Range, Rim, Ruler, Values, ZoneName, Zones};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::crs::read;
use crate::options::{range_of, unknown};
use crate::raster::{Named, Opened, Raster};
use crate::{Error, failed, job};

type Progress = Option<Py<PyAny>>;

#[derive(IntoPyObject)]
pub struct Statistics {
    pixels: u64,
    pixels_with_data: u64,
    lowest: Option<f64>,
    highest: Option<f64>,
    mean: Option<f64>,
    standard_deviation: Option<f64>,
}

/// What a stored value of a band, counted from 1, stands for: itself times the first number plus the second.
fn conversion(open: &Opened, band: usize, raw: bool) -> PyResult<(f64, f64)> {
    let about = band
        .checked_sub(1)
        .and_then(|it| open.raster.info().bands.get(it));
    let about = about.ok_or_else(|| Error::new_err(format!("there is no band {band}")))?;
    let (scale, offset) = about.conversion;
    // One that makes no sense would make all values the same.
    let is_possible = scale.is_finite() && offset.is_finite() && scale != 0.0;
    Ok(match is_possible && !raw {
        true => (scale, offset),
        false => (1.0, 0.0),
    })
}

#[pyfunction]
pub fn stats(
    py: Python,
    raster: &Raster,
    band: usize,
    raw: bool,
    progress: Progress,
) -> PyResult<Statistics> {
    raster.open.with(py, |open| {
        let conversion = conversion(open, band, raw)?;
        let found = job::run(progress, |on_progress| {
            open.raster.statistics(band, on_progress)
        })?;
        let found = found.converted(conversion);
        let value = |pick: fn(&Values) -> f64| found.values.as_ref().map(pick);
        Ok(Statistics {
            pixels: found.pixels,
            pixels_with_data: found.pixels_with_data,
            lowest: value(|it| it.lowest),
            highest: value(|it| it.highest),
            mean: value(|it| it.mean),
            standard_deviation: value(|it| it.standard_deviation),
        })
    })?
}

/// The edges of the steps and the number of pixels in each. Without a range, from the lowest value to the highest. `None` when
/// there is no data to find them from.
#[pyfunction]
pub fn histogram(
    py: Python,
    raster: &Raster,
    band: usize,
    steps: usize,
    range: Option<(f64, f64)>,
    raw: bool,
    progress: Progress,
) -> PyResult<Option<(Vec<f64>, Vec<u64>)>> {
    let range = range.map(range_of).transpose()?;
    raster.open.with(py, |open| {
        let (scale, offset) = conversion(open, band, raw)?;
        let found = job::run(progress, |on_progress| {
            let stored = match range {
                // The engine counts what the file holds.
                Some(range) => {
                    let ends = [range.low(), range.high()].map(|end| (end - offset) / scale);
                    Range::new(ends[0].min(ends[1]), ends[0].max(ends[1]))
                }
                None => {
                    let found = open
                        .raster
                        .statistics(band, &mut |done| on_progress(done / 2.0))?;
                    (found.values).and_then(|it| Range::new(it.lowest, it.highest))
                }
            };
            let first = if range.is_some() { 0.0 } else { 0.5 };
            let mut rest = |done: f64| on_progress(first + done * (1.0 - first));
            (stored.map(|range| open.raster.histogram(band, range, steps, &mut rest))).transpose()
        })?;
        Ok(found.map(|histogram| {
            let histogram = histogram.converted((scale, offset));
            let edges = (0..=histogram.counts.len()).map(|step| histogram.edge(step));
            (edges.collect(), histogram.counts)
        }))
    })?
}

/// Each value that occurs, with its number of pixels and the ground they cover.
#[derive(IntoPyObject)]
pub struct Counted {
    values: Vec<f64>,
    pixels: Vec<u64>,
    areas: Vec<f64>,
    in_metres: bool,
}

#[pyfunction]
pub fn count_values(
    py: Python,
    raster: &Raster,
    band: usize,
    raw: bool,
    progress: Progress,
) -> PyResult<Counted> {
    raster.open.with(py, |open| {
        let conversion = conversion(open, band, raw)?;
        let counted = job::run(progress, |on_progress| {
            open.raster.count_values(band, on_progress)
        })?
        .converted(conversion);
        Ok(Counted {
            values: counted.values.iter().map(|it| it.value).collect(),
            pixels: counted.values.iter().map(|it| it.pixels).collect(),
            areas: counted.values.iter().map(|it| it.area).collect(),
            in_metres: counted.in_metres,
        })
    })?
}

/// Places along a line, and the value at each.
#[derive(IntoPyObject)]
pub struct Along {
    distances: Vec<f64>,
    xs: Vec<f64>,
    ys: Vec<f64>,
    /// Not a number where there is no data.
    values: Vec<f64>,
    unit: Option<String>,
    in_metres: bool,
}

#[pyfunction]
pub fn profile(
    py: Python,
    raster: &Raster,
    line: Corners,
    crs: Option<String>,
    band: usize,
) -> PyResult<Along> {
    let crs = read(crs)?;
    (raster.open.with(py, |open| {
        let own = open.raster.info().crs.clone();
        let ruler = Ruler::new(crs.as_ref().or(own.as_ref()))?;
        let placed = open.on_map(crs)?;
        let profile = Profile::along(&line, &ruler, placed.shorter_side())?;
        let found = placed.values_along(&profile, band)?;
        Ok(Along {
            distances: profile.points.iter().map(|it| it.distance).collect(),
            xs: profile.points.iter().map(|it| it.place.0).collect(),
            ys: profile.points.iter().map(|it| it.place.1).collect(),
            values: (found.values.into_iter())
                .map(|value| value.unwrap_or(f64::NAN))
                .collect(),
            unit: found.unit,
            in_metres: profile.in_metres,
        })
    })?)
    .map_err(failed)
}

#[derive(IntoPyObject)]
pub enum Name {
    Text(String),
    Value(f64),
}

#[derive(IntoPyObject)]
pub struct Zone {
    name: Name,
    pixels: u64,
    area: f64,
    area_without_data: f64,
    sum: f64,
    mean: Option<f64>,
    lowest: Option<f64>,
    highest: Option<f64>,
    standard_deviation: Option<f64>,
    most_common: Option<f64>,
    in_metres: bool,
}

/// Zones are the polygons of a file, named by one of its columns, or the equal values in a band of another raster.
#[pyfunction]
#[allow(clippy::too_many_arguments)]
pub fn zones(
    py: Python,
    raster: &Raster,
    band: usize,
    polygons: Option<PathBuf>,
    column: Option<String>,
    values: Option<Named>,
    values_band: usize,
    progress: Progress,
) -> PyResult<Vec<Zone>> {
    let values = values
        .as_ref()
        .map(|values| values.source(py))
        .transpose()?;
    raster.open.with(py, |open| {
        let outlines = (polygons.map(|file| Outlines::load(&file, column.as_deref())))
            .transpose()
            .map_err(failed)?;
        let other = (values.as_ref().map(|values| values.open()))
            .transpose()
            .map_err(failed)?;
        let zones = match (&outlines, &other) {
            (Some(outlines), None) => Zones::Outlines(outlines),
            (None, Some(raster)) => Zones::Values {
                raster,
                band: values_band,
            },
            _ => {
                return Err(PyValueError::new_err(
                    "zones are the polygons of a file or the values of another raster",
                ));
            }
        };
        let zoned = job::run(progress, |on_progress| {
            open.raster.zones(band, &zones, on_progress)
        })?;
        let in_metres = zoned.in_metres;
        let found = zoned.zones.into_iter().map(|zone| {
            let value = |pick: fn(&Values) -> f64| zone.values.as_ref().map(pick);
            Zone {
                pixels: zone.pixels,
                area: zone.area,
                area_without_data: zone.area_without_data,
                sum: zone.sum,
                mean: value(|it| it.mean),
                lowest: value(|it| it.lowest),
                highest: value(|it| it.highest),
                standard_deviation: value(|it| it.standard_deviation),
                most_common: zone.most_common,
                in_metres,
                name: match zone.name {
                    ZoneName::Text(name) => Name::Text(name),
                    ZoneName::Value(value) => Name::Value(value),
                },
            }
        });
        Ok(found.collect())
    })?
}

/// What to compare a surface with.
#[derive(FromPyObject)]
pub enum Against {
    Level(f64),
    /// Follows from the heights along each outline.
    Rim(String),
    /// Another file and its band.
    Raster(Named, usize),
}

#[derive(IntoPyObject)]
pub struct Volume {
    name: Option<String>,
    above: f64,
    below: f64,
    net: f64,
    area: f64,
    area_without_data: f64,
    base: Option<(f64, f64)>,
    outline_with_data: Option<f64>,
    in_metres: bool,
}

/// Each with its x and y.
type Corners = Vec<(f64, f64)>;

/// Measures inside each of the `polygons` of a file, named by a column, or inside an `outline` with its coordinate system, or
/// everywhere.
#[pyfunction]
pub fn volumes(
    py: Python,
    raster: &Raster,
    band: usize,
    against: Against,
    polygons: Option<(PathBuf, Option<String>)>,
    outline: Option<(Corners, Option<String>)>,
    progress: Progress,
) -> PyResult<Vec<Volume>> {
    let (other, rim) = match &against {
        Against::Raster(other, band) => (Some((other.source(py)?, *band)), None),
        Against::Rim(name) => (None, Some(rim(name)?)),
        Against::Level(_) => (None, None),
    };
    raster.open.with(py, |open| {
        let outlines = match (polygons, outline) {
            (Some((file, column)), _) => {
                Some(Outlines::load(&file, column.as_deref()).map_err(failed)?)
            }
            (None, Some((corners, crs))) => Some(Outlines::one(vec![corners], read(crs)?)),
            (None, None) => None,
        };
        let other = (other.as_ref())
            .map(|(source, band)| source.open().map(|raster| (raster, *band)))
            .transpose()
            .map_err(failed)?;
        let base = match (&other, rim, against) {
            (Some((raster, band)), ..) => Base::Raster {
                raster,
                band: *band,
            },
            (None, Some(rim), _) => Base::Rim(rim),
            (None, None, Against::Level(level)) => Base::Level(level),
            _ => unreachable!("the others have been looked at above"),
        };
        let found = job::run(progress, |on_progress| {
            (open.raster).volumes(band, outlines.as_ref(), &base, on_progress)
        })?;
        let in_metres = found.in_metres;
        let volumes = found.volumes.into_iter().map(|volume| Volume {
            net: volume.net(),
            name: volume.name,
            above: volume.above,
            below: volume.below,
            area: volume.area,
            area_without_data: volume.area_without_data,
            base: volume.base,
            outline_with_data: volume.rim_with_data,
            in_metres,
        });
        Ok(volumes.collect())
    })?
}

fn rim(name: &str) -> PyResult<Rim> {
    Ok(match name {
        "plane" => Rim::Plane,
        "lowest" => Rim::Lowest,
        "mean" => Rim::Mean,
        _ => return Err(unknown("base", name, "plane, lowest or mean")),
    })
}

#[derive(IntoPyObject)]
pub struct Difference {
    difference: f64,
    column: usize,
    row: usize,
    x: Option<f64>,
    y: Option<f64>,
}

#[derive(IntoPyObject)]
pub struct ComparedBand {
    same: bool,
    pixels: u64,
    different: u64,
    only_first: u64,
    only_second: u64,
    mean: Option<f64>,
    root_mean_square: Option<f64>,
    largest: Option<Difference>,
}

#[derive(IntoPyObject)]
pub struct Comparison {
    same: bool,
    same_size: bool,
    same_place: bool,
    same_crs: bool,
    same_number_of_bands: bool,
    obstacle: Option<String>,
    resampled: bool,
    bands: Vec<ComparedBand>,
}

#[pyfunction]
pub fn compare(
    py: Python,
    raster: &Raster,
    other: Named,
    tolerance: f64,
    progress: Progress,
) -> PyResult<Comparison> {
    let other = other.source(py)?;
    raster.open.with(py, |open| {
        let other = other.open().map_err(failed)?;
        let found = job::run(progress, |on_progress| {
            open.raster.compare(&other, tolerance, on_progress)
        })?;
        let same = found.is_same();
        let bands = found.bands.into_iter().map(|band| ComparedBand {
            same: band.is_same(),
            pixels: band.pixels,
            different: band.different,
            only_first: band.only_first,
            only_second: band.only_second,
            mean: band.differences.as_ref().map(|it| it.mean),
            root_mean_square: band.differences.as_ref().map(|it| it.root_mean_square),
            largest: (band.differences.and_then(|it| it.largest)).map(|it| Difference {
                difference: it.difference,
                column: it.column,
                row: it.row,
                x: it.place.map(|place| place.0),
                y: it.place.map(|place| place.1),
            }),
        });
        Ok(Comparison {
            same,
            same_size: found.same_size,
            same_place: found.same_place,
            same_crs: found.same_crs,
            same_number_of_bands: found.same_number_of_bands,
            obstacle: found.obstacle,
            resampled: found.is_resampled,
            bands: bands.collect(),
        })
    })?
}

#[derive(IntoPyObject)]
pub struct Damage {
    band: Option<usize>,
    overview: usize,
    in_mask: bool,
    window: (usize, usize, usize, usize),
    message: String,
}

/// The number of blocks, how many of them are damaged, and what the first of those are.
#[pyfunction]
pub fn validate(
    py: Python,
    raster: &Raster,
    progress: Progress,
) -> PyResult<(usize, usize, Vec<Damage>)> {
    raster.open.with(py, |open| {
        let check = job::run(progress, |on_progress| open.raster.check(on_progress))?;
        let damage = check.damage.into_iter().map(|it| Damage {
            band: it.band,
            overview: it.overview,
            in_mask: it.mask,
            window: (it.window.x, it.window.y, it.window.width, it.window.height),
            message: it.message,
        });
        Ok((check.blocks, check.damaged, damage.collect()))
    })?
}
