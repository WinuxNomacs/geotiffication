//! Writing a file whose pixels are computed from those of others.

use std::ffi::{CString, c_int, c_void};
use std::iter;
use std::num::NonZero;
use std::panic::resume_unwind;
use std::path::Path;
use std::thread::{self, ScopedJoinHandle};

use gdal::cpl::CslStringList;
use gdal::raster::{ColorInterpretation, RasterBand};
use gdal::spatial_ref::SpatialRef;
use gdal::{Dataset, DriverManager, Metadata};
use gdal_sys::{CPLErr, GDALDataType, GDALRWFlag};

use crate::colouring::Colouring;
use crate::convert::{Fit, check_blocks, same_place};
use crate::crs::are_same;
use crate::cut::Fill;
use crate::engine;
use crate::error::{Error, Result};
use crate::formula::Program;
use crate::gaps::Gaps;
use crate::job::{OnProgress, report};
use crate::numbers::Numbers;
use crate::parts::Parts;
use crate::raster::{Raster, Window};
use crate::reclassify::Lookup;
use crate::sheets::Sheet;
use crate::style::Range;
use crate::terrain::Survey;
use crate::translate::name_of;

/// The most values held in memory at once, for all bands together, unless one block of each band holds more.
pub(crate) const VALUES_AT_ONCE: usize = 16 * 1024 * 1024;

/// The most pixels in a row, where whole rows are held in memory. A small file can say that it has a hundred times as many.
const WIDEST: usize = 16 * 1024 * 1024;

/// Fails for rows that take too much memory.
pub(crate) fn check_rows(width: usize) -> Result<()> {
    match width > WIDEST {
        true => Err(Error::new(format!(
            "its rows have {width} pixels, and this works with at most {WIDEST}: take a part of it, or larger pixels"
        ))),
        false => Ok(()),
    }
}

/// Starting a thread for fewer pixels takes longer than working them out.
const LEAST_PER_THREAD: usize = 64 * 1024;

/// GDAL's `GMF_PER_DATASET`.
const ONE_FOR_ALL_BANDS: c_int = 2;

/// How the new file says which pixels hold no data.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Marking {
    /// None are missing.
    None,
    /// The opacity band stays one.
    Opacity,
    Nodata(f64),
    /// A pixel is hidden when all its bands miss a value.
    Mask,
}

/// Everything that says what the new pixels are.
pub(crate) struct Computed<'a> {
    /// What the pixels come from. Each lies over those before it where they share a colour.
    pub(crate) sheets: Vec<Sheet<'a>>,
    /// The bands that could be chosen, each with the file it is from.
    pub(crate) bands: Vec<(&'a Raster, usize)>,
    /// What to call each of them when its file gives it no name. Empty when that stays so.
    pub(crate) names: Vec<String>,
    /// That of the result.
    pub(crate) crs: Option<SpatialRef>,
    /// Where the top left pixel of the result lies, unless nothing says so.
    pub(crate) transform: Option<[f64; 6]>,
    /// The size of the grid that the sheets lie on.
    pub(crate) grid: (usize, usize),
    /// The pixels of that grid to write.
    pub(crate) window: Window,
    /// Those of `bands` to write, counted from 1, in their new order.
    pub(crate) picked: Vec<usize>,
    /// Those of them that do not hold the opacity. With `work`, the bands that it takes its values from.
    pub(crate) colours: Vec<usize>,
    /// The band that says how opaque pixels are, also when it is not written.
    pub(crate) opacity: Option<usize>,
    pub(crate) gaps: Option<Gaps>,
    /// Makes the result from the bands that are read.
    pub(crate) work: Option<Work>,
    /// What to keep, in the grid of `window`.
    pub(crate) fill: Option<Fill>,
    pub(crate) numbers: Numbers,
    pub(crate) fit: Fit,
    pub(crate) marking: Marking,
    /// What can mark pixels instead, the best one last, when a real value of the files is the one that `marking` names: then
    /// everything is written again with that. `None` when such a value may become the one beside it.
    pub(crate) other_markings: Option<Vec<Marking>>,
}

/// What each pixel of the result is worked out with, from the values of other bands there and around it.
pub(crate) struct Work {
    pub(crate) rule: WorkRule,
    /// For each band: what its values stand for is the value times the first number plus the second one.
    pub(crate) conversions: Vec<(f64, f64)>,
    /// What the result is measured in, unless nothing says so.
    pub(crate) unit: String,
}

