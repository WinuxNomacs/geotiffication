//! Edits being made, taken back and saved, in a thread of its own for each step.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eframe::egui;
use geotiffy_core::{
    Change, Crs, Description, Edit, Edited, Editing, LayerId, NewMarking, Saving, Style,
};

use crate::app::files::LayerFile;
use crate::app::jobs::{self, Job, Opened, Progress};
use crate::app::reader::Closer;
use crate::app::saving::tif_name;
use crate::app::status::number_text;

/// Asks where to write, in the thread that does the work. `None` when no file was chosen.
pub type Ask = Box<dyn FnOnce() -> Result<Option<PathBuf>, String> + Send>;

/// What is done with the edits of a layer.
pub enum Step {
    /// Finds out what can be edited.
    Begin,
    Change(Edit),
    /// Whether the pixels with the old nodata value get the new one.
    Describe(Box<Description>, bool),
    Undo,
    Redo,
    /// Replaces the file. The old one can be kept beside it.
    Save {
        keep_old: bool,
    },
    SaveAs {
        ask: Ask,
        /// The names of all layers, with their files.
        layers: Vec<(String, PathBuf)>,
    },
}

impl Step {
    pub fn doing(&self) -> &'static str {
        match self {
            Step::Begin => "Looking at the file",
            Step::Change(_) => "Changing the pixels",
            Step::Describe(..) => "Changing what the file says",
            Step::Undo => "Taking the last edit back",
            Step::Redo => "Making the edit again",
            Step::Save { .. } | Step::SaveAs { .. } => "Saving",
        }
    }

    pub fn saves(&self) -> bool {
        matches!(self, Step::Save { .. } | Step::SaveAs { .. })
    }
}

/// What the panel needs to know about the edits while a thread has them.
#[derive(Clone)]
pub struct Known {
    pub description: Description,
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_unsaved: bool,
}

impl Known {
    fn of(editing: &Editing) -> Self {
        Known {
            description: editing.description().clone(),
            can_undo: editing.can_undo(),
            can_redo: editing.can_redo(),
            has_unsaved: editing.has_unsaved(),
        }
    }
}

/// How the layer is shown, so that it can be shown again as it is after the step.
pub struct Place {
    pub file: LayerFile,
    pub map: Option<Crs>,
    pub style: Option<Style>,
    /// All layers that show the same file.
    pub layers: Vec<LayerId>,
    pub closer: Closer,
}

pub struct Working {
    pub doing: &'static str,
    pub saves: bool,
    /// It only looks at the file.
    pub begins: bool,
    pub progress: Progress,
    /// Something else still reads the file that is to be replaced.
    pub is_waiting: Arc<AtomicBool>,
    /// The user has not chosen yet where to write.
    pub is_asking: Arc<AtomicBool>,
    pub job: Job<Done>,
}

/// What a step has come to.
pub struct Done {
    /// `None` when it has not even begun.
    pub editing: Option<(Box<Editing>, Known)>,
    /// Looked at again when the file was.
    pub saving: Option<Saving>,
    pub outcome: Result<Outcome, String>,
    /// How the layer is from now on, when it is different.
    pub opened: Option<Opened>,
    /// The threads that draw have been told to close the file.
    pub was_closed: bool,
}

pub enum Outcome {
    /// It was stopped, or there was nothing to do.
    Nothing,
    /// What to tell the user.
    Changed(String),
    Saved(String),
    SavedAs(PathBuf),
}

impl Working {
    pub fn start(
        context: &egui::Context,
        editing: Option<Box<Editing>>,
        step: Step,
        place: Place,
    ) -> Self {
        let progress = Progress::default();
        let is_waiting = Arc::new(AtomicBool::new(false));
        let is_asking = Arc::new(AtomicBool::new(matches!(step, Step::SaveAs { .. })));
        let shared = Shared {
            progress: progress.clone(),
            is_waiting: is_waiting.clone(),
            is_asking: is_asking.clone(),
        };
        Working {
            doing: step.doing(),
            saves: step.saves(),
            begins: matches!(step, Step::Begin),
            progress,
            is_waiting,
            is_asking,
            job: Job::start(context, move || match editing {
                Some(editing) => take(editing, step, &place, &shared),
                None => begin(&place.file),
            }),
        }
    }
}

/// What the window sees of the work, and stops it by.
struct Shared {
    progress: Progress,
    is_waiting: Arc<AtomicBool>,
    is_asking: Arc<AtomicBool>,
}

fn begin(file: &LayerFile) -> Done {
    let start = || {
        let (_in_use, raster) = file.open()?;
        let editing = Editing::new(&raster).map_err(|error| error.to_string())?;
        let saving = editing.saving().map_err(|error| error.to_string())?;
        Ok((editing, saving))
    };
    let (editing, saving, outcome) = match start() {
        Ok((editing, saving)) => {
            let known = Known::of(&editing);
            let editing = (Box::new(editing), known);
            (Some(editing), Some(saving), Ok(Outcome::Nothing))
        }
        Err(message) => (None, None, Err(message)),
    };
    Done {
        editing,
        saving,
        outcome,
        opened: None,
        was_closed: false,
    }
}

