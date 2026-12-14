//! One program serves the terminal and the desktop, but Windows gives every terminal program a console window.
//!
//! On Windows 11 24H2 and later, windows.manifest asks for none when the program is started from the desktop. Earlier
//! versions ignore that, so the console that came with the program is closed here: it shows for a moment.

use std::io::IsTerminal as _;

/// Whether a message on stderr would go unseen, because the program was started from the desktop.
pub fn is_hidden() -> bool {
    !std::io::stderr().is_terminal() || is_ours()
}

/// Closes the console if it exists only for this program, and leaves the user's own terminal alone.
#[cfg(windows)]
pub fn close_if_ours() {
    if is_ours() {
        // SAFETY: only concerns this process's console.
        unsafe { windows_sys::Win32::System::Console::FreeConsole() };
    }
}

#[cfg(windows)]
fn is_ours() -> bool {
    let mut processes = [0_u32; 2];
    // SAFETY: the buffer holds as many entries as the call is told.
    let count = unsafe {
        windows_sys::Win32::System::Console::GetConsoleProcessList(
            processes.as_mut_ptr(),
            processes.len() as u32,
        )
    };
    count == 1
}

#[cfg(not(windows))]
pub fn close_if_ours() {}

#[cfg(not(windows))]
fn is_ours() -> bool {
    false
}