pub(crate) enum WorkRule {
    Formula(Program),
    Table(Lookup),
    Terrain(Survey),
    /// Gives red, green, blue and then the opacity. The others give one band.
    Colours(Box<Colouring>),
    /// The bands that are read, as they are, on the pixels of the first one.
    Same,
}

impl Work {
    /// How many bands of the result it gives, without the opacity.
    fn layers(&self) -> usize {
        match self.rule {
            WorkRule::Colours(_) => 3,
            WorkRule::Same => self.conversions.len(),
            _ => 1,
        }
    }

    /// How many pixels around one have a say in its value.
    fn reach(&self) -> usize {
        match &self.rule {
            WorkRule::Formula(_) | WorkRule::Table(_) | WorkRule::Same => 0,
            WorkRule::Terrain(_) => 1,
            WorkRule::Colours(colouring) => colouring.reach(),
        }
    }

    /// Replaces the values of all pixels in `around`, a window of the grid, by the result for `inner`, which lies inside it.
    fn run(&self, values: &mut Vec<f64>, worked: &mut Vec<f64>, around: Window, inner: Window) {
        let count = around.width * around.height;
        for (values, &(scale, offset)) in
            iter::zip(values.chunks_exact_mut(count), &self.conversions)
        {
            if (scale, offset) != (1.0, 0.0) {
                values
                    .iter_mut()
                    .for_each(|value| *value = *value * scale + offset);
            }
        }
        let threads = thread::available_parallelism().map_or(1, NonZero::get);
        let least = LEAST_PER_THREAD.div_ceil(inner.width);
        let rows = inner.height.div_ceil(threads).max(least);
        worked.clear();
        match &self.rule {
            WorkRule::Same => {
                values.truncate(self.conversions.len() * count);
                return;
            }
            WorkRule::Colours(colouring) => {
                worked.resize(inner.width * inner.height * 4, 0.0);
                colour(colouring, values, worked, around, inner, rows);
            }
            rule => {
                // What hides pixels has done so already.
                values.truncate(self.conversions.len() * count);
                worked.resize(inner.width * inner.height, 0.0);
                let share = rows * inner.width;
                let values = &*values;
                thread::scope(|scope| {
                    let mut threads = Vec::new();
                    for (index, worked) in worked.chunks_mut(share).enumerate() {
                        threads.push(scope.spawn(move || match rule {
                            WorkRule::Formula(program) => {
                                program.run(values, index * share, worked);
                            }
                            WorkRule::Table(table) => {
                                let values = &values[index * share..];
                                for (worked, &value) in iter::zip(worked, values) {
                                    *worked = table.find(value);
                                }
                            }
                            WorkRule::Terrain(survey) => {
                                survey.run(values, around, inner, index * rows, worked);
                            }
                            WorkRule::Colours(_) | WorkRule::Same => unreachable!("done above"),
                        }));
                    }
                    join_all(threads);
                });
            }
        }
        std::mem::swap(values, worked);
    }
}

/// Waits for threads by joining each, which waits in the system's own way. At its end, `thread::scope` would park the
/// thread that waits instead, and on macOS that waits on a semaphore the thread makes once: a process forked after the
/// first wait is stopped by the system when it parks on its copy. Python's `multiprocessing` forks on Linux, and can on macOS.
pub(crate) fn join_all<T>(threads: Vec<ScopedJoinHandle<'_, T>>) -> Vec<T> {
    (threads.into_iter())
        .map(|thread| thread.join().unwrap_or_else(|panic| resume_unwind(panic)))
        .collect()
}

/// Paints this many rows at a time in threads of their own. `worked` takes one colour after the other, then the opacity.
fn colour(
    colouring: &Colouring,
    values: &[f64],
    worked: &mut [f64],
    around: Window,
    inner: Window,
    rows: usize,
) {
    let count = inner.width * inner.height;
    thread::scope(|scope| {
        let threads: Vec<_> = (0..inner.height)
            .step_by(rows)
            .map(|first| {
                let rows = first..(first + rows).min(inner.height);
                scope.spawn(move || colouring.run(values, around, inner, rows))
            })
            .collect();
        let mut place = 0;
        for thread in threads {
            for colour in thread.join().unwrap_or_else(|panic| resume_unwind(panic)) {
                for (layer, &part) in colour.iter().enumerate() {
                    let is_hidden = layer < 3 && colour[3] == 0;
                    let part = if is_hidden { f64::NAN } else { f64::from(part) };
                    worked[layer * count + place] = part;
                }
                place += 1;
            }
        }
    });
}

