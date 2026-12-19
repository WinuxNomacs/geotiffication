//! Keeps the system from ending the program while work would be lost. Windows asks when the user logs off or the computer shuts
//! down, macOS also when the user quits (Cmd+Q, the Dock). Then the user is asked what becomes of the work, as when closing the
//! window.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
pub(super) use macos::{teach, watch};
#[cfg(windows)]
pub(super) use windows::watch;

static IS_AT_RISK: AtomicBool = AtomicBool::new(false);
static WAS_ASKED: AtomicBool = AtomicBool::new(false);

/// Tells the system whether work would be lost now. Call it in the thread of the window.
pub(super) fn set_at_risk(is_at_risk: bool) {
    let has_changed = IS_AT_RISK.swap(is_at_risk, Ordering::Relaxed) != is_at_risk;
    #[cfg(windows)]
    if has_changed {
        windows::tell(is_at_risk);
    }
    // macOS asks when it is about to end the program, and has nothing to be told before.
    #[cfg(not(windows))]
    let _ = has_changed;
}

/// Whether the system has been told to wait since this was asked last. Then the user is to say what becomes of the work.
pub(super) fn was_refused() -> bool {
    WAS_ASKED.swap(false, Ordering::Relaxed)
}

#[cfg(test)]
pub(super) fn refuse() {
    WAS_ASKED.store(true, Ordering::Relaxed);
}

/// Answers the system: whether it has to wait. When it does, the window is drawn again to ask the user.
fn has_to_wait(context: Option<&egui::Context>) -> bool {
    if !IS_AT_RISK.load(Ordering::Relaxed) {
        return false;
    }
    WAS_ASKED.store(true, Ordering::Relaxed);
    if let Some(context) = context {
        context.request_repaint();
    }
    true
}
