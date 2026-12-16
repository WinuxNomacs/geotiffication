//! Writing edits to a file. The file that is edited is copied, changed and checked before the copy takes its place.

use std::collections::HashSet;
use std::ffi::c_int;
use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::SystemTime;

use gdal::Metadata;
use gdal::raster::RasterBand;

use crate::compute::succeeded;
use crate::convert::{
    Compression, ConvertOptions, Layout, STRICT_JPEG, about_making, check_is_one_image, same_place,
    store_again, write_new,
};
use crate::description::{Description, forget_statistics};
use crate::edit::{Editing, Held, Stamp};
use crate::engine::{self, Setting};
use crate::error::{Error, Result};
use crate::job::{OnProgress, report};
use crate::new_file::{COMPANIONS, NewFile, with_suffix};
use crate::overviews::leave_one_processor;
use crate::pieces::{Changed, Layer, Place, Reader, Writers, with_layer};
use crate::raster::{Raster, Window, check_block_size, read_raw, write_raw};

/// More than this does not fit into the kind of TIFF that most files are.
const MOST_IN_CLASSIC: u64 = 4_200_000_000;

/// The part of saving that keeps what is replaced, so that it can still be undone.
const KEEPING: f64 = 0.2;

/// How saving works for a file, known before it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Saving {
    /// Whether the file itself can hold the edits. If not, only a new GeoTIFF file can.
    pub can_replace: bool,
    /// Blocks of pixels in which something has changed lose a little detail, since the file stores them as JPEG.
    pub is_lossy: bool,
    /// The file is cloud-optimized now, and will not be any more.
    pub loses_layout: bool,
}

/// The edited file, complete and checked, beside the old one that it can replace.
pub struct SavedCopy {
    new: NewFile,
    held: Held,
    originals: Changed,
}

/// How the edits get into the file.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// Into a copy of the file, block by block.
    Patch,
    /// Into a file that is written from the start.
    Anew(ConvertWay),
}

#[derive(Clone, Copy, PartialEq)]
struct ConvertWay {
    compression: Compression,
    layout: Layout,
}

impl Editing {
    /// What saving will do to the file.
    pub fn saving(&self) -> Result<Saving> {
        let file = self.open()?;
        let is_geotiff = file.info().format == "GeoTIFF";
        let is_jpeg = is_jpeg(&file);
        Ok(Saving {
            can_replace: is_geotiff,
            is_lossy: is_geotiff && is_jpeg,
            loses_layout: is_cloud_optimized(&file) && is_jpeg,
        })
    }

    /// Writes the edited file beside the old one and checks it. The old one is only read, and stays in use until
    /// [`finish_save`](Self::finish_save).
    pub fn prepare_save(&self, on_progress: OnProgress) -> Result<SavedCopy> {
        self.prepare(on_progress)
            .map_err(|error| self.about_saving(error))
    }

    /// Lets the copy take the place of the file, which needs every [`Raster`] of the file and of its edits to be closed.
    /// With `keep_old`, the old file stays beside it under the name that is returned. The edits can still be undone.
    pub fn finish_save(&mut self, copy: SavedCopy, keep_old: bool) -> Result<Option<PathBuf>> {
        self.finish(copy, keep_old)
            .map_err(|error| self.about_saving(error))
    }

    /// Writes the raster with its edits to a new GeoTIFF file. The edits stay unsaved in the old one.
    pub fn save_as(&self, result: &Path, overwrite: bool, on_progress: OnProgress) -> Result<()> {
        let mut write = || {
            self.check_is_same()?;
            write_new(&[&self.path], result, overwrite, |new| {
                self.write(new, on_progress)
            })
        };
        write().map_err(|error| {
            let (from, to) = (self.path.display(), result.display());
            about_making(error, format_args!("cannot save {from} as {to}"))
        })
    }

    fn about_saving(&self, error: Error) -> Error {
        about_making(error, format_args!("cannot save {}", self.path.display()))
    }

