//! Keeps Windows from ending the program while work would be lost, when the user logs off or the computer shuts down.
//!
//! Windows asks every window first. Nobody answers for ours otherwise, and the program is ended without a question. An
//! installer that replaces the program asks in the same way.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, SetWindowLongPtrW, WM_QUERYENDSESSION, WNDPROC,
};

struct Watched {
    /// The address of the window.
    window: usize,
    /// What it did with its messages before.
    before: WNDPROC,
    context: egui::Context,
}

static WATCHED: OnceLock<Watched> = OnceLock::new();
static IS_AT_RISK: AtomicBool = AtomicBool::new(false);
static WAS_ASKED: AtomicBool = AtomicBool::new(false);

/// Answers for this window from now on. It has to be one of the current thread.
pub(super) fn watch(window: HWND, context: &egui::Context) {
    if WATCHED.get().is_some() {
        return;
    }
    // SAFETY: the window belongs to this thread, so it receives no message between the two steps, and what is replaced is a
    // function for messages, which is all that this value can be.
    unsafe {
        let before = SetWindowLongPtrW(window, GWLP_WNDPROC, answer as *const () as isize);
        let _ = WATCHED.set(Watched {
            window: window as usize,
            before: std::mem::transmute::<isize, WNDPROC>(before),
            context: context.clone(),
        });
    }
}

/// Tells Windows whether work would be lost now. Call it in the thread of the window.
pub(super) fn set_at_risk(is_at_risk: bool) {
    if IS_AT_RISK.swap(is_at_risk, Ordering::Relaxed) == is_at_risk {
        return;
    }
    let Some(watched) = WATCHED.get() else {
        return;
    };
    let window = watched.window as HWND;
    let reason: Vec<u16> = "There are changes that are not saved."
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: the window belongs to this thread, and Windows copies the text. When this fails, only the reason is missing.
    unsafe {
        match is_at_risk {
            true => ShutdownBlockReasonCreate(window, reason.as_ptr()),
            false => ShutdownBlockReasonDestroy(window),
        };
    }
}

/// Whether Windows has been told to wait since this was asked last. Then the user is to say what becomes of the work.
pub(super) fn was_refused() -> bool {
    WAS_ASKED.swap(false, Ordering::Relaxed)
}

#[cfg(test)]
pub(super) fn refuse() {
    WAS_ASKED.store(true, Ordering::Relaxed);
}

unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let watched = WATCHED.get();
    if message == WM_QUERYENDSESSION && IS_AT_RISK.load(Ordering::Relaxed) {
        WAS_ASKED.store(true, Ordering::Relaxed);
        if let Some(watched) = watched {
            watched.context.request_repaint();
        }
        return 0;
    }
    // SAFETY: the message goes on as it came.
    unsafe {
        match watched {
            Some(watched) => CallWindowProcW(watched.before, window, message, wparam, lparam),
            None => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, GetWindowTextLengthW, SendMessageW, WM_SETTEXT,
    };

    use super::*;

    #[test]
    fn windows_has_to_wait_only_while_work_would_be_lost() {
        let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
        let (class, text) = (wide("Static"), wide("hello"));
        let none = null_mut();
        // SAFETY: the texts outlive the calls, and the window belongs to this thread.
        unsafe {
            let style = 0;
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                style,
                0,
                0,
                0,
                0,
                none,
                none,
                none,
                null(),
            );
            let may_end = || SendMessageW(window, WM_QUERYENDSESSION, 0, 0) != 0;
            watch(window, &egui::Context::default());
            assert!(may_end() && !was_refused());
            set_at_risk(true);
            assert!(!may_end());
            assert!(was_refused() && !was_refused());
            set_at_risk(false);
            assert!(may_end() && !was_refused());
            // Every other message arrives as before.
            SendMessageW(window, WM_SETTEXT, 0, text.as_ptr() as LPARAM);
            assert_eq!(GetWindowTextLengthW(window), 5);
        }
    }
}
