use std::ops::ControlFlow;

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