/// Memory that is used again for each part of the result. Each holds one band after the other: the colours, in which a pixel
/// without data is not a number, then the opacity if there is one.
#[derive(Default)]
struct Pixels {
    values: Vec<f64>,
    /// With the pixels around the part that can fill gaps in it.
    wide: Vec<f64>,
    /// Those of one sheet.
    sheet: Vec<f64>,
    /// One band.
    filled: Vec<f64>,
    /// The band that is worked out.
    worked: Vec<f64>,
}

/// Takes values from a range to all that a kind of whole number can hold from 0 on.
#[derive(Clone, Copy)]
struct Stretch {
    low: f64,
    /// How much of the old values one step of the new ones is.
    step: f64,
    highest: f64,
}

impl Stretch {
    fn new(range: Range, numbers: Numbers) -> Self {
        let (_, highest) = numbers.limits();
        let step = (range.high() - range.low()) / highest;
        Stretch {
            low: range.low(),
            // All values are the same, and become 0.
            step: if step > 0.0 { step } else { 1.0 },
            highest,
        }
    }

    fn apply(&self, value: f64) -> f64 {
        ((value - self.low) / self.step).clamp(0.0, self.highest)
    }
}

/// Values that the new kind of number cannot hold.
struct Misfits {
    count: u64,
    lowest: f64,
    highest: f64,
}