    fn prepare(&self, on_progress: OnProgress) -> Result<SavedCopy> {
        self.check_is_same()?;
        let file = self.open()?;
        if file.info().format != "GeoTIFF" {
            return Err(Error::new(format!(
                "edits cannot be written to a file of the kind {}: save it as a new file",
                file.info().format
            )));
        }
        let about = fs::metadata(&self.path).map_err(cannot)?;
        if about.permissions().readonly() {
            return Err(Error::new("the file is protected against writing"));
        }
        for suffix in COMPANIONS {
            let file = with_suffix(&self.path, suffix);
            if fs::metadata(&file).is_ok_and(|about| about.permissions().readonly()) {
                return Err(Error::new(format!(
                    "{}, which belongs to it, is protected against writing",
                    file.display()
                )));
            }
        }
        self.check_link()?;
        let originals = self.keep_originals(file, &mut |part| on_progress(part * KEEPING))?;
        let new = NewFile::create(&self.path, &[], true)?;
        self.write(&new, &mut |part| {
            on_progress(KEEPING + part * (1.0 - KEEPING))
        })?;
        let mut held = Held {
            changed: self.changed(),
            about: self.about().clone(),
        };
        held.changed
            .retain(|place, _| place.level < self.saved_levels());
        Ok(SavedCopy {
            new,
            held,
            originals,
        })
    }

    /// Fails when the file is a link to one that others belong to. They were not seen when it was opened through the link, and
    /// saving would take them away.
    fn check_link(&self) -> Result<()> {
        if !fs::symlink_metadata(&self.path).is_ok_and(|about| about.is_symlink()) {
            return Ok(());
        }
        let real = fs::canonicalize(&self.path).map_err(cannot)?;
        match (COMPANIONS.iter()).find(|suffix| with_suffix(&real, suffix).exists()) {
            Some(suffix) => Err(Error::new(format!(
                "it is a link to {}, which has {} beside it: open that file itself to edit it",
                real.display(),
                with_suffix(Path::new(real.file_name().unwrap_or_default()), suffix).display()
            ))),
            None => Ok(()),
        }
    }

    fn finish(&mut self, copy: SavedCopy, keep_old: bool) -> Result<Option<PathBuf>> {
        self.check_is_same()?;
        let old = match keep_old {
            true => Some(copy.new.keep_old()?),
            false => None,
        };
        if let Err(error) = copy.new.finish() {
            if let Some(old) = old {
                remove_all(&old);
            }
            return Err(error);
        }
        self.stamp = Stamp::of(&self.path);
        self.in_file = copy.held;
        self.originals.extend(copy.originals);
        Ok(old)
    }

    /// How many levels the file itself holds. Overviews in the folder for temporary files are never written.
    fn saved_levels(&self) -> usize {
        match self.tie {
            Some(_) => 1,
            None => self.pieces.levels.len(),
        }
    }

    /// Copies what the file holds where saving replaces it for the first time, so that it can be undone afterwards.
    fn keep_originals(&self, file: Raster, on_progress: OnProgress) -> Result<Changed> {
        let mut places: Vec<Place> = (self.over_file().into_keys())
            .filter(|place| {
                place.level < self.saved_levels()
                    && !self.in_file.changed.contains_key(place)
                    && !self.originals.contains_key(place)
            })
            .collect();
        if places.is_empty() {
            return Ok(Changed::new());
        }
        places.sort_unstable();
        let mut layers: Vec<Layer> = places.iter().map(|place| place.layer).collect();
        layers.sort_unstable();
        layers.dedup();
        let pieces: HashSet<_> = (places.iter())
            .map(|place| (place.level, place.row, place.column))
            .collect();
        // Named after the files it replaces nothing of: an attempt that failed has deleted its own.
        let name = format!("originals-{}", unique());
        let mut writers = Writers::create(
            self.folder.path(),
            &name,
            &layers,
            &self.pieces,
            pieces.len(),
        )?;
        let reader = Reader::new(file, &self.pieces, Changed::new());
        let mut originals = Changed::new();
        let mut pixels = Vec::new();
        let all = places.len();
        for (done, place) in places.into_iter().enumerate() {
            report(on_progress, done, all)?;
            let window = self.pieces.window(place.level, (place.column, place.row));
            reader.read(place.layer, place.level, window, &mut pixels)?;
            originals.insert(place, writers.write(place, &pixels)?);
        }
        writers.finish()?;
        Ok(originals)
    }

