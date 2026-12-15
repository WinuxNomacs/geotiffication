use std::ops::ControlFlow;

use geotiffy_core::OnProgress;
use pyo3::prelude::*;

use crate::failed;

/// Runs long work. It tells `progress`, a function of Python, how much is done, from 0 to 1. An error in that function and
/// Ctrl+C stop the work, and reach the script once it has stopped.
pub fn run<T>(
    progress: Option<Py<PyAny>>,
    work: impl FnOnce(OnProgress) -> geotiffy_core::Result<T>,
) -> PyResult<T> {
    let mut stopped_by = None;
    let outcome = work(&mut |done| {
        let told = Python::attach(|py| {
            py.check_signals()?;
            if let Some(progress) = &progress {
                progress.call1(py, (done,))?;
            }
            Ok(())
        });
        match told {
            Ok(()) => ControlFlow::Continue(()),
            Err(error) => {
                stopped_by = Some(error);
                ControlFlow::Break(())
            }
        }
    });
    match stopped_by {
        Some(error) => Err(error),
        None => outcome.map_err(failed),
    }
}
