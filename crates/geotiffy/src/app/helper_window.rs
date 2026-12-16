//! Keeps our window alive when Windows asks the program to close.
//!
//! winit makes an invisible window beside ours, through which other threads wake it up. An installer that replaces the program
//! asks every window of it to close. Ours may ask about unsaved edits and stay open, but the invisible one would be gone, and
//! ours would no longer show what happens.

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, EnumThreadWindows, GWLP_WNDPROC, GetClassNameW,
    SetWindowLongPtrW, WM_CLOSE, WNDPROC,
};

/// The class that winit gives it.
pub(super) const HELPER: &str = "Winit Thread Event Target";

/// What the window did with its messages before.
static BEFORE: OnceLock<WNDPROC> = OnceLock::new();

/// Lets the window of this class, made by the current thread, live until the program ends. Says whether there is one.
pub(super) fn protect(class: &str) -> bool {
    let mut search = (class, None);
    // SAFETY: the function below is called only during this call, with the address of `search`.
    unsafe {
        let given = (&raw mut search) as LPARAM;
        EnumThreadWindows(GetCurrentThreadId(), Some(compare), given);
    }
    let Some(window) = search.1 else {
        return false;
    };
    if BEFORE.get().is_none() {
        // SAFETY: the window belongs to this thread, so it receives no message between the two steps, and what is replaced
        // is a function for messages, which is all that this value can be.
        unsafe {
            let before = SetWindowLongPtrW(window, GWLP_WNDPROC, answer as *const () as isize);
            let _ = BEFORE.set(std::mem::transmute::<isize, WNDPROC>(before));
        }
    }
    true
}

unsafe extern "system" fn compare(window: HWND, given: LPARAM) -> i32 {
    // SAFETY: `protect` gives the address of its variable, and waits.
    let (class, found) = unsafe { &mut *(given as *mut (&str, Option<HWND>)) };
    let mut name = [0; 64];
    // SAFETY: the length is that of the buffer.
    let length = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    if String::from_utf16_lossy(&name[..length.max(0) as usize]) == *class {
        *found = Some(window);
    }
    i32::from(found.is_none())
}

unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_CLOSE {
        return 0;
    }
    // SAFETY: the message goes on as it came.
    unsafe {
        match BEFORE.get() {
            Some(before) => CallWindowProcW(*before, window, message, wparam, lparam),
            None => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, GetWindowTextLengthW, IsWindow, SendMessageW, WM_SETTEXT,
    };

    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    #[test]
    fn a_protected_window_stays_when_it_is_asked_to_close_and_still_gets_its_messages() {
        let (class, text) = (wide("Static"), wide("hello"));
        // SAFETY: the texts outlive the calls, and the windows belong to this thread.
        unsafe {
            let window = || {
                let none = null_mut();
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    none,
                    none,
                    none,
                    null(),
                )
            };
            assert!(!protect("Static"), "there is no window yet");
            let protected = window();
            assert!(protect("Static"));
            let other = window();

            SendMessageW(protected, WM_CLOSE, 0, 0);
            SendMessageW(other, WM_CLOSE, 0, 0);
            assert_eq!(
                (IsWindow(protected) != 0, IsWindow(other) != 0),
                (true, false)
            );
            SendMessageW(protected, WM_SETTEXT, 0, text.as_ptr() as LPARAM);
            assert_eq!(GetWindowTextLengthW(protected), 5);
        }
    }
}