    /// Writes the raster with its edits, and checks the result.
    fn write(&self, new: &NewFile, on_progress: OnProgress) -> Result<()> {
        // Damage that a picture viewer passes over must not get into the result.
        let _damage = Setting::set(STRICT_JPEG, "YES");
        let _mask = Setting::set(c"GDAL_TIFF_INTERNAL_MASK", "YES");
        let file = self.open()?;
        match self.way(&file, file.info().file_size)? {
            Way::Patch => {
                let _threads = leave_one_processor();
                self.copy_file(new, &mut |part| on_progress(part * 0.4))?;
                self.patch(file, new, &mut |part| on_progress(0.4 + part * 0.3))?;
                self.check(new, &mut |part| on_progress(0.7 + part * 0.3))?;
            }
            Way::Anew(way) => {
                drop(file);
                let view = self.view()?;
                let edited = Raster::open_edited(&view)?;
                let options = ConvertOptions {
                    compression: way.compression,
                    layout: way.layout,
                    ..Default::default()
                };
                store_again(&edited, new, &options, self.has_classes, on_progress)?;
                let copy = Raster::open(new.path())?;
                self.check_description(&copy, &edited)?;
            }
        }
        Ok(())
    }

    /// `size` is that of the file in bytes.
    fn way(&self, file: &Raster, size: u64) -> Result<Way> {
        let info = file.info();
        let anew = || {
            let is_rows = info.bands[0].block_size.0 >= info.width && info.width > 512;
            ConvertWay {
                compression: match info.compression.as_deref() {
                    None => Compression::None,
                    Some("LZW") => Compression::Lzw,
                    Some("ZSTD") => Compression::Zstd,
                    // Others are rare or lose detail, and this one loses none.
                    Some(_) => Compression::Deflate,
                },
                layout: match is_cloud_optimized(file) {
                    true => Layout::CloudOptimized,
                    false if is_rows => Layout::Strips,
                    false => Layout::Tiles,
                },
            }
        };
        if info.format != "GeoTIFF" {
            return Ok(Way::Anew(ConvertWay {
                compression: Compression::Deflate,
                layout: Layout::Tiles,
            }));
        }
        let is_jpeg = is_jpeg(file);
        if is_cloud_optimized(file) && !is_jpeg {
            return Ok(Way::Anew(anew()));
        }
        if is_classic(&self.path)? {
            let pieces = self.over_file();
            let written: u64 = (pieces.iter())
                .filter(|(place, _)| place.level < self.saved_levels())
                .map(|(place, piece)| {
                    let window = self.pieces.window(place.level, (place.column, place.row));
                    (window.width * window.height * piece.file.numbers.bytes()) as u64
                })
                .sum();
            if size.saturating_add(written) > MOST_IN_CLASSIC {
                if is_jpeg {
                    return Err(Error::new(
                        "the file would grow beyond 4 GB, the most that this kind of TIFF holds",
                    ));
                }
                check_is_one_image(file)?;
                return Ok(Way::Anew(anew()));
            }
        }
        Ok(Way::Patch)
    }

    /// Copies the file and those that belong to it.
    fn copy_file(&self, new: &NewFile, on_progress: OnProgress) -> Result<()> {
        let mut files = vec![(self.path.clone(), new.path().to_owned())];
        for suffix in COMPANIONS {
            let from = with_suffix(&self.path, suffix);
            if from.exists() {
                files.push((from, with_suffix(new.path(), suffix)));
            }
        }
        let size = |file: &Path| fs::metadata(file).map(|about| about.len());
        let mut all = 0;
        for (from, _) in &files {
            all += size(from).map_err(cannot)?;
        }
        if new.free_space().is_some_and(|free| free < all) {
            return Err(Error::new(format!(
                "the disk has too little space for a copy of the file, which takes {} MB",
                all / 1_000_000
            )));
        }
        let mut buffer = vec![0; 8 * 1024 * 1024];
        let mut done = 0;
        for (from, to) in &files {
            let mut source = File::open(from).map_err(cannot)?;
            let mut copy = File::create_new(to).map_err(cannot)?;
            loop {
                report(
                    on_progress,
                    (done / 1024) as usize,
                    (all / 1024).max(1) as usize,
                )?;
                let count = source.read(&mut buffer).map_err(cannot)?;
                if count == 0 {
                    break;
                }
                copy.write_all(&buffer[..count]).map_err(cannot)?;
                done += count as u64;
            }
            let about = source.metadata().map_err(cannot)?;
            let permissions = about.permissions();
            // A copy of a file that is protected against writing has to be changed all the same.
            if !permissions.readonly() {
                copy.set_permissions(permissions).map_err(cannot)?;
            }
        }
        Ok(())
    }

