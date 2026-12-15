use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// The most dialogs whose folders are kept: far more than there are.
const MOST_FOLDERS: usize = 50;

/// The folder that each file dialog was last left in, by its title.
#[derive(Clone, Default)]
pub struct Folders(Arc<Mutex<BTreeMap<String, PathBuf>>>);

impl Folders {
    pub fn new(mut known: BTreeMap<String, PathBuf>) -> Self {
        known.retain(|_, folder| folder.is_absolute());
        Folders(Arc::new(Mutex::new(
            known.into_iter().take(MOST_FOLDERS).collect(),
        )))
    }

    pub fn known(&self) -> BTreeMap<String, PathBuf> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The dialog with its title, in the folder that the last one with this title was left in.
    fn start(&self, dialog: rfd::FileDialog, title: &str) -> rfd::FileDialog {
        let dialog = dialog.set_title(title);
        match self.known().get(title) {
            Some(folder) => dialog.set_directory(folder),
            None => dialog,
        }
    }

    fn remember(&self, title: &str, chosen: &Path) {
        let Some(folder) = chosen.parent().filter(|folder| folder.is_absolute()) else {
            return;
        };
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() < MOST_FOLDERS || known.contains_key(title) {
            known.insert(title.to_owned(), folder.to_owned());
        }
    }
}

/// Asks for files with the dialog of the system. An empty list means that the user chose none. Blocks until the dialog
/// is closed, so it has its own thread.
pub fn ask(
    dialog: rfd::FileDialog,
    title: &str,
    folders: &Folders,
) -> Result<Vec<PathBuf>, String> {
    let dialog = folders.start(dialog, title);
    let files = answer(|| dialog.pick_files(), "Drop files on the window instead.")?;
    if let Some(file) = files.iter().flatten().next() {
        folders.remember(title, file);
    }
    Ok(files.unwrap_or_default())
}

/// Asks for the name of a new file. The dialog itself asks before it lets the user choose one that exists. Blocks too.
pub fn ask_where_to_save(
    dialog: rfd::FileDialog,
    title: &str,
    folders: &Folders,
) -> Result<Option<PathBuf>, String> {
    let dialog = folders.start(dialog, title);
    let file = answer(
        || dialog.save_file(),
        "It needs a desktop portal or the program zenity.",
    )?;
    if let Some(file) = &file {
        folders.remember(title, file);
    }
    Ok(file)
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
        let message = ask(rfd::FileDialog::new(), "Open files", &Folders::default()).unwrap_err();
        assert!(message.contains("no file dialog"), "{message}");
        let message =
            ask_where_to_save(rfd::FileDialog::new(), "Save as", &Folders::default()).unwrap_err();
        assert!(message.contains("no file dialog"), "{message}");
    }
}

#[cfg(test)]
mod folders {
    use super::*;

    #[test]
    fn each_dialog_remembers_the_folder_of_the_file_chosen_last() {
        let root = std::path::absolute("/maps").unwrap();
        let folders = Folders::default();
        folders.remember("Open files", &root.join("a").join("hills.tif"));
        folders.remember("Save the project", &root.join("b.geotiffy"));
        folders.remember("Open files", &root.join("c").join("lower.tif"));
        folders.remember("Choose polygons", Path::new("fields.geojson"));
        let known = folders.known();
        assert_eq!(known.len(), 2);
        assert_eq!(known["Open files"], root.join("c"));
        assert_eq!(known["Save the project"], root);

        let many = (0..MOST_FOLDERS + 5).map(|number| format!("dialog {number}"));
        for title in many {
            folders.remember(&title, &root.join("x.tif"));
        }
        assert_eq!(folders.known().len(), MOST_FOLDERS);
        folders.remember("Open files", &root.join("d").join("x.tif"));
        assert_eq!(folders.known()["Open files"], root.join("d"));
    }
}
