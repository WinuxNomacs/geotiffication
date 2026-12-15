use std::path::PathBuf;

use geotiffy_core::{BandDescription, Blank, Compression, Description, Layout, Numbers};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::pybacked::PyBackedBytes;

use crate::crs::read;
use crate::raster::part;
use crate::{Open, failed, job};

/// A new file that is given its pixels in parts.
#[pyclass(frozen, module = "geotiffy._engine")]
pub struct NewRaster {
    open: Open<geotiffy_core::NewRaster>,
}

/// What the new file is to be, by the names that the Python code gives them.
#[derive(FromPyObject)]
#[pyo3(from_item_all)]
struct Wanted {
    width: usize,
    height: usize,
    kind: String,
    crs: Option<String>,
    geotransform: Option<(f64, f64, f64, f64, f64, f64)>,
    nodata: Option<f64>,
    /// The name, unit, scale and offset of each.
    bands: Vec<(String, String, f64, f64)>,
    metadata: Vec<(String, String)>,
    opacity: bool,
    compression: String,
    quality: u8,
    tolerance: f64,
    layout: String,
    overwrite: bool,
    sources: Vec<PathBuf>,
}

#[pymethods]
impl NewRaster {
    #[new]
    fn create(py: Python, path: PathBuf, wanted: Wanted) -> PyResult<Self> {
        let numbers = (Numbers::ALL.into_iter())
            .find(|numbers| numbers.name() == wanted.kind)
            .ok_or_else(|| {
                PyValueError::new_err(format!("no file holds numbers of the kind {}", wanted.kind))
            })?;
        let blank = Blank {
            width: wanted.width,
            height: wanted.height,
            numbers,
            position: wanted.geotransform.map(Into::into),
            about: Description {
                crs: read(wanted.crs)?,
                nodata: wanted.nodata,
                bands: (wanted.bands.into_iter())
                    .map(|(name, unit, scale, offset)| BandDescription {
                        name,
                        unit,
                        scale,
                        offset,
                    })
                    .collect(),
                metadata: wanted.metadata,
            },
            has_opacity: wanted.opacity,
            compression: compression(&wanted.compression, wanted.quality, wanted.tolerance)?,
            layout: layout(&wanted.layout)?,
            overwrite: wanted.overwrite,
        };
        let sources: Vec<_> = wanted.sources.iter().map(PathBuf::as_path).collect();
        let new = py
            .detach(|| geotiffy_core::NewRaster::create(&path, blank, &sources))
            .map_err(failed)?;
        Ok(NewRaster {
            open: Open::new(new),
        })
    }

    fn write(
        &self,
        py: Python,
        band: usize,
        window: (usize, usize, usize, usize),
        pixels: PyBackedBytes,
    ) -> PyResult<()> {
        self.open
            .with(py, |new| new.write(band, part(window), &pixels))?
            .map_err(failed)
    }

    fn finish(&self, py: Python, progress: Option<Py<PyAny>>) -> PyResult<()> {
        let new = self.open.take(py)?;
        py.detach(|| job::run(progress, |on_progress| new.finish(on_progress)))
    }

    /// Nothing stays of it.
    fn give_up(&self, py: Python) -> bool {
        self.open.close(py)
    }
}

fn compression(name: &str, quality: u8, tolerance: f64) -> PyResult<Compression> {
    Ok(match name {
        "none" => Compression::None,
        "lzw" => Compression::Lzw,
        "deflate" => Compression::Deflate,
        "zstd" => Compression::Zstd,
        "jpeg" => Compression::Jpeg { quality },
        "lerc" => Compression::Rounded { tolerance },
        _ => {
            return Err(PyValueError::new_err(format!(
                "there is no compression \"{name}\": choose none, lzw, deflate, zstd, jpeg or lerc"
            )));
        }
    })
}

fn layout(name: &str) -> PyResult<Layout> {
    Ok(match name {
        "tiles" => Layout::Tiles,
        "strips" => Layout::Strips,
        "cog" => Layout::CloudOptimized,
        _ => {
            return Err(PyValueError::new_err(format!(
                "there is no layout \"{name}\": choose tiles, strips or cog"
            )));
        }
    })
}