    /// Writes the description and every block that differs into the copy.
    fn patch(&self, file: Raster, new: &NewFile, on_progress: OnProgress) -> Result<()> {
        let about = self.about();
        let over = self.over_file();
        let had_old_overviews = file.has_old_overviews();
        if !over.is_empty() {
            forget_histograms(&with_suffix(new.path(), ".aux.xml"))?;
        }
        let mut copy = Raster::open_to_change(new.path())?;
        let now = Description::of(&copy)?;
        let transform = file.transform();
        let dataset = copy.dataset_mut();
        about.description.write(dataset, &now)?;
        // It can have been in a file that does not move with the copy.
        if let Some(transform) = transform
            && !same_place(Some(transform), dataset)
        {
            dataset.set_geo_transform(&transform)?;
        }
        if !over.is_empty() {
            forget_statistics(dataset)?;
        }
        let is_new_mask = about.has_mask && !file.info().has_mask;
        if is_new_mask {
            // GDAL loses track of the images in a file when it adds several and changes the first, so each is a step of its own.
            copy = reopen(copy, new)?;
            self.add_mask(&copy)?;
            copy = reopen(copy, new)?;
            if self.masks_overviews(&file)? {
                self.add_masks_of_overviews(&copy)?;
                copy = reopen(copy, new)?;
            }
        }
        let reader = Reader::new(file, &self.pieces, over);
        self.write_blocks(&copy, &reader, is_new_mask, on_progress)?;
        close(copy)?;

        let overviews = with_suffix(new.path(), ".ovr");
        if overviews.exists() && !had_old_overviews {
            // They show what the file holds, so they must not look older.
            (File::options().write(true).open(&overviews))
                .and_then(|file| file.set_modified(SystemTime::now()))
                .map_err(cannot)?;
        }
        Ok(())
    }

    /// Adds a mask that has no pixels yet.
    fn add_mask(&self, copy: &Raster) -> Result<()> {
        /// GDAL's `GMF_PER_DATASET`.
        const ONE_FOR_ALL_BANDS: c_int = 2;
        let dataset = copy.dataset().c_dataset();
        engine::forget_error();
        // SAFETY: the dataset outlives the call.
        succeeded(unsafe { gdal_sys::GDALCreateDatasetMaskBand(dataset, ONE_FOR_ALL_BANDS) })
    }

    /// Gives each overview a mask that has no pixels yet.
    fn add_masks_of_overviews(&self, copy: &Raster) -> Result<()> {
        // With the factors of the overviews there are, this adds nothing but their masks.
        let (width, height) = self.pieces.levels[0];
        let factors: Vec<c_int> = (self.pieces.levels[1..].iter())
            .map(|&(w, h)| {
                let (along, size) = if width >= height {
                    (width, w)
                } else {
                    (height, h)
                };
                (along as f64 / size as f64).round() as c_int
            })
            .collect();
        engine::forget_error();
        // SAFETY: the dataset and the factors outlive the call, which needs no list of bands for all of them.
        succeeded(unsafe {
            gdal_sys::GDALBuildOverviews(
                copy.dataset().c_dataset(),
                c"NONE".as_ptr(),
                factors.len() as c_int,
                factors.as_ptr(),
                0,
                ptr::null(),
                None,
                ptr::null_mut(),
            )
        })
    }

    fn write_blocks(
        &self,
        copy: &Raster,
        reader: &Reader,
        is_new_mask: bool,
        on_progress: OnProgress,
    ) -> Result<()> {
        let groups = self.groups(copy)?;
        let all: usize = groups.iter().map(|group| group.blocks()).sum();
        let mut done = 0;
        let (mut wanted, mut stored) = (Vec::new(), Vec::new());
        for group in &groups {
            let is_new = is_new_mask && group.layers == [Layer::Mask];
            for (_, window) in group.windows() {
                if done % 256 == 0 {
                    report(on_progress, done, all)?;
                }
                done += 1;
                for &layer in &group.layers {
                    if !is_new && !self.is_touched(&reader.changed, group.level, layer, window) {
                        continue;
                    }
                    reader.read(layer, group.level, window, &mut wanted)?;
                    with_layer(copy, layer, group.level, |band| {
                        read_raw(band, window, &mut stored)?;
                        match wanted == stored {
                            // Writing it again would cost space, and detail in a JPEG file.
                            true => Ok(()),
                            false => write_raw(band, window, &wanted),
                        }
                    })?;
                }
            }
        }
        report(on_progress, 1, 1)
    }

