//! Changing a raster step by step, and taking the steps back. The file itself is only written when the result is saved.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;
use std::{fs, iter};

use tempfile::TempDir;

use crate::convert::touched;
use crate::crs::{Conversion, Crs};
use crate::cut::{Cut, Fill, Shape};
use crate::description::{Description, control_points, same_nodata};
use crate::error::{Error, Result};
use crate::gaps::{FARTHEST, Gaps, USUAL_REACH};
use crate::identify::shortest;
use crate::job::{OnProgress, report};
use crate::new_file::{COMPANIONS, with_suffix};
use crate::numbers::Numbers;
use crate::overlay::{EditedView, Shown};
use crate::parts::Parts;
use crate::pieces::{Changed, Layer, Pieces, Reader, with_layer};
use crate::placed::Affine;
use crate::raster::{Raster, Window};
use crate::repaint::{Repaint, Rule, is_missing};
use crate::retouch::{Band, Chosen, Counts, How, Retouch};
use crate::saving::is_jpeg;
use crate::smooth::check_smoothing;

/// The part of an edit that is looking for a value that no pixel has, when it has to.
const LOOKING: f64 = 0.4;

/// Which pixels an edit changes.
#[derive(Debug, Clone, PartialEq)]
pub enum Spot {
    /// Counted from 0, from the top left corner.
    Pixel {
        column: usize,
        row: usize,
    },
    /// Those whose middle lies in a polygon, or that touch an area.
    Inside(Cut),
    /// Those whose middle lies at most `radius` pixels from a line, as a brush paints them. The line is in the coordinates of
    /// `crs`, or of the file when that is `None`; a file without a position has its rows go down from 0. A line of one point is
    /// a circle.
    Stroke {
        line: Vec<(f64, f64)>,
        crs: Option<Crs>,
        radius: f64,
    },
    Everywhere,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// What the pixels are to mean, as a click on the map shows it: the scale and offset of the band are applied. One value
    /// for all the bands, or one for each.
    Values(Vec<f64>),
    NoData,
    /// Values from the data around: the mean of the nearest in each quarter around a pixel, the nearer counting more. Classes
    /// take the nearest value. `distance` is how far away that data may lie, in pixels: when it is not given, far enough to
    /// reach the middle of the pixels, or 100 for gaps. `only_gaps` leaves the pixels with data as they are. With
    /// [`Spot::Everywhere`] only gaps can be filled. `smoothing` evens out the seams where one nearest pixel gives way to the
    /// next: the filled pixels, and no others, are smoothed within that radius as [`Change::Smooth`] does.
    Fill {
        distance: Option<usize>,
        only_gaps: bool,
        smoothing: Option<usize>,
    },
    /// Added to what the pixels mean, as a click shows it. One value for all the bands, or one for each. Pixels without data
    /// stay so, and values that the file cannot hold are cut off.
    Add(Vec<f64>),
    /// Multiplies what the pixels mean, as [`Change::Add`] adds to it.
    Multiply(Vec<f64>),
    /// The mean of the pixels with data at most `radius` columns and rows away, the nearer counting more, as a bell curve whose
    /// standard deviation is half the radius. Pixels without data stay so. From 1 to [`SMOOTHEST`](crate::SMOOTHEST).
    Smooth {
        radius: usize,
    },
}

/// A change to pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub spot: Spot,
    /// Counted from 1. Empty for all but the one that says how opaque pixels are.
    pub bands: Vec<usize>,
    pub change: Change,
}