fn take(mut editing: Box<Editing>, step: Step, place: &Place, shared: &Shared) -> Done {
    // What brings the edits back to how they were, if they cannot be shown.
    let back = match step {
        Step::Change(_) | Step::Describe(..) | Step::Redo => Some(Step::Undo),
        Step::Undo => Some(Step::Redo),
        Step::Begin | Step::Save { .. } | Step::SaveAs { .. } => None,
    };
    // Whether the edits go to a new file, if they are saved.
    let saves_anew = step.saves().then_some(matches!(step, Step::SaveAs { .. }));
    let mut was_closed = false;
    // An edit that fails leaves everything as it was, also when it panics: it is added at the very end.
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let mut work = Work {
            editing: &mut editing,
            place,
            shared,
            was_closed: &mut was_closed,
        };
        work.take(step)
    }));
    let mut outcome = outcome.unwrap_or_else(|_| Err("This stopped unexpectedly".into()));
    if let (Err(problem), Some(is_new)) = (&mut outcome, saves_anew) {
        *problem += match is_new || editing.has_changed_outside() {
            true => ". The edits are still there.",
            false => ". The edits are still there. \"Save as\" writes them to another file.",
        };
    }
    let mut opened = None;
    if let Ok(Outcome::Changed(_) | Outcome::Saved(_)) = outcome {
        match show(&editing, place) {
            Ok(shown) => opened = Some(shown),
            Err(problem) => {
                match back {
                    Some(Step::Undo) => editing.undo(),
                    Some(_) => editing.redo(),
                    None => false,
                };
                outcome = Err(problem);
            }
        }
    }
    let saving = match opened {
        Some(_) => editing.saving().ok(),
        None => None,
    };
    let known = Known::of(&editing);
    Done {
        editing: Some((editing, known)),
        saving,
        outcome,
        opened,
        was_closed,
    }
}

/// Opens the layer as it is with its edits.
fn show(editing: &Editing, place: &Place) -> Result<Opened, String> {
    let view = match editing.is_in_file() {
        true => None,
        false => Some(editing.view().map_err(|error| error.to_string())?),
    };
    let file = place.file.with_edits(view);
    jobs::open(&file, place.map.as_ref(), place.style.as_ref())
}

struct Work<'a> {
    editing: &'a mut Editing,
    place: &'a Place,
    shared: &'a Shared,
    was_closed: &'a mut bool,
}

