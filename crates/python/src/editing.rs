//! Edits with undo. The Python code in `_editing.py` gives them their shape.

use std::path::PathBuf;

use geotiffy_core::{Change, Crs, Cut, Description, Edit, NewMarking, Shape, Spot};
use pyo3::prelude::*;

use crate::crs::read;
use crate::raster::{Corners, Opened, Raster, Source, area_of};
use crate::{Open, failed, job};

type Progress = Option<Py<PyAny>>;

/// Each with its x and y.
type Line = Vec<(f64, f64)>;

/// The edits to a file, until they are given up.
#[pyclass(frozen, module = "geotiffy._engine")]
pub struct Editing {
    open: Open<geotiffy_core::Editing>,
}

/// The edited file, complete and checked, beside the old one.
#[pyclass(frozen, module = "geotiffy._engine")]
pub struct SavedCopy {
    open: Open<geotiffy_core::SavedCopy>,
}

/// Which pixels and bands to change. Without a place, all pixels.
#[derive(FromPyObject)]
#[pyo3(from_item_all)]
pub struct Place {
    polygons: Option<PathBuf>,
    area: Option<Corners>,
    outline: Option<Line>,
    line: Option<Line>,
    /// The radius of the brush that follows the line, in pixels.
    brush: f64,
    pixel: Option<(usize, usize)>,
    /// That of the area, the outline or the line.
    crs: Option<String>,
    /// Empty for all but the one that says how opaque pixels are.
    bands: Vec<usize>,
}

impl Place {
    fn spot(&self) -> PyResult<Spot> {
        let crs = || read(self.crs.clone());
        let cut = |shape: Shape, crs: Option<Crs>| Spot::Inside(Cut { shape, crs });
        Ok(if let Some(file) = &self.polygons {
            Spot::Inside(Cut::load(file).map_err(failed)?)
        } else if let Some(corners) = self.area {
            cut(Shape::Area(area_of(corners)), crs()?)
        } else if let Some(corners) = &self.outline {
            cut(Shape::Polygons(vec![vec![corners.clone()]]), crs()?)
        } else if let Some(line) = &self.line {
            Spot::Stroke {
                line: line.clone(),
                crs: crs()?,
                radius: self.brush,
            }
        } else if let Some((column, row)) = self.pixel {
            Spot::Pixel { column, row }
        } else {
            Spot::Everywhere
        })
    }
}

/// What an edit did.
#[derive(IntoPyObject)]
pub struct Edited {
    pixels: u64,
    is_different: bool,
    values: Vec<f64>,
    cut_off: u64,
    out_of_reach: u64,
    new_nodata: Option<f64>,
    has_new_mask: bool,
}

/// What a file is to say about itself. What is `None` stays as it is.
#[derive(FromPyObject)]
#[pyo3(from_item_all)]
pub struct Said {
    crs: Option<String>,
    /// `Some(None)` for a file without one.
    nodata: Option<(Option<f64>,)>,
    /// For each band, as the others.
    names: Vec<Option<String>>,
    units: Vec<Option<String>>,
    scales: Vec<Option<f64>>,
    offsets: Vec<Option<f64>>,
    /// Entries without a text are taken away.
    metadata: Vec<(String, Option<String>)>,
}

impl Said {
    fn apply(self, to: &mut Description) -> PyResult<()> {
        if let Some(crs) = read(self.crs)? {
            to.crs = Some(crs);
        }
        if let Some((nodata,)) = self.nodata {
            to.nodata = nodata;
        }
        fn each<T, B>(new: Vec<Option<T>>, bands: &mut [B], set: impl Fn(&mut B, T)) {
            for (new, band) in new.into_iter().zip(bands) {
                if let Some(new) = new {
                    set(band, new);
                }
            }
        }
        each(self.names, &mut to.bands, |band, name| band.name = name);
        each(self.units, &mut to.bands, |band, unit| band.unit = unit);
        each(self.scales, &mut to.bands, |band, scale| band.scale = scale);
        each(self.offsets, &mut to.bands, |band, offset| {
            band.offset = offset;
        });
        for (name, text) in &self.metadata {
            to.set_metadata(name, text.as_deref()).map_err(failed)?;
        }
        Ok(())
    }
}

#[pymethods]
impl Editing {
    #[new]
    fn start(py: Python, raster: &Raster) -> PyResult<Self> {
        let editing = raster
            .open
            .with(py, |open| geotiffy_core::Editing::new(&open.raster))?;
        Ok(Editing {
            open: Open::new(editing.map_err(failed)?),
        })
    }

    /// Without values, the pixels lose their data.
    fn set(
        &self,
        py: Python,
        place: Place,
        values: Option<Vec<f64>>,
        progress: Progress,
    ) -> PyResult<Edited> {
        let change = values.map_or(Change::NoData, Change::Values);
        self.edit(py, &place, change, progress)
    }

    fn fill(
        &self,
        py: Python,
        place: Place,
        distance: Option<usize>,
        only_gaps: bool,
        smoothing: Option<usize>,
        progress: Progress,
    ) -> PyResult<Edited> {
        let change = Change::Fill {
            distance,
            only_gaps,
            smoothing,
        };
        self.edit(py, &place, change, progress)
    }