/// What an edit did.
#[derive(Debug, Clone, PartialEq)]
pub struct Edited {
    /// The pixels that were asked for. Some may have had the new value before. For a fill, those that were to be filled.
    pub pixels: u64,
    /// Whether anything is different now. If not, there is nothing to undo.
    pub is_different: bool,
    /// What the pixels mean now, for each band. Rounding can make it differ from what was asked for. Empty for no data.
    pub values: Vec<f64>,
    /// How the file says from now on which pixels hold no data, when it could not before.
    pub marking: Option<NewMarking>,
    /// Values worked out that the file could not hold, which became the lowest or highest that it can.
    pub cut_off: u64,
    /// Pixels to be filled that had no data near enough, which stay as they were.
    pub out_of_reach: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NewMarking {
    /// The nodata value, which no pixel had.
    Nodata(f64),
    /// A mask, since every value is in use or the file does not keep values as they are.
    Mask,
}

/// The edits to one file, until they are given up.
pub struct Editing {
    pub(crate) folder: Arc<TempDir>,
    pub(crate) path: PathBuf,
    /// What ties temporary overviews to the file.
    pub(crate) tie: Option<PathBuf>,
    pub(crate) stamp: Stamp,
    pub(crate) pieces: Pieces,
    pub(crate) has_classes: bool,
    /// What the file said when editing began.
    first: About,
    steps: Vec<Step>,
    /// How many of the steps count. The others were undone.
    at: usize,
    /// What the file holds, where that differs from how it was when editing began.
    pub(crate) in_file: Held,
    /// The pixels of then, where saving has replaced them.
    pub(crate) originals: Changed,
    /// The number of the next files with pieces.
    pub(crate) next: usize,
}

/// What the raster says about itself.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct About {
    pub(crate) description: Description,
    pub(crate) has_mask: bool,
}

struct Step {
    changed: Changed,
    about: About,
}

#[derive(Debug, Clone)]
pub(crate) struct Held {
    pub(crate) changed: Changed,
    pub(crate) about: About,
}

/// The sizes of a file and of those that belong to it, and when they were changed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stamp(Vec<Option<(u64, Option<SystemTime>)>>);

impl Stamp {
    pub(crate) fn of(path: &Path) -> Self {
        // Other programs write what they measure into `.aux.xml` as soon as they open a file. No pixels are read from that, and
        // what it says about the file is in the description, which is written again.
        let companions = (COMPANIONS.iter())
            .filter(|suffix| **suffix != ".aux.xml")
            .map(|suffix| with_suffix(path, suffix));
        let stamps = iter::once(path.to_owned()).chain(companions).map(|file| {
            let about = fs::metadata(file).ok()?;
            Some((about.len(), about.modified().ok()))
        });
        Stamp(stamps.collect())
    }
}

impl Editing {
    /// Starts to edit the file that `raster` shows. The raster itself stays as it is.
    pub fn new(raster: &Raster) -> Result<Self> {
        let path = raster.info().path.display();
        Editing::start(raster).map_err(|error| error.context(format_args!("cannot edit {path}")))
    }

    fn start(raster: &Raster) -> Result<Self> {
        let info = raster.info();
        let mut nodata = info.bands.iter().filter_map(|band| band.nodata);
        if let Some(first) = nodata.next()
            && let Some(other) = nodata.find(|it| !same_nodata(Some(*it), Some(first)))
        {
            return Err(Error::new(format!(
                "its bands mark pixels without data with different values, {first} and {other}, and a GeoTIFF file can hold one for \
                 all. Export a copy first"
            )));
        }
        let stamp = Stamp::of(&info.path);
        if stamp.0[0].as_ref().map(|about| about.0) != Some(info.file_size) {
            return Err(has_changed());
        }
        let folder = tempfile::Builder::new()
            .prefix("geotiffy-edits-")
            .tempdir()
            .map_err(|error| Error::new(format!("cannot write temporary files: {error}")))?;
        let first = About {
            description: Description::of(raster)?,
            has_mask: info.has_mask,
        };
        Ok(Editing {
            folder: Arc::new(folder),
            path: info.path.clone(),
            tie: raster.tie().map(Path::to_owned),
            stamp,
            pieces: Pieces::of(raster)?,
            has_classes: info.bands.iter().any(|band| band.palette.is_some())
                || raster.seems_classified(),
            in_file: Held {
                changed: Changed::new(),
                about: first.clone(),
            },
            first,
            steps: Vec::new(),
            at: 0,
            originals: Changed::new(),
            next: 0,
        })
    }

    /// What the file would say about itself if it were saved now.
    pub fn description(&self) -> &Description {
        &self.about().description
    }

    pub fn can_undo(&self) -> bool {
        self.at > 0
    }

    pub fn can_redo(&self) -> bool {
        self.at < self.steps.len()
    }

