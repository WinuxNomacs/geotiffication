//! One program serves the terminal and the desktop, but Windows gives every terminal program a console window.
//!
//! On Windows 11 24H2 and later, windows.manifest asks for none when the program is started from the desktop. Earlier
//! versions ignore that, so the console that came with the program is closed here: it shows for a moment.

/// Closes the console if it exists only for this program, and leaves the user's own terminal alone.
#[cfg(windows)]
pub fn close_if_ours() {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};

    let mut processes = [0_u32; 2];
    // SAFETY: the buffer holds as many entries as the call is told. Both calls only concern this process's console.
    unsafe {
        if GetConsoleProcessList(processes.as_mut_ptr(), processes.len() as u32) == 1 {
            FreeConsole();
        }
    }
}

#[cfg(not(windows))]
pub fn close_if_ours() {}
