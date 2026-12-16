//! What the window remembers between runs: where its panels are, the files opened last, and the folder that each file
//! dialog was left in. eframe keeps them with the size and place of the window.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eframe::egui::pos2;
use serde::{Deserialize, Serialize};

use super::App;
use super::basemaps::KeptService;
use super::open_dialog::Folders;
use super::panels::Place;

/// Under which eframe keeps them.
pub const KEY: &str = "geotiffy";

/// The most files and projects in "Recent".
pub const MOST_RECENT: usize = 10;

/// What to tell the user when the settings cannot be kept in the file they chose, such as one on a write-protected USB
/// stick: eframe says nothing.
pub fn problem_with(file: &Path) -> Option<String> {
    let folder = file.parent().unwrap_or(file);
    let outcome = std::fs::create_dir_all(folder).and_then(|()| {
        std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(file)
    });
    let error = outcome.err()?;
    Some(format!(
        "What geotiffy remembers cannot be kept in {}: {error}",
        file.display()
    ))
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// By the name of each panel.
    pub panels: BTreeMap<String, Side>,
    /// The last one first.
    pub recent: Vec<PathBuf>,
    /// By the title of each dialog.
    pub folders: BTreeMap<String, PathBuf>,
    /// The listed services of map tiles that the user has chosen before, by their words.
    pub basemaps: Vec<String>,
    /// The services of map tiles that the user added. An address can hold a key.
    pub services: Vec<KeptService>,
}

/// Where a panel is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
    Bottom,
    /// Its top left corner.
    Floating(f32, f32),
}

impl App {
    pub(super) fn settings(&self) -> Settings {
        let panels = self.panels.iter().map(|panel| {
            let side = match panel.place {
                Place::Left => Side::Left,
                Place::Right => Side::Right,
                Place::Bottom => Side::Bottom,
                Place::Floating(corner) => Side::Floating(corner.x, corner.y),
            };
            (panel.name().to_owned(), side)
        });
        Settings {
            panels: panels.collect(),
            recent: self.recent.clone(),
            folders: self.folders.known(),
            basemaps: self.basemaps.agreed.iter().cloned().collect(),
            services: self.basemaps.kept_services(),
        }
    }

    /// Takes over what is remembered. What makes no sense is left out: the file may have been changed by hand.
    pub(super) fn use_settings(&mut self, settings: Settings) {
        for panel in &mut self.panels {
            let place = match settings.panels.get(panel.name()) {
                Some(Side::Left) => Place::Left,
                Some(Side::Right) => Place::Right,
                Some(Side::Bottom) => Place::Bottom,
                Some(Side::Floating(x, y)) if x.is_finite() && y.is_finite() => {
                    // A screen that was there may be gone, so it is kept within reach.
                    Place::Floating(pos2(x.clamp(0.0, 10_000.0), y.clamp(0.0, 10_000.0)))
                }
                _ => continue,
            };
            panel.place = place;
        }
        let recent = settings
            .recent
            .into_iter()
            .filter(|file| file.is_absolute());
        self.recent = recent.take(MOST_RECENT).collect();
        self.folders = Folders::new(settings.folders);
        (self.basemaps).use_settings(settings.basemaps, &settings.services);
    }

    /// Puts a file or project first in "Recent".
    pub(super) fn opened(&mut self, file: &Path) {
        let Ok(file) = std::path::absolute(file) else {
            return;
        };
        self.recent.retain(|known| *known != file);
        self.recent.insert(0, file);
        self.recent.truncate(MOST_RECENT);
    }

    /// Takes a file out of "Recent", since it cannot be opened.
    pub(super) fn forget(&mut self, file: &Path) {
        if let Ok(file) = std::path::absolute(file) {
            self.recent.retain(|known| *known != file);
        }
    }
}
