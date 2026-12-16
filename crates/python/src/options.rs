use std::path::PathBuf;

use geotiffy_core::{
    Compression, ConvertOptions, Cut, Fit, Layout, Numbers, Range, Resampling, Shape,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::crs::read;
use crate::failed;
use crate::raster::{Corners, area_of};

/// What a tool is to make, by the names that the Python code gives it. They are those of the commands.
#[derive(FromPyObject)]
#[pyo3(from_item_all)]
pub struct Options {
    area: Option<Corners>,
    area_crs: Option<String>,
    polygons: Option<PathBuf>,
    crs: Option<String>,
    pixel_size: Option<f64>,
    resampling: Option<String>,
    /// Empty for all.
    bands: Vec<usize>,
    kind: Option<String>,
    fit: String,
    range: Option<(f64, f64)>,
    compression: String,
    quality: u8,
    tolerance: f64,
    layout: String,
    overwrite: bool,
}

impl Options {
    /// Reads the file with polygons, if there is one.
    pub fn read(self) -> PyResult<ConvertOptions> {
        let made_from = self.polygons.iter().cloned().collect();
        let cut = match (self.polygons, self.area) {
            (Some(file), _) => Some(Cut::load(&file).map_err(failed)?),
            (None, Some(corners)) => Some(Cut {
                shape: Shape::Area(area_of(corners)),
                crs: read(self.area_crs)?,
            }),
            (None, None) => None,
        };
        Ok(ConvertOptions {
            cut,
            crs: read(self.crs)?,
            pixel_size: self.pixel_size,
            resampling: self.resampling.as_deref().map(resampling).transpose()?,
            bands: self.bands,
            fill_gaps: None,
            numbers: self.kind.as_deref().map(numbers).transpose()?,
            fit: fit(&self.fit, self.range)?,
            compression: compression(&self.compression, self.quality, self.tolerance)?,
            layout: layout(&self.layout)?,
            overwrite: self.overwrite,
            made_from,
        })
    }
}

/// `choices` are for the person who mistyped one.
pub fn unknown(what: &str, name: &str, choices: &str) -> PyErr {
    PyValueError::new_err(format!("there is no {what} \"{name}\": choose {choices}"))
}

pub fn numbers(kind: &str) -> PyResult<Numbers> {
    (Numbers::ALL.into_iter())
        .find(|numbers| numbers.name() == kind)
        .ok_or_else(|| PyValueError::new_err(format!("no file holds numbers of the kind {kind}")))
}

fn resampling(name: &str) -> PyResult<Resampling> {
    Ok(match name {
        "nearest" => Resampling::Nearest,
        "bilinear" => Resampling::Bilinear,
        "cubic" => Resampling::Cubic,
        "average" => Resampling::Average,
        "most-common" => Resampling::MostCommon,
        _ => {
            let choices = "nearest, bilinear, cubic, average or most-common";
            return Err(unknown("resampling", name, choices));
        }
    })
}

fn fit(name: &str, range: Option<(f64, f64)>) -> PyResult<Fit> {
    Ok(match name {
        "refuse" => Fit::Refuse,
        "cut-off" => Fit::CutOff,
        "stretch" => Fit::Stretch(range.map(range_of).transpose()?),
        _ => return Err(unknown("fit", name, "refuse, cut-off or stretch")),
    })
}

pub fn range_of((low, high): (f64, f64)) -> PyResult<Range> {
    Range::new(low, high).ok_or_else(|| {
        PyValueError::new_err("a range is two numbers, and the first is the lower one")
    })
}

pub fn compression(name: &str, quality: u8, tolerance: f64) -> PyResult<Compression> {
    Ok(match name {
        "none" => Compression::None,
        "lzw" => Compression::Lzw,
        "deflate" => Compression::Deflate,
        "zstd" => Compression::Zstd,
        "jpeg" => Compression::Jpeg { quality },
        "lerc" => Compression::Rounded { tolerance },
        _ => {
            let choices = "none, lzw, deflate, zstd, jpeg or lerc";
            return Err(unknown("compression", name, choices));
        }
    })
}

pub fn layout(name: &str) -> PyResult<Layout> {
    Ok(match name {
        "tiles" => Layout::Tiles,
        "strips" => Layout::Strips,
        "cog" => Layout::CloudOptimized,
        _ => return Err(unknown("layout", name, "tiles, strips or cog")),
    })
}
