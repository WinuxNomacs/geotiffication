use std::io::{self, IsTerminal as _, Write as _};
use std::ops::ControlFlow;

use crate::interrupt;

/// Shows how far a job is, on stderr and only in a terminal, and stops it on Ctrl+C.
pub struct Progress {
    doing: &'static str,
    shown: Option<u8>,
    visible: bool,
}

impl Progress {
    pub fn new(doing: &'static str) -> Self {
        interrupt::listen();
        Progress {
            doing,
            shown: None,
            visible: io::stderr().is_terminal(),
        }
    }

    pub fn update(&mut self, done: f64) -> ControlFlow<()> {
        let percent = (done * 100.0) as u8;
        if self.visible && self.shown != Some(percent) {
            self.shown = Some(percent);
            // Progress that cannot be shown is no reason to stop.
            let _ = write!(io::stderr(), "\r{} {percent}%", self.doing);
        }
        if interrupt::was_asked() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

impl Drop for Progress {
    /// Clears the line, for what is printed next.
    fn drop(&mut self) {
        if self.shown.is_some() {
            let width = self.doing.len() + " 100%".len();
            let _ = write!(io::stderr(), "\r{:width$}\r", "");
        }
    }
}