impl Computed<'_> {
    pub(crate) fn write(
        &mut self,
        result: &Path,
        settings: &[String],
        on_progress: OnProgress,
    ) -> Result<()> {
        let mut begun = 0.0;
        let stretch = match self.fit {
            Fit::Stretch(Some(range)) => Some(Stretch::new(range, self.numbers)),
            Fit::Stretch(None) => {
                begun = 0.5;
                let range = self.range(&mut |done| on_progress(done * begun))?;
                range.map(|range| Stretch::new(range, self.numbers))
            }
            _ => None,
        };
        loop {
            let new = self.create(result, settings, stretch)?;
            let is_whole = self.fill_in(&new, stretch, &mut |done| {
                on_progress(begun + done * (1.0 - begun))
            })?;
            engine::forget_error();
            new.close()?;
            // GDAL can report success on a full disk.
            engine::system_error().map_or(Ok(()), Err)?;
            if is_whole {
                return Ok(());
            }
            self.marking = (self.other_markings.as_mut().and_then(Vec::pop)).ok_or_else(|| {
                Error::new(
                    "each value that could mark pixels without data stands for something in one of the files: choose a kind of \
                     number for the result that holds more values",
                )
            })?;
        }
    }

    /// Fails unless the file is what was to be written, and every block of it can be read.
    pub(crate) fn check(&self, result: &Path, on_progress: OnProgress) -> Result<()> {
        let new = Raster::open(result)
            .map_err(|error| error.context("the new file cannot be read back"))?;
        let info = new.info();
        let differs =
            |what: &str| Err(Error::new(format!("the new file does not hold its {what}")));
        let Window { width, height, .. } = self.window;
        if (info.width, info.height, info.bands.len()) != (width, height, self.picked.len()) {
            return differs("size");
        }
        if !same_place(self.transform, new.dataset()) {
            return differs("position");
        }
        let has_crs = match (&self.crs, new.dataset().spatial_ref()) {
            (Some(wanted), Ok(crs)) => are_same(wanted, &crs),
            (wanted, crs) => wanted.is_none() && crs.is_err(),
        };
        if !has_crs {
            return differs("coordinate system");
        }
        let same_marking = match self.marking {
            Marking::Opacity => info.opacity_band.is_some(),
            Marking::Mask => info.has_mask,
            Marking::None | Marking::Nodata(_) => !info.has_mask,
        };
        if !same_marking {
            return differs("transparency");
        }
        for band in &info.bands {
            if band.data_type != self.numbers.name() {
                return differs("kind of number");
            }
            let same_nodata = match (self.marking, band.nodata) {
                (Marking::Nodata(wanted), Some(nodata)) => {
                    wanted == nodata || wanted.is_nan() && nodata.is_nan() || {
                        self.numbers == Numbers::Float32 && wanted as f32 == nodata as f32
                    }
                }
                (Marking::Nodata(_), None) => false,
                (_, nodata) => nodata.is_none(),
            };
            if !same_nodata {
                return differs("nodata value");
            }
        }
        check_blocks(&new, on_progress)
    }

    fn create(
        &self,
        result: &Path,
        settings: &[String],
        stretch: Option<Stretch>,
    ) -> Result<Dataset> {
        let mut options = CslStringList::new();
        for setting in settings {
            options.add_string(setting)?;
        }
        let name = name_of(result)?;
        let driver = DriverManager::get_driver_by_name("GTiff")?;
        let Window { width, height, .. } = self.window;
        engine::forget_error();
        // SAFETY: the name and the options outlive the call. The new dataset has one owner.
        let mut new = unsafe {
            let dataset = gdal_sys::GDALCreate(
                driver.c_driver(),
                name.as_ptr(),
                whole(width)?,
                whole(height)?,
                whole(self.picked.len())?,
                gdal_type(self.numbers),
                options.as_ptr(),
            );
            if dataset.is_null() {
                return Err(engine::last_error());
            }
            Dataset::from_c_dataset(dataset)
        };

        // First, since it says whether the position means the corner or the middle of a pixel.
        let mut about = metadata(self.sheets[0].source.dataset());
        for sheet in &self.sheets[1..] {
            // What only one of the files says is not true of all.
            let other = metadata(sheet.source.dataset());
            about.retain(|entry| other.contains(entry));
        }
        if self.work.is_some() {
            // The rest is about other values.
            about.retain(|(key, _)| key == "AREA_OR_POINT");
        }
        for (key, value) in about {
            new.set_metadata_item(&key, &value, "")?;
        }
        if let Some(crs) = &self.crs {
            new.set_spatial_ref(crs)?;
        }
        if let Some(transform) = &self.transform {
            new.set_geo_transform(transform)?;
        }
        if let Some(work) = &self.work {
            let band = new.rasterband(1)?;
            let meaning = stretch.map_or((1.0, 0.0), |stretch| (stretch.step, stretch.low));
            self.finish_band(&band, meaning)?;
            if !work.unit.is_empty() {
                let unit = CString::new(work.unit.as_str())
                    .map_err(|_| Error::new("its unit has no name"))?;
                // SAFETY: the handle belongs to the band, and GDAL copies the text.
                succeeded(unsafe {
                    gdal_sys::GDALSetRasterUnitType(band.c_rasterband(), unit.as_ptr())
                })?;
            }
            if let WorkRule::Colours(_) = work.rule {
                let roles = [
                    ColorInterpretation::RedBand,
                    ColorInterpretation::GreenBand,
                    ColorInterpretation::BlueBand,
                    ColorInterpretation::AlphaBand,
                ];
                for (&number, role) in iter::zip(&self.picked, roles) {
                    new.rasterband(number)?.set_color_interpretation(role)?;
                }
            }
        }
        let taken_over = match self.work {
            Some(_) => &[],
            None => self.picked.as_slice(),
        };
        for (index, &number) in taken_over.iter().enumerate() {
            let (source, own_number) = self.bands[number - 1];
            let old = source.band(own_number)?;
            let mut band = new.rasterband(index + 1)?;
            for (key, value) in metadata(&old) {
                band.set_metadata_item(&key, &value, "")?;
            }
            let stretch = stretch.filter(|_| Some(number) != self.opacity);
            if let Some(name) = self.names.get(number - 1) {
                band.set_description(name)?;
            }
            self.describe(&old, &band, stretch)?;
        }
        if self.marking == Marking::Mask {
            // SAFETY: the handle belongs to `new`, which outlives the call.
            let outcome =
                unsafe { gdal_sys::GDALCreateDatasetMaskBand(new.c_dataset(), ONE_FOR_ALL_BANDS) };
            succeeded(outcome)?;
        }
        Ok(new)
    }

    /// Takes over what the source says about a band, as far as it still holds.
    fn describe(&self, old: &RasterBand, new: &RasterBand, stretch: Option<Stretch>) -> Result<()> {
        // SAFETY: the handles belong to the two bands, which outlive this function. The texts and the palette that GDAL
        // returns belong to the old band, and the setters copy them.
        let meaning = unsafe {
            let (old, new) = (old.c_rasterband(), new.c_rasterband());
            let name = gdal_sys::GDALGetDescription(old);
            if !name.is_null() && *name != 0 {
                gdal_sys::GDALSetDescription(new, name);
            }
            let role = gdal_sys::GDALGetRasterColorInterpretation(old);
            let palette = gdal_sys::GDALGetRasterColorTable(old);
            if palette.is_null() {
                succeeded(gdal_sys::GDALSetRasterColorInterpretation(new, role))?;
            } else if stretch.is_none()
                && self.picked.len() == 1
                && matches!(self.numbers, Numbers::UInt8 | Numbers::UInt16)
            {
                succeeded(gdal_sys::GDALSetRasterColorTable(new, palette))?;
            }
            let unit = gdal_sys::GDALGetRasterUnitType(old);
            if !unit.is_null() && *unit != 0 {
                succeeded(gdal_sys::GDALSetRasterUnitType(new, unit))?;
            }
            // What the stored values mean: value * scale + offset.
            let mut is_set: c_int = 0;
            let mut scale = gdal_sys::GDALGetRasterScale(old, &raw mut is_set);
            if is_set == 0 {
                scale = 1.0;
            }
            let mut offset = gdal_sys::GDALGetRasterOffset(old, &raw mut is_set);
            if is_set == 0 {
                offset = 0.0;
            }
            if let Some(stretch) = stretch {
                offset += stretch.low * scale;
                scale *= stretch.step;
            }
            (scale, offset)
        };
        self.finish_band(new, meaning)
    }

    /// Says what the stored values mean, and which one stands for no data.
    fn finish_band(&self, band: &RasterBand, (scale, offset): (f64, f64)) -> Result<()> {
        // SAFETY: the handle belongs to the band, which outlives this function.
        unsafe {
            let new = band.c_rasterband();
            if (scale, offset) != (1.0, 0.0) {
                succeeded(gdal_sys::GDALSetRasterScale(new, scale))?;
                succeeded(gdal_sys::GDALSetRasterOffset(new, offset))?;
            }
            if let Marking::Nodata(nodata) = self.marking {
                succeeded(match self.numbers {
                    Numbers::Int64 => gdal_sys::GDALSetRasterNoDataValueAsInt64(new, nodata as i64),
                    Numbers::UInt64 => {
                        gdal_sys::GDALSetRasterNoDataValueAsUInt64(new, nodata as u64)
                    }
                    _ => gdal_sys::GDALSetRasterNoDataValue(new, nodata),
                })?;
            }
        }
        Ok(())
    }

    /// How many bands of the result hold colours or other values.
    fn layers(&self) -> usize {
        match &self.work {
            Some(work) => work.layers(),
            None => self.colours.len(),
        }
    }

    fn parts(&self, block: (usize, usize)) -> Parts {
        let Window { width, height, .. } = self.window;
        let layers = self.colours.len().max(self.layers()) + 1;
        Parts::smaller(width, height, block, VALUES_AT_ONCE / layers)
    }

    /// Reads a number of whole rows at a time, and hands them over with that number: one band of the result after the other. A
    /// pixel without data is not a number.
    pub(crate) fn rows(
        &self,
        on_progress: OnProgress,
        take: &mut dyn FnMut(&[f64], usize) -> Result<()>,
    ) -> Result<()> {
        let Window { width, height, .. } = self.window;
        check_rows(width)?;
        let (source, number) = self.bands[self.colours[0] - 1];
        let block = source.info().bands[number - 1].block_size.1.max(1);
        let most = (VALUES_AT_ONCE / 2 / self.layers() / width).max(1);
        // Whole blocks, so that none is decoded more often than needed.
        let rows = if block <= most {
            most / block * block
        } else {
            most
        };
        let mut pixels = Pixels::default();
        for y in (0..height).step_by(rows) {
            report(on_progress, y, height)?;
            let part = Window {
                x: 0,
                y,
                width,
                height: rows.min(height - y),
            };
            self.read(part, &mut pixels)?;
            let count = self.layers() * part.width * part.height;
            take(&pixels.values[..count], part.height)?;
        }
        report(on_progress, 1, 1)
    }

    /// The lowest and the highest value of all colours together. `None` when there is no data.
    fn range(&self, on_progress: OnProgress) -> Result<Option<Range>> {
        let (mut lowest, mut highest) = (f64::INFINITY, f64::NEG_INFINITY);
        let (source, number) = self.bands[self.colours[0] - 1];
        let parts = self.parts(source.info().bands[number - 1].block_size);
        let mut pixels = Pixels::default();
        for (done, part) in parts.windows().enumerate() {
            report(on_progress, done, parts.count())?;
            self.read(part, &mut pixels)?;
            let colours = self.layers() * part.width * part.height;
            // An infinite one, as from a logarithm, says nothing about the others, and ends up at an end of the range.
            let values = pixels.values[..colours].iter();
            for &value in values.filter(|value| value.is_finite()) {
                lowest = lowest.min(value);
                highest = highest.max(value);
            }
        }
        Ok(Range::new(lowest, highest))
    }

    /// Returns whether it wrote everything. It ends early at a value that has to stay, and that the marking would hide.
    fn fill_in(
        &self,
        new: &Dataset,
        stretch: Option<Stretch>,
        on_progress: OnProgress,
    ) -> Result<bool> {
        let parts = self.parts(new.rasterband(1)?.block_size());
        let bands: Vec<c_int> = (1..=self.picked.len()).map(whole).collect::<Result<_>>()?;
        let place = |band: usize| self.picked.iter().position(|&picked| picked == band);
        let holds_large = (self.sheets.iter().flat_map(Sheet::bands))
            .any(|band| ["Int64", "UInt64"].contains(&band.data_type.as_str()));
        let (empty, avoid) = match self.marking {
            Marking::Nodata(nodata) => (nodata, Some(nodata)),
            _ => (0.0, None),
        };
        let is_avoided = |value: f64| {
            avoid.is_some_and(|nodata| {
                value == nodata || self.numbers == Numbers::Float32 && value as f32 == nodata as f32
            })
        };

        let mut pixels = Pixels::default();
        let (mut stored, mut shown) = (Vec::new(), Vec::new());
        let mut has_data = false;
        let mut misfits = Misfits {
            count: 0,
            lowest: f64::INFINITY,
            highest: f64::NEG_INFINITY,
        };
        for (done, part) in parts.windows().enumerate() {
            report(on_progress, done, parts.count())?;
            self.read(part, &mut pixels)?;
            let count = part.width * part.height;
            stored.clear();
            stored.resize(count * self.picked.len(), empty);
            shown.clear();
            shown.resize(count, 0_u8);
            let layers = pixels.values.chunks_exact(count).take(self.layers());
            for (layer, values) in layers.enumerate() {
                let place = match self.work {
                    Some(_) => layer,
                    None => place(self.colours[layer]).expect("every colour is one of the bands"),
                };
                let place = place * count;
                let stored = &mut stored[place..place + count];
                for (index, &value) in values.iter().enumerate() {
                    if value.is_nan() {
                        if self.work.is_some() && self.marking == Marking::None {
                            return Err(Error::new("some values are too large to compute with"));
                        }
                        continue;
                    }
                    shown[index] = u8::MAX;
                    if holds_large && self.work.is_none() {
                        check_is_exact(value)?;
                    }
                    let value = stretch.map_or(value, |stretch| stretch.apply(value));
                    let (mut nearest, fits) = self.numbers.nearest(value);
                    if !fits {
                        misfits.count += 1;
                        misfits.lowest = misfits.lowest.min(value);
                        misfits.highest = misfits.highest.max(value);
                    }
                    if is_avoided(nearest) {
                        if self.other_markings.is_some() {
                            return Ok(false);
                        }
                        // Otherwise the pixel would vanish.
                        nearest = self.numbers.beside(nearest);
                    }
                    stored[index] = nearest;
                }
            }
            has_data |= shown.contains(&u8::MAX);
            if self.fit == Fit::Refuse && misfits.count > 0 {
                // Nothing will come of it, but the message says how many there are.
                continue;
            }
            if self.marking == Marking::Opacity
                && let Some(place) = self.opacity.and_then(place)
            {
                let opacity = &pixels.values[self.layers() * count..];
                let stored = &mut stored[place * count..][..count];
                for ((stored, &opacity), &shown) in iter::zip(stored, opacity).zip(&shown) {
                    *stored = if shown > 0 { opacity } else { 0.0 };
                }
            }
            transfer(new, GDALRWFlag::GF_Write, &bands, part, &mut stored)?;
            if self.marking == Marking::Mask {
                write_mask(new, part, &mut shown)?;
            }
            if let Some(error) = engine::system_error() {
                return Err(error);
            }
        }
        if self.fit == Fit::Refuse && misfits.count > 0 {
            let (lowest, highest) = self.numbers.limits();
            return Err(Error::new(format!(
                "{} values do not fit: they go from {} to {}, and {} holds {lowest} to {highest}",
                misfits.count,
                misfits.lowest,
                misfits.highest,
                self.numbers.name(),
            )));
        }
        if !has_data && self.work.is_some() {
            return Err(Error::new("no pixel of the result has a value"));
        }
        if !has_data && self.fill.is_some() {
            return Err(Error::new("the area to keep holds no data"));
        }
        report(on_progress, 1, 1)?;
        Ok(true)
    }

    /// Reads what becomes this part of the result.
    fn read(&self, part: Window, pixels: &mut Pixels) -> Result<()> {
        let count = part.width * part.height;
        let window = Window {
            x: self.window.x + part.x,
            y: self.window.y + part.y,
            ..part
        };
        let Pixels {
            values,
            wide,
            sheet,
            filled,
            worked,
        } = pixels;
        let reach = match (&self.gaps, &self.work) {
            (Some(gaps), _) => gaps.margin(),
            (None, Some(work)) => work.reach(),
            (None, None) => 0,
        };
        let (x, y) = (
            window.x.saturating_sub(reach),
            window.y.saturating_sub(reach),
        );
        let around = Window {
            x,
            y,
            width: (window.x + window.width + reach).min(self.grid.0) - x,
            height: (window.y + window.height + reach).min(self.grid.1) - y,
        };
        let inner = Window {
            x: window.x - x,
            y: window.y - y,
            ..window
        };
        match self.gaps {
            None => self.lay(around, values, sheet)?,
            Some(gaps) => {
                self.lay(around, wide, sheet)?;
                values.clear();
                let layers = wide.chunks_exact(around.width * around.height);
                for (layer, wide) in layers.enumerate() {
                    if layer < self.colours.len() {
                        gaps.fill(wide, around.width, inner, filled);
                        values.extend_from_slice(filled);
                    } else {
                        let rows = wide.chunks_exact(around.width).skip(inner.y);
                        for row in rows.take(inner.height) {
                            values.extend_from_slice(&row[inner.x..inner.x + inner.width]);
                        }
                    }
                }
                self.show_filled(values, count);
            }
        }
        if let Some(work) = &self.work {
            let count = around.width * around.height;
            for sheet in &self.sheets {
                for (band, slot) in iter::zip(sheet.bands(), &sheet.slots) {
                    if ["Int64", "UInt64"].contains(&band.data_type.as_str()) {
                        let mut values = values[slot * count..][..count].iter();
                        let outcome = values.try_for_each(|&value| check_is_exact(value));
                        outcome.map_err(|error| match self.sheets.len() {
                            1 => error,
                            _ => error.context(sheet.source.info().path.display()),
                        })?;
                    }
                }
            }
            work.run(values, worked, around, inner);
        }
        if let Some(fill) = &self.fill {
            let inside = fill.inside(window);
            for colour in values.chunks_exact_mut(count).take(self.layers()) {
                for (value, &inside) in iter::zip(colour, &inside) {
                    if !inside {
                        *value = f64::NAN;
                    }
                }
            }
        }
        Ok(())
    }

    /// Lays the sheets over each other in a window of the grid.
    fn lay(&self, window: Window, values: &mut Vec<f64>, scratch: &mut Vec<f64>) -> Result<()> {
        if let [sheet] = self.sheets.as_slice() {
            // Most files: nothing needs copying.
            return sheet.read(window, values).map_err(|error| match self.work {
                Some(_) => error.context(sheet.source.info().path.display()),
                None => error,
            });
        }
        let count = window.width * window.height;
        let colours = self.colours.len() * count;
        let opacity = if self.opacity.is_some() { count } else { 0 };
        values.clear();
        values.resize(colours, f64::NAN);
        values.resize(colours + opacity, 0.0);
        for sheet in &self.sheets {
            let Some(shared) = window.overlap(sheet.place) else {
                continue;
            };
            sheet
                .read(shared, scratch)
                .map_err(|error| error.context(sheet.source.info().path.display()))?;
            let size = shared.width * shared.height;
            for index in 0..size {
                let own = |layer: usize| scratch[layer * size + index];
                if (0..sheet.slots.len()).all(|colour| own(colour).is_nan()) {
                    continue;
                }
                let (x, y) = (index % shared.width, index / shared.width);
                let place = (shared.y - window.y + y) * window.width + shared.x - window.x + x;
                for (colour, slot) in sheet.slots.iter().enumerate() {
                    values[slot * count + place] = own(colour);
                }
                if opacity > 0 {
                    values[colours + place] = match sheet.opacity {
                        Some(_) => own(sheet.slots.len()),
                        None => self.opaque(),
                    };
                }
            }
        }
        Ok(())
    }

    /// The opacity of a pixel that nothing shines through.
    fn opaque(&self) -> f64 {
        match self.numbers.is_whole() {
            true => self.numbers.limits().1,
            false => 1.0,
        }
    }

    /// Makes the pixels opaque that were gaps before.
    fn show_filled(&self, values: &mut [f64], count: usize) {
        let (colours, opacity) = values.split_at_mut(self.colours.len() * count);
        for (index, opacity) in opacity.iter_mut().enumerate() {
            let mut own = colours.iter().skip(index).step_by(count);
            if *opacity == 0.0 && own.any(|value| !value.is_nan()) {
                *opacity = self.opaque();
            }
        }
    }
}