    /// Takes the last edit back. Returns whether there was one.
    pub fn undo(&mut self) -> bool {
        let can = self.can_undo();
        self.at -= usize::from(can);
        can
    }

    /// Makes the last edit again that was taken back. Returns whether there was one.
    pub fn redo(&mut self) -> bool {
        let can = self.can_redo();
        self.at += usize::from(can);
        can
    }

    /// Whether saving would change the file.
    pub fn has_unsaved(&self) -> bool {
        let (now, held) = (self.changed(), &self.in_file.changed);
        self.in_file.about != *self.about()
            || (now.keys().chain(held.keys()))
                .any(|place| place.level == 0 && now.get(place) != held.get(place))
    }

    /// Whether the file on the disk and its overviews show all this by themselves, so that no [`view`](Self::view) is needed.
    /// After saving that can still be false: overviews in a temporary file are not saved.
    pub fn is_in_file(&self) -> bool {
        self.in_file.about == *self.about() && self.over_file().is_empty()
    }

    /// The raster with its edits, for showing it and for working with it before it is saved.
    pub fn view(&self) -> Result<EditedView> {
        (self.show()).map_err(|error| error.context("cannot show the edits"))
    }

    fn show(&self) -> Result<EditedView> {
        let file = self.open()?;
        let about = self.about();
        Shown {
            masks_overviews: about.has_mask && self.masks_overviews(&file)?,
            source: self.tie.as_deref().unwrap_or(&self.path),
            pieces: &self.pieces,
            changed: &self.over_file(),
            now: &about.description,
            own: &Description::of(&file)?,
            has_mask: about.has_mask,
            file: &file,
        }
        .write(&self.folder)
    }

    /// Changes pixels. When it fails or is stopped, everything is as it was.
    pub fn edit(&mut self, edit: &Edit, on_progress: OnProgress) -> Result<Edited> {
        self.check_is_same()?;
        let reader = Reader::new(self.open()?, &self.pieces, self.over_file());
        let (window, chosen) = self.spot(&edit.spot, &reader.file)?;
        let bands = self.bands(&reader.file, &edit.bands)?;
        if let Some(retouch) = self.retouch(edit, window, &reader.file, &bands)? {
            let (edited, changed, about) =
                self.retouch_pixels(&retouch, reader, window, chosen.as_ref(), on_progress)?;
            if edited.is_different {
                self.add(changed, about);
            }
            return Ok(edited);
        }
        let mut about = self.about().clone();
        let (mut values, mut marking, mut start) = (Vec::new(), None, 0.0);

        // For each layer that changes, the value that its pixels get.
        let mut layers: Vec<(Layer, f64)> = Vec::new();
        match &edit.change {
            Change::Values(wanted) => {
                if ![1, bands.len()].contains(&wanted.len()) {
                    return Err(Error::new(format!(
                        "{} values are given for {} bands",
                        wanted.len(),
                        bands.len()
                    )));
                }
                for (index, &band) in bands.iter().enumerate() {
                    let wanted = wanted[index.min(wanted.len() - 1)];
                    let (stored, meant) = self.stored(&reader.file, &about, band, wanted)?;
                    layers.push((Layer::Band(band), stored));
                    values.push(meant);
                }
                // A pixel that gets a value is one that can be seen.
                if let Some(band) = reader.file.hiding_band()
                    && !bands.contains(&band)
                {
                    layers.push((Layer::Band(band), reader.file.opaque()));
                }
                if about.has_mask {
                    layers.push((Layer::Mask, 255.0));
                }
            }
            Change::Fill { .. } | Change::Add(_) | Change::Multiply(_) | Change::Smooth { .. } => {
                unreachable!("retouched above")
            }
            Change::NoData => {
                let in_all_bands = |what: &str| match bands == reader.file.colours() {
                    true => Ok(()),
                    false => Err(Error::new(format!(
                        "{what} hides a pixel in all bands, so it cannot lose its data in some of them"
                    ))),
                };
                let in_bands = |nodata| bands.iter().map(move |&band| (Layer::Band(band), nodata));
                if let Some(nodata) = about.description.nodata {
                    layers.extend(in_bands(nodata));
                } else if let Some(band) = reader.file.hiding_band() {
                    in_all_bands("its opacity")?;
                    layers.push((Layer::Band(band), 0.0));
                } else if about.has_mask {
                    in_all_bands("its mask")?;
                    layers.push((Layer::Mask, 0.0));
                } else {
                    start = LOOKING;
                    // JPEG does not keep a value as it is, so none can stand for no data.
                    let nodata = match is_jpeg(&reader.file) {
                        true => None,
                        false => self.unused(&reader, &mut |part| on_progress(part * LOOKING))?,
                    };
                    if let Some(nodata) = nodata {
                        about.description.nodata = Some(nodata);
                        marking = Some(NewMarking::Nodata(nodata));
                        layers.extend(in_bands(nodata));
                    } else {
                        in_all_bands("a mask, which is needed since no value is free,")?;
                        about.has_mask = true;
                        marking = Some(NewMarking::Mask);
                        layers.push((Layer::Mask, 0.0));
                    }
                }
            }
        }

        let mut pixels = 0;
        let changed = Repaint {
            editing: self,
            about: &about,
            masks_overviews: self.masks_overviews(&reader.file)?,
            rule: Rule::Set {
                chosen: chosen.as_ref(),
                values: &layers,
                pixels: &mut pixels,
            },
        }
        .run(reader, window, &mut |part| {
            on_progress(start + part * (1.0 - start))
        })?;
        if pixels == 0 {
            return Err(Error::new("no pixel has its middle inside the outline"));
        }
        let is_different = !changed.is_empty() || about != *self.about();
        if is_different {
            self.add(changed, about);
        }
        Ok(Edited {
            pixels,
            is_different,
            values,
            marking,
            cut_off: 0,
            out_of_reach: 0,
        })
    }

