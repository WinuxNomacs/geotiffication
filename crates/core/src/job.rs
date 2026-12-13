use std::any::Any;
use std::ffi::{c_char, c_int, c_void};
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::ptr;

use crate::engine;
use crate::error::{Error, Result};

/// Called during long work with the part that is done, from 0 to 1. `Break` stops the work, which then returns an error
/// whose [`Error::is_cancelled`] is true.
pub type OnProgress<'a> = &'a mut dyn FnMut(f64) -> ControlFlow<()>;

pub(crate) fn report(on_progress: OnProgress, done: usize, all: usize) -> Result<()> {
    match on_progress(done as f64 / all.max(1) as f64) {
        ControlFlow::Continue(()) => Ok(()),
        ControlFlow::Break(()) => Err(Error::cancelled()),
    }
}

/// Passes the progress of a GDAL function on.
pub(crate) struct Watcher<'a> {
    on_progress: OnProgress<'a>,
    cancelled: bool,
    panic: Option<Box<dyn Any + Send>>,
}

impl<'a> Watcher<'a> {
    pub(crate) fn new(on_progress: OnProgress<'a>) -> Self {
        Watcher {
            on_progress,
            cancelled: false,
            panic: None,
        }
    }

    /// What to give GDAL together with [`watch`].
    pub(crate) fn pointer(&mut self) -> *mut c_void {
        ptr::from_mut(self).cast()
    }

    /// The outcome of the GDAL function, once it has returned. `succeeded` is what GDAL itself says.
    pub(crate) fn outcome(self, succeeded: bool) -> Result<()> {
        if let Some(panic) = self.panic {
            resume_unwind(panic);
        }
        if self.cancelled {
            Err(Error::cancelled())
        } else if succeeded {
            engine::system_error().map_or(Ok(()), Err)
        } else {
            Err(engine::last_error())
        }
    }
}

/// Called by GDAL, which stops when the answer is 0. The last argument must be a watcher that nothing else uses meanwhile.
pub(crate) unsafe extern "C" fn watch(
    done: f64,
    _message: *const c_char,
    watcher: *mut c_void,
) -> c_int {
    // SAFETY: as the caller promises.
    let watcher = unsafe { &mut *watcher.cast::<Watcher>() };
    // A panic must not travel through C++.
    let answer = catch_unwind(AssertUnwindSafe(|| (watcher.on_progress)(done)));
    match answer {
        Ok(ControlFlow::Continue(())) => return 1,
        Ok(ControlFlow::Break(())) => watcher.cancelled = true,
        Err(panic) => watcher.panic = Some(panic),
    }
    0
}