    fn is_touched(&self, changed: &Changed, level: usize, layer: Layer, window: Window) -> bool {
        self.pieces.touched(window).any(|(column, row)| {
            changed.contains_key(&Place {
                level,
                row,
                column,
                layer,
            })
        })
    }

    /// The bands and the mask of each level that the file holds, with the blocks they are stored in.
    fn groups(&self, copy: &Raster) -> Result<Vec<Blocks>> {
        let info = copy.info();
        let mut groups = Vec::new();
        for level in 0..self.saved_levels() {
            let mut add = |layers: Vec<Layer>| {
                let (size, block) = with_layer(copy, layers[0], level, |band| {
                    check_block_size(band.block_size())?;
                    Ok((band.size(), band.block_size()))
                })?;
                if size != self.pieces.levels[level] {
                    return Err(Error::new("the copy differs in its overviews"));
                }
                groups.push(Blocks {
                    level,
                    layers,
                    size,
                    block,
                });
                Ok(())
            };
            add((1..=info.bands.len()).map(Layer::Band).collect())?;
            if info.has_mask && (level == 0 || self.masks_overviews(copy)?) {
                add(vec![Layer::Mask])?;
            }
        }
        Ok(groups)
    }

    /// Fails unless the copy holds the edits, and everywhere else what the file holds.
    fn check(&self, new: &NewFile, on_progress: OnProgress) -> Result<()> {
        let unreadable = |error: Error| error.context("the new file cannot be read back");
        let copy = Raster::open(new.path()).map_err(unreadable)?;
        let file = Raster::open(&self.path)?;
        self.check_description(&copy, &file)?;
        let is_jpeg = is_jpeg(&file);
        let reader = Reader::new(self.open()?, &self.pieces, self.over_file());
        let groups = self.groups(&copy)?;
        let all: usize = groups.iter().map(|group| group.blocks()).sum();
        let mut done = 0;
        let (mut wanted, mut stored) = (Vec::new(), Vec::new());
        let mut bytes = Bytes::default();
        for group in &groups {
            let is_mask = group.layers == [Layer::Mask];
            let had_it = !is_mask || file.info().has_mask;
            let mut files = None;
            if had_it {
                files = Some((
                    File::open(holder(&self.path, group.level, is_mask)).map_err(cannot)?,
                    File::open(holder(new.path(), group.level, is_mask)).map_err(cannot)?,
                ));
            }
            for (place, window) in group.windows() {
                if done % 256 == 0 {
                    report(on_progress, done, all)?;
                }
                done += 1;
                for &layer in &group.layers {
                    let is_changed = self.is_touched(&reader.changed, group.level, layer, window);
                    if let (false, Some((old, new))) = (is_changed, &mut files) {
                        let position = |raster: &Raster| {
                            with_layer(raster, layer, group.level, |band| {
                                Ok(stored_at(band, place))
                            })
                        };
                        let (from, to) = (position(&file)?, position(&copy)?);
                        if from == to
                            && match from {
                                // The same bytes in the same place mean the same.
                                Some(range) => bytes.are_same(old, new, range).map_err(cannot)?,
                                None => true,
                            }
                        {
                            continue;
                        }
                    }
                    reader.read(layer, group.level, window, &mut wanted)?;
                    with_layer(&copy, layer, group.level, |band| {
                        read_raw(band, window, &mut stored)
                    })
                    .map_err(unreadable)?;
                    // What JPEG stores is never quite what it was given.
                    if wanted != stored && !(is_jpeg && !is_mask) {
                        return Err(Error::new(format!(
                            "the new file differs in its pixels, in the {} x {} from {}, {}",
                            window.width, window.height, window.x, window.y
                        )));
                    }
                }
            }
        }
        report(on_progress, 1, 1)
    }

    /// `source` is a raster that lies where the copy is to lie.
    fn check_description(&self, copy: &Raster, source: &Raster) -> Result<()> {
        let differs = |what: &str| Err(Error::new(format!("the new file differs in its {what}")));
        let about = self.about();
        if let Some(what) = about.description.difference(&Description::of(copy)?) {
            return differs(what);
        }
        if !same_place(source.transform(), copy.dataset()) {
            return differs("position");
        }
        let (old, new) = (source.info(), copy.info());
        if (old.width, old.height) != (new.width, new.height) {
            return differs("size");
        }
        if about.has_mask && !new.has_mask || old.opacity_band != new.opacity_band {
            return differs("transparency");
        }
        for (old, new) in old.bands.iter().zip(&new.bands) {
            if old.data_type != new.data_type {
                return differs("type of numbers");
            }
            if old.palette != new.palette {
                return differs("colours");
            }
            if old.overviews != new.overviews {
                return differs("overviews");
            }
        }
        Ok(())
    }
}