    /// How the pixels get new values from their old ones, or `None` when they are simply set.
    fn retouch(
        &self,
        edit: &Edit,
        window: Window,
        file: &Raster,
        bands: &[usize],
    ) -> Result<Option<Retouch>> {
        let mut amounts = &[0.0][..];
        let how = match &edit.change {
            Change::Values(_) | Change::NoData => return Ok(None),
            &Change::Fill {
                distance,
                only_gaps,
                smoothing,
            } => {
                if let Some(radius) = smoothing {
                    check_smoothing(radius, self.has_classes)?;
                }
                let only_gaps = only_gaps || edit.spot == Spot::Everywhere;
                let reach = match distance {
                    Some(distance) if (1..=FARTHEST).contains(&distance) => distance,
                    Some(_) => {
                        return Err(Error::new(format!(
                            "the distance goes from 1 to {FARTHEST} pixels"
                        )));
                    }
                    None if only_gaps => USUAL_REACH,
                    // Far enough from the edge of the window to its middle.
                    None => (window.width.min(window.height) / 2 + 2).min(FARTHEST),
                };
                let gaps = Gaps {
                    reach,
                    mixes: !self.has_classes,
                    smoothing: smoothing.unwrap_or(0),
                };
                How::Fill { gaps, only_gaps }
            }
            Change::Add(values) | Change::Multiply(values) => {
                if ![1, bands.len()].contains(&values.len()) {
                    return Err(Error::new(format!(
                        "{} values are given for {} bands",
                        values.len(),
                        bands.len()
                    )));
                }
                if let Some(value) = values.iter().find(|value| !value.is_finite()) {
                    return Err(Error::new(format!(
                        "{value} is not a number to compute with"
                    )));
                }
                amounts = values;
                match edit.change {
                    Change::Add(_) => How::Add,
                    _ => How::Multiply,
                }
            }
            &Change::Smooth { radius } => {
                check_smoothing(radius, self.has_classes)?;
                How::Smooth { radius }
            }
        };
        let description = &self.about().description;
        let mut changed = Vec::new();
        for (index, &band) in bands.iter().enumerate() {
            if Some(band) == file.hiding_band() {
                return Err(Error::new(format!(
                    "band {band} says how opaque pixels are, so it can only be given a value"
                )));
            }
            let numbers = self.pieces.numbers(Layer::Band(band))?;
            let mut highest = numbers.limits().1;
            if let Some(bits) = file.bits(band)? {
                if !numbers.is_whole() {
                    return Err(Error::new(format!(
                        "band {band} holds fractions of {bits} bits, which cannot be changed"
                    )));
                }
                highest = highest.min(f64::from(bits).exp2() - 1.0);
            }
            let said = &description.bands[band - 1];
            changed.push(Band {
                band,
                numbers,
                highest,
                scale: said.scale,
                offset: said.offset,
                amount: amounts[index.min(amounts.len() - 1)],
            });
        }
        Ok(Some(Retouch {
            how,
            bands: changed,
            nodata: description.nodata,
        }))
    }