    fn add(
        &self,
        py: Python,
        place: Place,
        values: Vec<f64>,
        progress: Progress,
    ) -> PyResult<Edited> {
        self.edit(py, &place, Change::Add(values), progress)
    }

    fn multiply(
        &self,
        py: Python,
        place: Place,
        factors: Vec<f64>,
        progress: Progress,
    ) -> PyResult<Edited> {
        self.edit(py, &place, Change::Multiply(factors), progress)
    }

    fn smooth(
        &self,
        py: Python,
        place: Place,
        radius: usize,
        progress: Progress,
    ) -> PyResult<Edited> {
        self.edit(py, &place, Change::Smooth { radius }, progress)
    }

    /// Returns whether anything is different.
    fn describe(
        &self,
        py: Python,
        said: Said,
        replaces_nodata: bool,
        progress: Progress,
    ) -> PyResult<bool> {
        self.open.with(py, |editing| {
            let mut description = editing.description().clone();
            said.apply(&mut description)?;
            job::run(progress, |on_progress| {
                editing.describe(description, replaces_nodata, on_progress)
            })
        })?
    }

    fn undo(&self, py: Python) -> PyResult<bool> {
        self.open.with(py, geotiffy_core::Editing::undo)
    }

    fn redo(&self, py: Python) -> PyResult<bool> {
        self.open.with(py, geotiffy_core::Editing::redo)
    }

    /// Whether there is something to undo, to redo, and to save.
    fn state(&self, py: Python) -> PyResult<(bool, bool, bool)> {
        self.open.with(py, |editing| {
            (
                editing.can_undo(),
                editing.can_redo(),
                editing.has_unsaved(),
            )
        })
    }

    /// The raster with its edits. It has to be closed before they are saved.
    fn view(&self, py: Python) -> PyResult<Raster> {
        (self.open).with(py, |editing| {
            Raster::of_edits(editing.view().map_err(failed)?).map_err(failed)
        })?
    }

    /// Whether saving loses detail, and whether it makes the file one that is not cloud-optimized any more.
    fn losses(&self, py: Python) -> PyResult<(bool, bool)> {
        let saving = (self.open.with(py, |editing| editing.saving())?).map_err(failed)?;
        Ok((saving.is_lossy, saving.loses_layout))
    }

    fn prepare_save(&self, py: Python, progress: Progress) -> PyResult<SavedCopy> {
        let copy = self.open.with(py, |editing| {
            job::run(progress, |on_progress| editing.prepare_save(on_progress))
        })??;
        Ok(SavedCopy {
            open: Open::new(copy),
        })
    }

    /// Lets the copy take the place of the file, and returns where the old one is kept. `raster` shows the file. Windows does not
    /// replace a file that is open, so it is closed for that moment.
    fn finish_save(
        &self,
        py: Python,
        copy: &SavedCopy,
        raster: &Raster,
        keeps_old: bool,
    ) -> PyResult<Option<PathBuf>> {
        let copy = copy.open.take(py)?;
        raster.open.reach(py, |slot| {
            let path = (slot.take()).map(|open| open.raster.info().path.clone());
            let saved = Python::attach(|py| {
                (self.open).with(py, |editing| editing.finish_save(copy, keeps_old))
            });
            let saved = saved.and_then(|saved| saved.map_err(failed));
            match path.map(|path| Opened::open(Source::File(path))) {
                None => Some(saved),
                Some(Ok(opened)) => {
                    *slot = Some(opened);
                    Some(saved)
                }
                // What went wrong first is what to tell.
                Some(Err(error)) => Some(saved.and_then(|_| Err(failed(error)))),
            }
        })?
    }

    fn save_as(
        &self,
        py: Python,
        result: PathBuf,
        overwrite: bool,
        progress: Progress,
    ) -> PyResult<()> {
        self.open.with(py, |editing| {
            job::run(progress, |on_progress| {
                editing.save_as(&result, overwrite, on_progress)
            })
        })?
    }

    /// Gives up what is not saved, and deletes the temporary files.
    fn close(&self, py: Python) -> PyResult<()> {
        self.open.close(py)
    }
}

impl Editing {
    fn edit(
        &self,
        py: Python,
        place: &Place,
        change: Change,
        progress: Progress,
    ) -> PyResult<Edited> {
        let edited = self.open.with(py, |editing| {
            let edit = Edit {
                spot: place.spot()?,
                bands: place.bands.clone(),
                change,
            };
            job::run(progress, |on_progress| editing.edit(&edit, on_progress))
        })??;
        Ok(Edited {
            pixels: edited.pixels,
            is_different: edited.is_different,
            values: edited.values,
            cut_off: edited.cut_off,
            out_of_reach: edited.out_of_reach,
            new_nodata: match edited.marking {
                Some(NewMarking::Nodata(value)) => Some(value),
                _ => None,
            },
            has_new_mask: edited.marking == Some(NewMarking::Mask),
        })
    }
}
