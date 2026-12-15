//! What Python sees of the engine. It only translates: what it lacks belongs in the core library.

use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use geotiffy_core::{ConvertOptions, Crs, Window};
use pyo3::create_exception;
use pyo3::exceptions::PyException;
use pyo3::prelude::*;
use pyo3::types::PyByteArray;

create_exception!(geotiffy, Error, PyException, "What went wrong, in words.");

fn failed(error: geotiffy_core::Error) -> PyErr {
    Error::new_err(error.to_string())
}

/// Threads of Python take turns with an open file.
#[pyclass(frozen)]
struct Raster {
    /// The process that opened it.
    process: u32,
    raster: Mutex<geotiffy_core::Raster>,
    #[pyo3(get)]
    width: usize,
    #[pyo3(get)]
    height: usize,
}

impl Raster {
    /// Runs work on the file while other threads of Python go on.
    fn with<T: Send>(
        &self,
        py: Python,
        work: impl FnOnce(&geotiffy_core::Raster) -> geotiffy_core::Result<T> + Send,
    ) -> PyResult<T> {
        // A forked process shares the place in the file with the one that opened it: each would read what the other looks for.
        if self.process != std::process::id() {
            return Err(Error::new_err(
                "the file was opened before this process was forked: open it again in this one",
            ));
        }
        py.detach(|| work(&self.raster.lock().unwrap_or_else(PoisonError::into_inner)))
            .map_err(failed)
    }
}

#[pymethods]
impl Raster {
    #[new]
    fn open(py: Python, path: PathBuf) -> PyResult<Self> {
        let raster = py
            .detach(|| geotiffy_core::Raster::open(path))
            .map_err(failed)?;
        let (width, height) = (raster.info().width, raster.info().height);
        Ok(Raster {
            process: std::process::id(),
            raster: Mutex::new(raster),
            width,
            height,
        })
    }

    fn read<'py>(
        &self,
        py: Python<'py>,
        band: usize,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
    ) -> PyResult<Bound<'py, PyByteArray>> {
        let window = Window {
            x,
            y,
            width,
            height,
        };
        let values = self.with(py, |raster| raster.read(band, window, width, height))?;
        PyByteArray::new_with(py, values.len() * size_of::<f64>(), |bytes| {
            for (bytes, value) in bytes.as_chunks_mut().0.iter_mut().zip(&values) {
                *bytes = value.to_ne_bytes();
            }
            Ok(())
        })
    }

    fn convert(&self, py: Python, result: PathBuf, epsg: Option<u32>) -> PyResult<()> {
        self.with(py, |raster| {
            let options = ConvertOptions {
                crs: epsg.map(Crs::from_epsg).transpose()?,
                ..Default::default()
            };
            let on_progress = &mut |_| ControlFlow::Continue(());
            geotiffy_core::convert(raster, &result, &options, on_progress)
        })
    }
}

#[pymodule]
mod _engine {
    #[pymodule_export]
    use super::{Error, Raster};
    use pyo3::prelude::*;

    /// The version of GDAL inside the package.
    #[pyfunction]
    fn engine_version() -> String {
        geotiffy_core::engine_version()
    }
}
