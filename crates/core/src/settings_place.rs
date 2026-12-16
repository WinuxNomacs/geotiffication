//! Where the program keeps what it remembers, when that is not the system's own place for it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Names the file the settings are kept in, such as one on a USB stick, or a scratch file to try the program with.
const VARIABLE: &str = "GEOTIFFY_SETTINGS";

/// A folder with this name beside the program takes the settings and everything else that the program keeps.
const FOLDER: &str = "geotiffy-settings";

/// The file that the user chose for the settings: the one that `GEOTIFFY_SETTINGS` names, or else one in the folder
/// `geotiffy-settings` beside the program, if there is such a folder. `None` for the system's own place.
pub fn settings_file() -> Option<PathBuf> {
    chosen(
        std::env::var_os(VARIABLE),
        std::env::current_exe().ok().as_deref(),
    )
}

fn chosen(variable: Option<OsString>, program: Option<&Path>) -> Option<PathBuf> {
    // An empty name cannot be made absolute, so it names none.
    let named = variable.and_then(|file| std::path::absolute(file).ok());
    named.or_else(|| {
        let folder = program?.parent()?.join(FOLDER);
        folder.is_dir().then(|| folder.join("settings.ron"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variable_names_the_settings_file_and_an_empty_one_is_ignored() {
        assert_eq!(chosen(None, None), None);
        assert_eq!(chosen(Some("".into()), None), None);
        let file = chosen(Some("portable/settings.ron".into()), None).unwrap();
        assert!(file.is_absolute(), "{}", file.display());
        assert!(
            file.ends_with("portable/settings.ron"),
            "{}",
            file.display()
        );
    }

    #[test]
    fn a_folder_beside_the_program_takes_the_settings_unless_the_variable_names_a_file() {
        let place = tempfile::tempdir().unwrap();
        let program = place.path().join("geotiffy.exe");
        assert_eq!(chosen(None, Some(&program)), None);

        // A file with that name is not what the user is told to make.
        let folder = place.path().join("geotiffy-settings");
        std::fs::write(&folder, "").unwrap();
        assert_eq!(chosen(None, Some(&program)), None);
        std::fs::remove_file(&folder).unwrap();

        std::fs::create_dir(&folder).unwrap();
        let inside = Some(folder.join("settings.ron"));
        assert_eq!(chosen(None, Some(&program)), inside);
        assert_eq!(chosen(Some("".into()), Some(&program)), inside);
        let named = std::path::absolute("elsewhere.ron").unwrap();
        assert_eq!(
            chosen(Some(named.clone().into()), Some(&program)),
            Some(named)
        );
    }
}