    /// Returns what changed and what the file then says about itself, too.
    fn retouch_pixels(
        &self,
        retouch: &Retouch,
        reader: Reader,
        window: Window,
        chosen: Option<&Chosen>,
        on_progress: OnProgress,
    ) -> Result<(Edited, Changed, About)> {
        let about = self.about().clone();
        let mut hiding = Vec::new();
        if let Some(band) = reader.file.hiding_band() {
            hiding.push((Layer::Band(band), reader.file.opaque()));
        }
        if about.has_mask {
            hiding.push((Layer::Mask, 255.0));
        }
        let (mut pixels, mut counts) = (0, Counts::default());
        let changed = Repaint {
            editing: self,
            about: &about,
            masks_overviews: self.masks_overviews(&reader.file)?,
            rule: Rule::Retouch {
                chosen,
                retouch,
                hiding: &hiding,
                pixels: &mut pixels,
                counts: &mut counts,
            },
        }
        .run(reader, window, on_progress)?;
        if pixels == 0 {
            return Err(Error::new("no pixel has its middle inside the outline"));
        }
        if counts.reached == 0 {
            return Err(Error::new(match retouch.how {
                How::Fill { .. } if counts.targets == 0 => "the pixels have no gaps to fill",
                How::Fill { .. } => "no data lies near enough to the pixels to fill them",
                _ => "the pixels hold no data",
            }));
        }
        let edited = Edited {
            pixels: match retouch.how {
                How::Fill { .. } => counts.targets,
                _ => pixels,
            },
            is_different: !changed.is_empty(),
            values: Vec::new(),
            marking: None,
            cut_off: counts.cut_off,
            out_of_reach: counts.out_of_reach,
        };
        Ok((edited, changed, about))
    }

    /// Changes what the file says about itself. With `change_pixels`, those that have the old nodata value get the new one.
    /// Without it, they count as data from now on. Returns whether anything is different.
    pub fn describe(
        &mut self,
        description: Description,
        change_pixels: bool,
        on_progress: OnProgress,
    ) -> Result<bool> {
        self.check_is_same()?;
        let now = self.about().clone();
        description.check(&now.description, &self.pieces.numbers)?;
        if description == now.description {
            return Ok(false);
        }
        let file = self.open()?;
        if description.crs != now.description.crs && control_points(&file) > 0 {
            return Err(Error::new(
                "points on the ground say where it lies, and their coordinate system cannot be changed",
            ));
        }
        let (old, new) = (now.description.nodata, description.nodata);
        let about = About {
            description,
            has_mask: now.has_mask,
        };
        let mut changed = Changed::new();
        if let (true, Some(from), Some(to)) = (change_pixels, old, new)
            && !same_nodata(old, new)
        {
            changed = Repaint {
                editing: self,
                about: &about,
                masks_overviews: self.masks_overviews(&file)?,
                rule: Rule::Replace { from, to },
            }
            .run(
                Reader::new(file, &self.pieces, self.over_file()),
                whole(self.pieces.levels[0]),
                on_progress,
            )?;
        }
        self.add(changed, about);
        Ok(true)
    }

    fn add(&mut self, changed: Changed, about: About) {
        self.steps.truncate(self.at);
        self.steps.push(Step { changed, about });
        self.at += 1;
        self.next += 1;
    }

    pub(crate) fn about(&self) -> &About {
        match self.at {
            0 => &self.first,
            at => &self.steps[at - 1].about,
        }
    }

    /// The pieces that differ from how the file was when editing began.
    pub(crate) fn changed(&self) -> Changed {
        (self.steps[..self.at].iter())
            .flat_map(|step| &step.changed)
            .map(|(place, piece)| (*place, piece.clone()))
            .collect()
    }