impl Work<'_> {
    fn take(&mut self, step: Step) -> Result<Outcome, String> {
        let outcome = match step {
            Step::Begin => Ok(Outcome::Nothing),
            Step::Change(edit) => self.change(&edit),
            Step::Describe(description, change_pixels) => {
                self.describe(*description, change_pixels)
            }
            Step::Undo => Ok(match self.editing.undo() {
                true => Outcome::Changed("The last edit is taken back.".into()),
                false => Outcome::Nothing,
            }),
            Step::Redo => Ok(match self.editing.redo() {
                true => Outcome::Changed("The edit is made again.".into()),
                false => Outcome::Nothing,
            }),
            Step::Save { keep_old } => self.save(keep_old),
            Step::SaveAs { ask, layers } => return self.save_as(ask, &layers),
        };
        match outcome {
            Err(error) if error.is_cancelled() => Ok(Outcome::Nothing),
            outcome => outcome.map_err(|error| error.to_string()),
        }
    }

    fn change(&mut self, edit: &Edit) -> geotiffy_core::Result<Outcome> {
        let edited = (self.editing).edit(edit, &mut |done| self.shared.progress.report(done))?;
        Ok(Outcome::Changed(match edited.is_different {
            true => changed_text(edit, &edited),
            false => "The pixels were like that already, so nothing has changed.".into(),
        }))
    }

    fn describe(
        &mut self,
        description: Description,
        change_pixels: bool,
    ) -> geotiffy_core::Result<Outcome> {
        let progress = &self.shared.progress;
        let is_different = (self.editing).describe(description, change_pixels, &mut |done| {
            progress.report(done)
        })?;
        Ok(match is_different {
            true => Outcome::Changed("The file says this from now on.".into()),
            false => Outcome::Nothing,
        })
    }

    fn save(&mut self, keep_old: bool) -> geotiffy_core::Result<Outcome> {
        let copy = self
            .editing
            .prepare_save(&mut |done| self.shared.progress.report(done))?;
        // Windows does not replace a file that is open. Elsewhere, what still reads the old one would go on with the new one.
        self.shared.is_waiting.store(true, Ordering::Relaxed);
        let gate = self.place.file.gate();
        let Some(_shut) = gate.shut(|| self.shared.progress.is_stopping()) else {
            return Ok(Outcome::Nothing);
        };
        *self.was_closed = true;
        for layer in &self.place.layers {
            // If one is still open, that shows when the file is replaced.
            self.place.closer.close(*layer, Duration::from_secs(10));
        }
        let old = self.editing.finish_save(copy, keep_old)?;
        let file = self.place.file.path().display();
        Ok(Outcome::Saved(match old {
            Some(old) => format!("Saved {file}. The old file is {} now.", old.display()),
            None => format!("Saved {file}."),
        }))
    }

    fn save_as(&mut self, ask: Ask, layers: &[(String, PathBuf)]) -> Result<Outcome, String> {
        let chosen = ask()?;
        self.shared.is_asking.store(false, Ordering::Relaxed);
        let Some(chosen) = chosen.filter(|_| !self.shared.progress.is_stopping()) else {
            return Ok(Outcome::Nothing);
        };
        let (file, overwrite) = tif_name(chosen);
        if let Some(problem) = crate::app::making::is_shown(&file, layers) {
            return Err(problem);
        }
        let outcome = (self.editing).save_as(&file, overwrite, &mut |done| {
            self.shared.progress.report(done)
        });
        match outcome {
            Ok(()) => Ok(Outcome::SavedAs(file)),
            Err(error) if error.is_cancelled() => Ok(Outcome::Nothing),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// What the user is told about pixels that have been changed.
pub fn changed_text(edit: &Edit, edited: &Edited) -> String {
    let count = match edited.pixels {
        1 => "1 pixel".to_owned(),
        count => format!("{count} pixels"),
    };
    let list = |values: &[f64]| {
        // One for each band, unless all are the same.
        let are_same = values.windows(2).all(|pair| pair[0] == pair[1]);
        let values = if are_same { &values[..1] } else { values };
        let values: Vec<String> = values.iter().copied().map(number_text).collect();
        values.join(", ")
    };
    let mut text = match &edit.change {
        Change::Values(_) => format!("{count} set to {}.", list(&edited.values)),
        Change::NoData => format!("{count} without data now."),
        Change::Fill { .. } => match edited.pixels - edited.out_of_reach {
            1 => "1 pixel filled.".to_owned(),
            filled => format!("{filled} pixels filled."),
        },
        Change::Add(values) => format!("{count} with {} added.", list(values)),
        Change::Multiply(values) => format!("{count} multiplied by {}.", list(values)),
        Change::Smooth { .. } => format!("{count} smoothed."),
    };
    if edited.out_of_reach > 0 {
        text += &format!(
            " {} had no data near enough, and stay as they were.",
            edited.out_of_reach
        );
    }
    if edited.cut_off > 0 {
        text += &format!(
            " {} values did not fit in the file and were cut off at its limits.",
            edited.cut_off
        );
    }
    if let Change::Values(asked) = &edit.change
        && !edited.values.is_empty()
    {
        let asked = match &asked[..] {
            [one] => vec![*one; edited.values.len()],
            several => several.to_vec(),
        };
        if list(&asked) != list(&edited.values) {
            text += &format!(" The file cannot hold {} exactly.", list(&asked));
        }
    }
    match edited.marking {
        Some(NewMarking::Nodata(value)) => {
            text += &format!(
                " The file marks them with {}, which no pixel had.",
                number_text(value)
            );
        }
        Some(NewMarking::Mask) => text += " The file has a mask for them from now on.",
        None => {}
    }
    text
}

#[cfg(test)]
mod tests {
    use geotiffy_core::Spot;

    use super::*;

    #[test]
    fn the_user_is_told_what_became_of_a_value() {
        let reported = |asked: Change, values: &[f64], marking, (cut_off, out_of_reach)| {
            let edit = Edit {
                spot: Spot::Everywhere,
                bands: Vec::new(),
                change: asked,
            };
            let edited = Edited {
                pixels: 1200,
                is_different: true,
                values: values.to_vec(),
                marking,
                cut_off,
                out_of_reach,
            };
            changed_text(&edit, &edited)
        };
        let text =
            |asked: Change, values: &[f64], marking| reported(asked, values, marking, (0, 0));
        let value = |value| Change::Values(vec![value]);
        assert_eq!(text(value(5.0), &[5.0, 5.0], None), "1200 pixels set to 5.");
        assert_eq!(
            text(value(5.4), &[5.0], None),
            "1200 pixels set to 5. The file cannot hold 5.4 exactly."
        );
        assert_eq!(
            text(Change::Values(vec![1.0, 2.0]), &[1.0, 2.0], None),
            "1200 pixels set to 1, 2."
        );
        assert_eq!(
            text(Change::NoData, &[], Some(NewMarking::Nodata(-9999.0))),
            "1200 pixels without data now. The file marks them with -9999, which no pixel had."
        );
        assert!(text(Change::NoData, &[], Some(NewMarking::Mask)).contains("has a mask"));
        let fill = Change::Fill {
            distance: None,
            only_gaps: true,
            smoothing: None,
        };
        assert_eq!(
            reported(fill, &[], None, (0, 200)),
            "1000 pixels filled. 200 had no data near enough, and stay as they were."
        );
        assert_eq!(
            reported(Change::Add(vec![-2.5]), &[], None, (30, 0)),
            "1200 pixels with -2.5 added. 30 values did not fit in the file and were cut off at its limits."
        );
        assert_eq!(
            text(Change::Multiply(vec![2.0]), &[], None),
            "1200 pixels multiplied by 2."
        );
        assert_eq!(
            text(Change::Smooth { radius: 3 }, &[], None),
            "1200 pixels smoothed."
        );
    }
}
