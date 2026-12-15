//! The files of layers, as the map and every tool open them: with overviews that could not be kept beside them, and with
//! edits that are not saved yet.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use geotiffy_core::{EditedView, Raster, TemporaryOverviews};

/// How to open the file of a layer. It opens the same when the layer has been edited further since.
#[derive(Clone)]
pub struct LayerFile {
    path: PathBuf,
    /// Tells whether two names are of the same file.
    real: PathBuf,
    overviews: Option<Arc<TemporaryOverviews>>,
    edits: Option<EditedView>,
    gate: Arc<Gate>,
}

impl LayerFile {
    /// Asks the disk, so it is not for the thread of the window.
    pub fn new(path: PathBuf) -> Self {
        LayerFile {
            real: path.canonicalize().unwrap_or_else(|_| path.clone()),
            path,
            overviews: None,
            edits: None,
            gate: Arc::default(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn overviews(&self) -> Option<&TemporaryOverviews> {
        self.overviews.as_deref()
    }

    pub fn with_overviews(&self, overviews: Option<Arc<TemporaryOverviews>>) -> Self {
        LayerFile {
            overviews,
            ..self.clone()
        }
    }

    /// `None` for the file as it is on the disk.
    pub fn with_edits(&self, edits: Option<EditedView>) -> Self {
        LayerFile {
            edits,
            ..self.clone()
        }
    }

    pub fn is_same_file(&self, other: &LayerFile) -> bool {
        self.real == other.real
    }

    /// Has two layers with the same file wait for each other when it is replaced.
    pub fn share_gate(&mut self, other: &LayerFile) {
        self.gate = other.gate.clone();
    }

    pub fn gate(&self) -> &Arc<Gate> {
        &self.gate
    }

    /// Opens it for a while. What says that it is in use comes first, so that it is dropped after the raster.
    pub fn open(&self) -> Result<(InUse, Raster), String> {
        let in_use = self.in_use();
        Ok((in_use, self.open_to_draw()?))
    }

    /// Says that the file is being read, for as long as it is kept. Waits while the file is being replaced.
    pub fn in_use(&self) -> InUse {
        let mut state = self.gate.lock();
        while state.is_shut {
            state = (self.gate.changed.wait(state)).unwrap_or_else(PoisonError::into_inner);
        }
        state.readers += 1;
        InUse(self.clone())
    }

    /// Only for the threads that draw tiles: they let go of the file when they are told to. This has to be kept until the raster
    /// is closed.
    pub fn open_to_draw(&self) -> Result<Raster, String> {
        match (&self.edits, &self.overviews) {
            (Some(edits), _) => Raster::open_edited(edits),
            (None, Some(overviews)) => Raster::open_with(&self.path, overviews),
            (None, None) => Raster::open(&self.path),
        }
        .map_err(|error| error.to_string())
    }
}

/// Keeps a file from being replaced, and the temporary files that belong to it from being deleted.
pub struct InUse(LayerFile);

impl Drop for InUse {
    fn drop(&mut self) {
        self.0.gate.lock().readers -= 1;
        self.0.gate.changed.notify_all();
    }
}

/// Counts who reads a file, and keeps it closed while it is replaced.
#[derive(Default)]
pub struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Default)]
struct GateState {
    readers: usize,
    is_shut: bool,
}

impl Gate {
    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until nobody reads the file, and lets nobody open it until the answer is dropped. `None` when `gives_up` says so first.
    pub fn shut(&self, mut gives_up: impl FnMut() -> bool) -> Option<Shut<'_>> {
        let mut state = self.lock();
        while state.readers > 0 || state.is_shut {
            if gives_up() {
                return None;
            }
            let wait = Duration::from_millis(50);
            (state, _) =
                (self.changed.wait_timeout(state, wait)).unwrap_or_else(PoisonError::into_inner);
        }
        state.is_shut = true;
        Some(Shut(self))
    }

    /// Does something that must not happen while the file is being replaced, or leaves it.
    pub fn unless_shut(&self, act: impl FnOnce()) {
        let state = self.lock();
        if !state.is_shut {
            act();
        }
    }
}

/// Nobody opens the file as long as this is there.
pub struct Shut<'a>(&'a Gate);

impl Drop for Shut<'_> {
    fn drop(&mut self) {
        self.0.lock().is_shut = false;
        self.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::thread;

    use super::*;

    #[test]
    fn a_file_is_replaced_only_when_nobody_reads_it_and_nobody_opens_it_meanwhile() {
        let file = LayerFile::new("map.tif".into());
        let mut other = LayerFile::new("map.tif".into());
        assert!(file.is_same_file(&other));
        other.share_gate(&file);

        let reading = other.in_use();
        let mut asked = 0;
        let shut = file.gate().shut(|| {
            asked += 1;
            asked > 2
        });
        assert!(shut.is_none());
        drop(reading);

        let shut = file.gate().shut(|| panic!("nobody reads it"));
        let mut is_done = false;
        file.gate().unless_shut(|| is_done = true);
        assert!(!is_done);
        let (sender, opened) = channel();
        let reader = thread::spawn(move || {
            let _in_use = other.in_use();
            sender.send(()).unwrap();
        });
        assert!(opened.recv_timeout(Duration::from_millis(200)).is_err());
        drop(shut);
        opened.recv_timeout(Duration::from_secs(20)).unwrap();
        reader.join().unwrap();
        file.gate().unless_shut(|| is_done = true);
        assert!(is_done && file.gate().shut(|| true).is_some());
    }

    #[test]
    fn two_names_of_one_file_are_the_same_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("map.tif");
        std::fs::write(&path, "").unwrap();
        std::fs::create_dir(folder.path().join("below")).unwrap();
        let other = folder.path().join("below").join("..").join("map.tif");
        let file = LayerFile::new(path);
        assert!(file.is_same_file(&LayerFile::new(other)));
        let third = LayerFile::new(folder.path().join("other.tif"));
        assert!(!file.is_same_file(&third));
    }
}