    /// The pieces that differ from what the file holds now.
    pub(crate) fn over_file(&self) -> Changed {
        let mut changed = self.changed();
        for (place, held) in &self.in_file.changed {
            if changed.get(place) == Some(held) {
                changed.remove(place);
            } else {
                changed.entry(*place).or_insert_with(|| {
                    let original = self.originals.get(place);
                    original.expect("saving keeps what it replaces").clone()
                });
            }
        }
        changed
    }

    pub(crate) fn open(&self) -> Result<Raster> {
        Raster::open_at(&self.path, self.tie.as_deref())
    }

    /// Fails when another program has changed the file, since the edits were made to what it held before.
    pub(crate) fn check_is_same(&self) -> Result<()> {
        match Stamp::of(&self.path) == self.stamp {
            true => Ok(()),
            false => Err(has_changed()),
        }
    }

    /// Whether another program has changed the file since editing began. Then the edits can neither be saved in it nor as a new
    /// file.
    pub fn has_changed_outside(&self) -> bool {
        self.check_is_same().is_err()
    }

    /// Whether a mask hides pixels of the overviews too, or would if the file got one.
    pub(crate) fn masks_overviews(&self, file: &Raster) -> Result<bool> {
        let overviews = self.pieces.levels.len() - 1;
        if overviews == 0 {
            return Ok(false);
        }
        if file.info().has_mask {
            return with_layer(file, Layer::Mask, 0, |mask| {
                Ok(mask.overview_count()? as usize == overviews)
            });
        }
        // GDAL gives masks only to overviews that are inside the file.
        Ok(file.info().format == "GeoTIFF"
            && self.tie.is_none()
            && !with_suffix(&self.path, ".ovr").exists())
    }

    /// In the order in which they were asked for, which is that of the values.
    fn bands(&self, file: &Raster, asked: &[usize]) -> Result<Vec<usize>> {
        let bands = match asked.is_empty() {
            true => file.colours(),
            false => asked.to_vec(),
        };
        let info = &file.info().bands;
        for (index, &band) in bands.iter().enumerate() {
            if band == 0 || band > info.len() {
                return Err(Error::new(format!("there is no band {band}")));
            }
            if bands[..index].contains(&band) {
                return Err(Error::new(format!("band {band} is named twice")));
            }
            if self.pieces.numbers[band - 1].is_none() {
                return Err(Error::new(format!(
                    "band {band} holds numbers of the kind {}, which cannot be changed",
                    info[band - 1].data_type
                )));
            }
        }
        Ok(bands)
    }

    /// What a band stores for a value, and what that means.
    fn stored(&self, file: &Raster, about: &About, band: usize, wanted: f64) -> Result<(f64, f64)> {
        let numbers = self.pieces.numbers(Layer::Band(band))?;
        let said = &about.description.bands[band - 1];
        let (lowest, mut highest) = numbers.limits();
        if let Some(bits) = file.bits(band)? {
            if !numbers.is_whole() {
                return Err(Error::new(format!(
                    "band {band} holds fractions of {bits} bits, which cannot be changed"
                )));
            }
            highest = highest.min(f64::from(bits).exp2() - 1.0);
        }
        let (nearest, fits) = numbers.nearest((wanted - said.offset) / said.scale);
        if !wanted.is_finite() || !fits || nearest > highest {
            let meant = |value: f64| value * said.scale + said.offset;
            let (one, other) = (meant(lowest), meant(highest));
            return Err(Error::new(format!(
                "band {band} cannot hold {wanted}: its values go from {} to {}",
                one.min(other),
                one.max(other)
            )));
        }
        let nearest = match numbers {
            Numbers::Float32 => f64::from(nearest as f32),
            _ => nearest,
        };
        if is_missing(numbers, about.description.nodata, nearest) {
            return Err(Error::new(format!(
                "{wanted} stands for no data in this file, so a pixel cannot have it as its value"
            )));
        }
        let meant = match (said.scale, said.offset) {
            (1.0, 0.0) if numbers == Numbers::Float32 => shortest(nearest),
            (scale, offset) => nearest * scale + offset,
        };
        Ok((nearest, meant))
    }

