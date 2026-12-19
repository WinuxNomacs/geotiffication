//! What Python sees of the engine, under the name `geotiffy._engine`. It only translates: what it lacks belongs in the core
//! library. The Python code in `geotiffy/` gives it the shape that scripts use.

mod crs;
mod editing;
mod job;
mod looks;
mod making;
mod measuring;
mod options;
mod projects;
mod raster;
mod writing;

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;

use pyo3::create_exception;
use pyo3::exceptions::PyException;
use pyo3::prelude::*;

create_exception!(
    geotiffy,
    Error,
    PyException,
    "What went wrong, in words meant for people."
);

fn failed(error: geotiffy_core::Error) -> PyErr {
    Error::new_err(error.to_string())
}

/// Something that is open in this process, until it is closed. Threads take turns with it.
pub struct Open<T> {
    /// The process that opened it.
    process: u32,
    inner: Mutex<Option<T>>,
    /// Whose turn it is.
    user: Mutex<Option<ThreadId>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends the turn, also when the work panics.
struct Turn<'a>(&'a Mutex<Option<ThreadId>>);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *locked(self.0) = None;
    }
}

impl<T: Send> Open<T> {
    fn new(inner: T) -> Self {
        Open {
            process: std::process::id(),
            inner: Mutex::new(Some(inner)),
            user: Mutex::new(None),
        }
    }

    /// Runs work while other threads of Python go on.
    fn with<R: Send>(&self, py: Python, work: impl FnOnce(&mut T) -> R + Send) -> PyResult<R> {
        self.reach(py, |inner| inner.as_mut().map(work))
    }

    fn take(&self, py: Python) -> PyResult<T> {
        self.reach(py, Option::take)
    }

    /// Does nothing when it is closed already, and to what belongs to another process.
    fn close(&self, py: Python) -> PyResult<()> {
        if self.process == std::process::id() {
            self.reach(py, |inner| {
                *inner = None;
                Some(())
            })?;
        }
        Ok(())
    }

    fn reach<R: Send>(
        &self,
        py: Python,
        work: impl FnOnce(&mut Option<T>) -> Option<R> + Send,
    ) -> PyResult<R> {
        // A forked process shares the place in the file with the one that opened it: each would read what the other looks for.
        if self.process != std::process::id() {
            return Err(Error::new_err(
                "the file was opened before this process was forked: open it again in this one",
            ));
        }
        let this = std::thread::current().id();
        if *locked(&self.user) == Some(this) {
            return Err(Error::new_err(
                "the file is being worked on: the function that is told about the progress cannot use it",
            ));
        }
        // Waiting for a turn while holding on to Python would stop the thread that has it.
        py.detach(|| {
            let mut inner = locked(&self.inner);
            *locked(&self.user) = Some(this);
            let _turn = Turn(&self.user);
            work(&mut inner)
        })
        .ok_or_else(|| Error::new_err("the file is closed"))
    }
}

impl<T> Drop for Open<T> {
    /// What a forked process has is a copy. Closing it would wait for threads that only the first process has, and delete the
    /// unfinished files that the first one is still writing. So it is left alone, and goes with the forked process.
    fn drop(&mut self) {
        if self.process != std::process::id() {
            let inner = (self.inner.get_mut()).unwrap_or_else(PoisonError::into_inner);
            std::mem::forget(inner.take());
        }
    }
}

#[pymodule]
mod _engine {
    use pyo3::prelude::*;

    #[pymodule_export]
    use super::Error;
    #[pymodule_export]
    use super::crs::{crs_from_epsg, crs_from_json};
    #[pymodule_export]
    use super::editing::{Editing, SavedCopy};
    #[pymodule_export]
    use super::making::{
        build_overviews, calculate, colours, contours, convert, join, reclassify, sieve, terrain,
    };
    #[pymodule_export]
    use super::measuring::{
        compare, count_values, histogram, profile, stats, validate, volumes, zones,
    };
    #[pymodule_export]
    use super::projects::{
        basemap, basemaps, describe_vector, draw_project, load_project, save_project,
        save_project_picture,
    };
    #[pymodule_export]
    use super::raster::Raster;
    #[pymodule_export]
    use super::writing::NewRaster;

    /// The version of GDAL inside the package.
    #[pyfunction]
    fn engine_version() -> String {
        geotiffy_core::engine_version()
    }

    /// The licences of Geotiffy and the notices of everything inside the package.
    #[pyfunction]
    fn licences() -> &'static str {
        geotiffy_core::LICENCES
    }
}
