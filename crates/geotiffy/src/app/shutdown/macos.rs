//! macOS asks the program, not its window, to quit: Cmd+Q, Quit in the Dock, logging out. winit lets AppKit end the program at
//! once, so edits were lost without a question, and the global data of GDAL and PROJ was taken away while a thread could still
//! use it. The program answers for itself instead: with work at risk it refuses and asks the user; otherwise it closes its
//! window, and ends as it does then. Only when the system ends the session with nothing at risk, it lets AppKit end it, since a
//! refusal would stop the logging out.

use std::sync::OnceLock;

use eframe::egui;
use objc2::ffi::{class_addMethod, object_getClass};
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{class, msg_send, sel};

static CONTEXT: OnceLock<egui::Context> = OnceLock::new();

/// `applicationShouldTerminate:`, as a function.
type Answer = extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize;

/// The answers of `applicationShouldTerminate:`. The third, to answer later, keeps AppKit waiting in a loop of its own, where the
/// window closes but the program does not end.
const TERMINATE_CANCEL: usize = 0;
const TERMINATE_NOW: usize = 1;

/// The parameter `kAEQuitReason` ('why?') of the event to quit, which the system adds when it ends the session.
const QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");

/// Answers for the program from now on. Call it in the main thread, once winit has made the delegate of the application.
pub(in crate::app) fn watch(context: &egui::Context) {
    if CONTEXT.set(context.clone()).is_err() {
        return;
    }
    let answer: Answer = should_end;
    // SAFETY: the main thread sends these messages, which both classes answer. The method added has the types that its
    // description gives: an unsigned integer returned, and an object besides the receiver and the selector.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let delegate: *mut AnyObject = msg_send![app, delegate];
        if delegate.is_null() {
            return;
        }
        let class = object_getClass(delegate).cast_mut();
        let answer = std::mem::transmute::<Answer, Imp>(answer);
        // When the delegate already answers, it keeps its own answer.
        let _ = class_addMethod(
            class,
            sel!(applicationShouldTerminate:),
            answer,
            c"Q@:@".as_ptr(),
        );
    }
}

extern "C-unwind" fn should_end(
    _delegate: *mut AnyObject,
    _selector: Sel,
    _app: *mut AnyObject,
) -> usize {
    let context = CONTEXT.get();
    if super::has_to_wait(context) {
        return TERMINATE_CANCEL;
    }
    if is_ending_session() {
        return TERMINATE_NOW;
    }
    if let Some(context) = context {
        context.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    TERMINATE_CANCEL
}

/// Whether the system logs out, restarts or shuts down, rather than the user quitting the program.
fn is_ending_session() -> bool {
    // SAFETY: messages that these classes answer, sent in the main thread, where the event being handled is.
    unsafe {
        let events: *mut AnyObject =
            msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
        let event: *mut AnyObject = msg_send![events, currentAppleEvent];
        if event.is_null() {
            return false;
        }
        let reason: *mut AnyObject = msg_send![event, paramDescriptorForKeyword: QUIT_REASON];
        !reason.is_null()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{set_at_risk, was_refused};
    use super::*;

    fn closes(context: &egui::Context) -> bool {
        let output = context.run_ui(egui::RawInput::default(), |_| {});
        (output.viewport_output.values())
            .any(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close))
    }

    #[test]
    fn quitting_asks_while_work_would_be_lost_and_closes_the_window_otherwise() {
        let context = egui::Context::default();
        let _ = CONTEXT.set(context.clone());
        let none = std::ptr::null_mut();
        set_at_risk(true);
        assert_eq!(
            should_end(none, sel!(applicationShouldTerminate:), none),
            TERMINATE_CANCEL
        );
        assert!(was_refused() && !closes(&context));
        set_at_risk(false);
        // Refused too, so that the program ends in its own way, once the window has closed.
        assert_eq!(
            should_end(none, sel!(applicationShouldTerminate:), none),
            TERMINATE_CANCEL
        );
        assert!(!was_refused() && closes(&context));
    }
}