/// Fails for a whole number that may stand for another one.
pub(crate) fn check_is_exact(value: f64) -> Result<()> {
    match value.abs() >= Numbers::EXACT {
        true => Err(Error::new(
            "it holds whole numbers of 2^53 or more, which can only be copied as they are",
        )),
        false => Ok(()),
    }
}

/// What a file or a band says in words, without numbers that were computed from its old pixels.
fn metadata(about: &impl Metadata) -> Vec<(String, String)> {
    let entries = about.metadata_domain("").unwrap_or_default();
    (entries.iter())
        .filter_map(|entry| entry.split_once('='))
        .filter(|(key, _)| !key.starts_with("STATISTICS_"))
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
}

/// Reads these bands one after the other into `values`, which is resized to fit.
pub(crate) fn read_bands(
    dataset: &Dataset,
    bands: &[usize],
    window: Window,
    values: &mut Vec<f64>,
) -> Result<()> {
    values.resize(bands.len() * window.width * window.height, 0.0);
    let bands: Vec<c_int> = (bands.iter().copied().map(whole)).collect::<Result<_>>()?;
    transfer(dataset, GDALRWFlag::GF_Read, &bands, window, values)
}

/// Reads or writes one band after the other. `values` holds exactly the pixels of the window in each band.
fn transfer(
    dataset: &Dataset,
    direction: GDALRWFlag::Type,
    bands: &[c_int],
    window: Window,
    values: &mut [f64],
) -> Result<()> {
    assert_eq!(values.len(), bands.len() * window.width * window.height);
    let (width, height) = (whole(window.width)?, whole(window.height)?);
    engine::forget_error();
    // SAFETY: the buffer holds exactly the pixels asked for, packed without gaps. GDAL checks the window and the bands.
    succeeded(unsafe {
        gdal_sys::GDALDatasetRasterIO(
            dataset.c_dataset(),
            direction,
            whole(window.x)?,
            whole(window.y)?,
            width,
            height,
            values.as_mut_ptr().cast::<c_void>(),
            width,
            height,
            GDALDataType::GDT_Float64,
            whole(bands.len())?,
            bands.as_ptr(),
            0,
            0,
            0,
        )
    })
}

