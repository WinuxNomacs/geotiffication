use std::path::PathBuf;

/// Asks for files with the dialog of the system. An empty list means that the user chose none. Blocks until the dialog
/// is closed, so it has its own thread.
pub fn ask(dialog: rfd::FileDialog) -> Result<Vec<PathBuf>, String> {
    let files = answer(|| dialog.pick_files(), "Drop files on the window instead.")?;
    Ok(files.unwrap_or_default())
}

/// Asks for the name of a new file. The dialog itself asks before it lets the user choose one that exists. Blocks too.
pub fn ask_where_to_save(dialog: rfd::FileDialog) -> Result<Option<PathBuf>, String> {
    answer(
        || dialog.save_file(),
        "It needs a desktop portal or the program zenity.",
    )
}

fn answer<T>(ask: impl FnOnce() -> Option<T>, instead: &str) -> Result<Option<T>, String> {
    failure::forget();
    match ask() {
        None if failure::has_happened() => Err(format!(
            "This system has no file dialog to offer. {instead}"
        )),
        answer => Ok(answer),
    }
}

/// `rfd` gives the same answer when the user chooses nothing and when no dialog could be opened, which happens on Linux
/// desktops without a portal service and without `zenity`. Only its log tells them apart.
#[cfg(target_os = "linux")]
mod failure {
    use std::sync::atomic::{AtomicBool, Ordering};

    static HAPPENED: AtomicBool = AtomicBool::new(false);

    struct Listener;

    impl log::Log for Listener {
        fn enabled(&self, about: &log::Metadata) -> bool {
            about.level() == log::Level::Error && about.target().starts_with("rfd")
        }

        fn log(&self, record: &log::Record) {
            if self.enabled(record.metadata()) {
                HAPPENED.store(true, Ordering::Relaxed);
            }
        }

        fn flush(&self) {}
    }

    pub fn forget() {
        // Fails when it listens already.
        let _ = log::set_logger(&Listener);
        log::set_max_level(log::LevelFilter::Error);
        HAPPENED.store(false, Ordering::Relaxed);
    }

    pub fn has_happened() -> bool {
        HAPPENED.load(Ordering::Relaxed)
    }
}

#[cfg(not(target_os = "linux"))]
mod failure {
    pub fn forget() {}

    pub fn has_happened() -> bool {
        false
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// Changes the environment, so it needs a process of its own, which `cargo nextest` gives every test.
    #[test]
    fn a_desktop_without_a_file_dialog_is_not_taken_for_a_user_who_chose_nothing() {
        // SAFETY: no other thread of this process reads the environment now.
        unsafe {
            std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nowhere");
            std::env::set_var("PATH", "/nowhere");
        }
        let message = ask(rfd::FileDialog::new()).unwrap_err();
        assert!(message.contains("no file dialog"), "{message}");
        let message = ask_where_to_save(rfd::FileDialog::new()).unwrap_err();
        assert!(message.contains("no file dialog"), "{message}");
    }
}
