//! Ctrl+C asks the running job to stop, so that it can remove its unfinished file. A second one ends the program at once.

use std::sync::atomic::{AtomicBool, Ordering};

/// What shells expect of a program that Ctrl+C stopped.
pub const EXIT_CODE: u8 = 130;

static ASKED: AtomicBool = AtomicBool::new(false);

pub fn was_asked() -> bool {
    ASKED.load(Ordering::Relaxed)
}

#[cfg(windows)]
pub fn listen() {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

    // SAFETY: the handler has the signature Windows asks for, and lives as long as the program. If this fails, Ctrl+C
    // ends the program at once, as without a handler.
    unsafe { SetConsoleCtrlHandler(Some(handle), 1) };
}

/// Windows calls this on a thread of its own.
#[cfg(windows)]
unsafe extern "system" fn handle(event: u32) -> i32 {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};

    let asked_before = ASKED.swap(true, Ordering::Relaxed);
    if event != CTRL_C_EVENT && event != CTRL_BREAK_EVENT {
        // The console is closing, and Windows ends the program when this returns. It allows about five seconds.
        std::thread::sleep(std::time::Duration::from_secs(10));
    }
    i32::from(!asked_before)
}

#[cfg(unix)]
pub fn listen() {
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only does what is allowed inside a signal handler.
        unsafe {
            // Ignored on purpose, as under `nohup`: leave it so.
            if libc::signal(signal, libc::SIG_IGN) != libc::SIG_IGN {
                libc::signal(signal, handle as *const () as libc::sighandler_t);
            }
        }
    }
}

#[cfg(unix)]
extern "C" fn handle(_signal: libc::c_int) {
    if ASKED.swap(true, Ordering::Relaxed) {
        // SAFETY: ends the program without running anything else, which is allowed here.
        unsafe { libc::_exit(EXIT_CODE.into()) };
    }
}