fn write_mask(dataset: &Dataset, window: Window, shown: &mut [u8]) -> Result<()> {
    assert_eq!(shown.len(), window.width * window.height);
    let band = dataset.rasterband(1)?;
    let mask = band.open_mask_band()?;
    let (width, height) = (whole(window.width)?, whole(window.height)?);
    engine::forget_error();
    // SAFETY: as in `transfer`.
    succeeded(unsafe {
        gdal_sys::GDALRasterIO(
            mask.c_rasterband(),
            GDALRWFlag::GF_Write,
            whole(window.x)?,
            whole(window.y)?,
            width,
            height,
            shown.as_mut_ptr().cast::<c_void>(),
            width,
            height,
            GDALDataType::GDT_Byte,
            0,
            0,
        )
    })
}

pub(crate) fn succeeded(outcome: CPLErr::Type) -> Result<()> {
    match outcome {
        CPLErr::CE_None => Ok(()),
        _ => Err(engine::last_error()),
    }
}

fn whole(value: usize) -> Result<c_int> {
    c_int::try_from(value).map_err(|_| Error::new("the result has too many pixels"))
}

fn gdal_type(numbers: Numbers) -> GDALDataType::Type {
    match numbers {
        Numbers::UInt8 => GDALDataType::GDT_Byte,
        Numbers::UInt16 => GDALDataType::GDT_UInt16,
        Numbers::Int16 => GDALDataType::GDT_Int16,
        Numbers::UInt32 => GDALDataType::GDT_UInt32,
        Numbers::Int32 => GDALDataType::GDT_Int32,
        Numbers::Float32 => GDALDataType::GDT_Float32,
        Numbers::Float64 => GDALDataType::GDT_Float64,
        Numbers::Int8 => GDALDataType::GDT_Int8,
        Numbers::Int64 => GDALDataType::GDT_Int64,
        Numbers::UInt64 => GDALDataType::GDT_UInt64,
    }
}