/// Bands that are stored in the same blocks.
struct Blocks {
    level: usize,
    layers: Vec<Layer>,
    size: (usize, usize),
    block: (usize, usize),
}

impl Blocks {
    fn blocks(&self) -> usize {
        self.size.0.div_ceil(self.block.0) * self.size.1.div_ceil(self.block.1)
    }

    /// The column and row of each block, and its pixels.
    fn windows(&self) -> impl Iterator<Item = ((usize, usize), Window)> {
        let (across, down) = (
            self.size.0.div_ceil(self.block.0),
            self.size.1.div_ceil(self.block.1),
        );
        (0..down).flat_map(move |row| {
            (0..across).map(move |column| {
                let (x, y) = (column * self.block.0, row * self.block.1);
                let window = Window {
                    x,
                    y,
                    width: self.block.0.min(self.size.0 - x),
                    height: self.block.1.min(self.size.1 - y),
                };
                ((column, row), window)
            })
        })
    }
}

/// Compares parts of two files.
#[derive(Default)]
struct Bytes {
    old: Vec<u8>,
    new: Vec<u8>,
}

impl Bytes {
    fn are_same(&mut self, old: &mut File, new: &mut File, range: (u64, u64)) -> io::Result<bool> {
        let (start, mut rest) = range;
        old.seek(SeekFrom::Start(start))?;
        new.seek(SeekFrom::Start(start))?;
        while rest > 0 {
            // The size comes from the file, so no memory is reserved for all of it.
            let count = rest.min(1024 * 1024) as usize;
            self.old.resize(count, 0);
            self.new.resize(count, 0);
            old.read_exact(&mut self.old)?;
            new.read_exact(&mut self.new)?;
            if self.old != self.new {
                return Ok(false);
            }
            rest -= count as u64;
        }
        Ok(true)
    }
}

/// Where a block begins in its file, and its size. `None` for one that the file leaves out, since it is empty.
fn stored_at(band: &RasterBand, (column, row): (usize, usize)) -> Option<(u64, u64)> {
    let number = |what: &str| {
        let item = band.metadata_item(&format!("BLOCK_{what}_{column}_{row}"), "TIFF")?;
        item.parse().ok()
    };
    Some((number("OFFSET")?, number("SIZE")?))
}

/// The file that holds an overview or the mask, which can lie beside the raster.
fn holder(path: &Path, level: usize, is_mask: bool) -> PathBuf {
    let beside = match (is_mask, level) {
        (true, 0) => with_suffix(path, ".msk"),
        (true, _) => with_suffix(path, ".msk.ovr"),
        (false, _) => with_suffix(path, ".ovr"),
    };
    match (is_mask || level > 0) && beside.exists() {
        true => beside,
        false => path.to_owned(),
    }
}

/// Writes what has changed so far.
fn reopen(copy: Raster, new: &NewFile) -> Result<Raster> {
    close(copy)?;
    Raster::open_to_change(new.path())
}

fn close(raster: Raster) -> Result<()> {
    engine::forget_error();
    let closed = raster.close();
    engine::system_error().map_or(closed, Err)
}

pub(crate) fn is_jpeg(file: &Raster) -> bool {
    (file.info().compression.as_deref()).is_some_and(|name| name.contains("JPEG"))
}

fn is_cloud_optimized(file: &Raster) -> bool {
    let layout = file.dataset().metadata_item("LAYOUT", "IMAGE_STRUCTURE");
    file.tie().is_none() && layout.as_deref() == Some("COG")
}

/// Whether the positions in a TIFF file have 32 bits.
fn is_classic(path: &Path) -> Result<bool> {
    let mut start = [0; 4];
    (File::open(path).and_then(|mut file| file.read_exact(&mut start))).map_err(cannot)?;
    Ok(start == *b"II\x2a\0" || start == *b"MM\0\x2a")
}