    /// A value that no pixel of any band or overview has, to stand for no data. `None` when all are in use.
    fn unused(&self, reader: &Reader, on_progress: OnProgress) -> Result<Option<f64>> {
        /// As many as there are numbers of 16 bits. Each of so few can be looked for.
        const FEW: usize = 65_536;
        let kinds = (1..=self.pieces.numbers.len())
            .map(|band| self.pieces.numbers(Layer::Band(band)))
            .collect::<Result<Vec<_>>>()?;
        if kinds.iter().all(|numbers| !numbers.is_whole()) {
            return Ok(Some(f64::NAN));
        }
        // What all bands can hold.
        let (mut lowest, mut highest) = (f64::NEG_INFINITY, f64::INFINITY);
        for (index, numbers) in kinds.iter().enumerate() {
            let limits = numbers.limits();
            lowest = lowest.max(limits.0);
            highest = highest.min(limits.1);
            if let Some(bits) = reader.file.bits(index + 1)? {
                highest = highest.min(f64::from(bits).exp2() - 1.0);
            }
        }
        // First those that people expect.
        let mut candidates = match lowest < 0.0 {
            true => vec![-9999.0, lowest, highest],
            false => vec![highest, 0.0],
        };
        candidates.retain(|value| (lowest..=highest).contains(value));
        let is_few = highest - lowest < FEW as f64;
        if is_few {
            candidates.extend((0..=(highest - lowest) as usize).map(|step| highest - step as f64));
        }

        let mut is_used = vec![false; FEW];
        let parts = |level: usize| {
            let (width, height) = self.pieces.levels[level];
            Parts::of(width, height, reader.file.info().bands[0].block_size)
        };
        let all: usize = (0..self.pieces.levels.len())
            .map(|level| parts(level).count() * kinds.len())
            .sum();
        let (mut pixels, mut values, mut done) = (Vec::new(), Vec::new(), 0);
        for level in 0..self.pieces.levels.len() {
            for window in parts(level).windows() {
                for band in 1..=kinds.len() {
                    report(on_progress, done, all)?;
                    done += 1;
                    reader.values(Layer::Band(band), level, window, &mut pixels, &mut values)?;
                    if is_few {
                        for value in &values {
                            if (lowest..=highest).contains(value) {
                                is_used[(value - lowest) as usize] = true;
                            }
                        }
                    } else {
                        candidates.retain(|candidate| !values.contains(candidate));
                    }
                }
            }
        }
        if is_few {
            candidates.retain(|value| !is_used[(value - lowest) as usize]);
        }
        Ok(candidates.first().copied())
    }

    /// The pixels that can change, and an outline if not all of them do.
    fn spot(&self, spot: &Spot, file: &Raster) -> Result<(Window, Option<Chosen>)> {
        let size = self.pieces.levels[0];
        let cut = match spot {
            Spot::Everywhere => return Ok((whole(size), None)),
            &Spot::Pixel { column, row } => {
                if column >= size.0 || row >= size.1 {
                    return Err(Error::new("the pixel lies outside the file"));
                }
                let pixel = Window {
                    x: column,
                    y: row,
                    width: 1,
                    height: 1,
                };
                return Ok((pixel, None));
            }
            Spot::Inside(cut) => cut,
            Spot::Stroke { line, crs, radius } => {
                let is_real = |value: &f64| value.is_finite();
                let points = line.iter().flat_map(|point| [point.0, point.1]);
                if line.is_empty()
                    || !(radius.is_finite() && *radius > 0.0)
                    || !points.clone().all(|value| is_real(&value))
                {
                    return Err(Error::new(
                        "a stroke takes a point or more and a radius above 0",
                    ));
                }
                let own = self.about().description.crs.as_ref();
                let mut line = line.clone();
                if let (Some(from), Some(to)) = (crs, own)
                    && converts(Some(from), Some(to))?
                {
                    let converted = crate::crs::convert_points(from, to, &line)?;
                    line = converted.into_iter().flatten().collect();
                }
                let transform = file.transform().unwrap_or(Affine::UNPLACED.0);
                let to_pixels = Affine(transform).inverse();
                let to_pixels = to_pixels.expect("the pixels have a size");
                let line: Vec<(f64, f64)> = line
                    .into_iter()
                    .map(|point| to_pixels.apply(point))
                    .collect();
                if line.is_empty() {
                    return Err(Error::new("the stroke lies outside the file"));
                }
                let side = |values: &mut dyn Iterator<Item = f64>, end: usize| {
                    let (low, high) = values
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
                            (low.min(value), high.max(value))
                        });
                    let first = (low - radius).floor().clamp(0.0, end as f64) as usize;
                    let last = (high + radius).ceil().clamp(0.0, end as f64) as usize;
                    (first, last)
                };
                let (west, east) = side(&mut line.iter().map(|point| point.0), size.0);
                let (north, south) = side(&mut line.iter().map(|point| point.1), size.1);
                if west >= east || north >= south {
                    return Err(Error::new("the stroke lies outside the file"));
                }
                let window = Window {
                    x: west,
                    y: north,
                    width: east - west,
                    height: south - north,
                };
                let chosen = Chosen::Stroke {
                    line,
                    radius: *radius,
                };
                return Ok((window, Some(chosen)));
            }
        };
        let crs = self.about().description.crs.as_ref();
        let transform = file.transform().unwrap_or(Affine::UNPLACED.0);
        let exactness = crate::convert::pixel_size(transform);
        let outlines = cut.outlines(crs, exactness.0.min(exactness.1) / 10.0)?;
        let window = touched(&outlines, transform, size)
            .map_err(|_| Error::new("the area lies outside the file"))?;
        let is_turned = transform[2] != 0.0 || transform[4] != 0.0;
        let is_window =
            matches!(cut.shape, Shape::Area(_)) && !is_turned && !converts(cut.crs.as_ref(), crs)?;
        let fill = (!is_window).then(|| {
            let to_pixels = Affine(transform).inverse();
            let to_pixels = to_pixels.expect("the pixels have a size");
            Chosen::Outline(Fill::new(&outlines, |corner| to_pixels.apply(corner)))
        });
        Ok((window, fill))
    }
}

/// Whether coordinates change from one system to the other.
fn converts(from: Option<&Crs>, to: Option<&Crs>) -> Result<bool> {
    match (from, to) {
        (Some(from), Some(to)) => Ok(Conversion::between(from, to)?.is_some()),
        _ => Ok(false),
    }
}

fn has_changed() -> Error {
    Error::new("another program has changed the file since it was opened")
}

pub(crate) fn whole((width, height): (usize, usize)) -> Window {
    Window {
        x: 0,
        y: 0,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use super::*;

    #[test]
    fn temporary_files_go_when_nothing_uses_them() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sample.tif");
        test_files::write(&path, "DEFLATE");
        let mut editing = Editing::new(&Raster::open(&path).unwrap()).unwrap();
        let mut set = |value: f64, column: usize| {
            let edit = Edit {
                spot: Spot::Pixel { column, row: 0 },
                bands: Vec::new(),
                change: Change::Values(vec![value]),
            };
            editing
                .edit(&edit, &mut |_| ControlFlow::Continue(()))
                .unwrap();
            fs::read_dir(editing.folder.path()).unwrap().count()
        };
        assert_eq!([set(1.0, 0), set(2.0, 1)], [1, 2]);
        // An edit in place of one that was taken back gives up what that had kept.
        editing.undo();
        editing.undo();
        let edits = editing.folder.path().to_owned();
        assert_eq!(fs::read_dir(&edits).unwrap().count(), 2);
        let edit = Edit {
            spot: Spot::Everywhere,
            bands: Vec::new(),
            change: Change::Values(vec![3.0]),
        };
        editing
            .edit(&edit, &mut |_| ControlFlow::Continue(()))
            .unwrap();
        assert_eq!(fs::read_dir(&edits).unwrap().count(), 1);

        // A raster that shows the edits can outlive them.
        let view = editing.view().unwrap();
        let shown = Raster::open_edited(&view).unwrap();
        drop(editing);
        let pixel = Window {
            x: 5,
            y: 5,
            width: 1,
            height: 1,
        };
        assert_eq!(shown.read(1, pixel, 1, 1).unwrap(), [3.0]);
        drop(shown);
        drop(view);
        assert!(!edits.exists());
    }
}