/// Other programs count the values of a file and keep the result beside it.
fn forget_histograms(about: &Path) -> Result<()> {
    const START: &str = "<Histograms>";
    const END: &str = "</Histograms>";
    let Ok(mut text) = fs::read_to_string(about) else {
        return Ok(());
    };
    let mut is_different = false;
    while let Some(start) = text.find(START)
        && let Some(length) = text[start..].find(END)
    {
        text.replace_range(start..start + length + END.len(), "");
        is_different = true;
    }
    match is_different {
        true => fs::write(about, text).map_err(cannot),
        false => Ok(()),
    }
}

fn remove_all(file: &Path) {
    let _ = fs::remove_file(file);
    for suffix in COMPANIONS {
        let _ = fs::remove_file(with_suffix(file, suffix));
    }
}

/// A number that no other call gets.
fn unique() -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn cannot(error: io::Error) -> Error {
    Error::new(error.to_string())
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use super::*;
    use crate::edit::{Change, Edit, Spot};

    #[test]
    fn a_file_that_would_grow_too_large_for_its_kind_is_written_anew() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sample.tif");
        let ways = |compression: &str| {
            test_files::write_bytes(&path, (600, 600, 1), (0.0, 0.0), 1.0, |_, _, _| 7);
            let stored = folder.path().join("stored.tif");
            let option = format!("COMPRESS={compression}");
            test_files::write_as(&path, "GTiff", &[&option], &stored);
            let file = Raster::open(&stored).unwrap();
            let mut editing = Editing::new(&file).unwrap();
            let edit = Edit {
                spot: Spot::Everywhere,
                bands: Vec::new(),
                change: Change::Values(vec![9.0]),
            };
            (editing.edit(&edit, &mut |_| ControlFlow::Continue(()))).unwrap();
            // The edit changes 360,000 bytes.
            [4_199_640_000, 4_199_640_001].map(|size| editing.way(&file, size).map(Some))
        };
        let [small, large] = ways("LZW");
        assert!(matches!(small, Ok(Some(Way::Patch))));
        let Ok(Some(Way::Anew(way))) = large else {
            panic!("it would not fit");
        };
        assert_eq!(way.compression, Compression::Lzw);
        assert_eq!(way.layout, Layout::Strips);
        let [small, large] = ways("JPEG");
        assert!(matches!(small, Ok(Some(Way::Patch))));
        assert!(large.err().unwrap().to_string().contains("4 GB"));
    }

    #[test]
    fn a_copy_that_is_not_what_it_should_be_is_noticed() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sample.tif");
        test_files::write_bytes(&path, (1300, 900, 1), (0.0, 0.0), 1.0, |x, y, _| {
            (x + y) as u8
        });
        test_files::build_overviews(&path, "AVERAGE", &[2], false);
        let go_on = &mut |_| ControlFlow::Continue(());
        let mut editing = Editing::new(&Raster::open(&path).unwrap()).unwrap();
        let edit = Edit {
            spot: Spot::Pixel { column: 3, row: 4 },
            bands: Vec::new(),
            change: Change::Values(vec![200.0]),
        };
        editing.edit(&edit, go_on).unwrap();
        let spoiled = |spoil: &dyn Fn(&Path)| {
            let copy = editing
                .prepare_save(&mut |_| ControlFlow::Continue(()))
                .unwrap();
            assert!(
                editing
                    .check(&copy.new, &mut |_| ControlFlow::Continue(()))
                    .is_ok()
            );
            spoil(copy.new.path());
            let outcome = editing.check(&copy.new, &mut |_| ControlFlow::Continue(()));
            outcome.unwrap_err().to_string()
        };
        // Where the edit is, where there is none, and in an overview.
        for (level, at) in [(0, (3, 4)), (0, (1200, 800)), (1, (600, 400))] {
            let error = spoiled(&|copy| {
                let copy = Raster::open_to_change(copy).unwrap();
                let pixel = Window {
                    x: at.0,
                    y: at.1,
                    width: 1,
                    height: 1,
                };
                with_layer(&copy, Layer::Band(1), level, |band| {
                    write_raw(band, pixel, &[99])
                })
                .unwrap();
                copy.close().unwrap();
            });
            assert!(error.contains("differs in its pixels"), "{error}");
        }
        let error = spoiled(&|copy| test_files::describe(copy, &[("a", "b")]));
        assert!(error.contains("differs in its metadata"), "{error}");
        let error =
            spoiled(&|copy| test_files::lie_at(copy, 32631, &[5.0, 1.0, 0.0, 0.0, 0.0, -1.0]));
        assert!(error.contains("differs in its position"), "{error}");
    }
}
