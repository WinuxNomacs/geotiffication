//! Pixels that differ from those in a file. They are kept in temporary files, as whole pieces of the raster and of its
//! overviews, so that the file itself is only read.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CString, c_int};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gdal::raster::RasterBand;
use gdal::{Dataset, DriverManager};

use crate::engine;
use crate::error::{Error, Result};
use crate::numbers::Numbers;
use crate::raster::{MAX_BLOCK_BYTES, Raster, Window, check_block_size, read_raw, write_raw};
use crate::translate::name_of;

/// The shortest side of a piece, in pixels, and the longest one, which keeps the memory that editing takes small.
const SHORTEST: usize = 512;
const LONGEST: usize = 4096;

/// The most pieces a raster is divided into, unless it is huge. Every one that has changed takes time when the raster is
/// opened.
const MOST_PIECES: usize = 4096;

/// Files with pieces that are open at the same time.
const MOST_OPEN: usize = 100;

/// What a pixel has a value of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Layer {
    /// Counted from 1.
    Band(usize),
    /// 0 where a pixel is hidden, and 255 where it is not.
    Mask,
}

/// Which piece of which raster: the file's own, which is level 0, or one of its overviews.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Place {
    pub(crate) level: usize,
    pub(crate) row: usize,
    pub(crate) column: usize,
    pub(crate) layer: Layer,
}

/// How a raster and its overviews are divided.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pieces {
    /// The width and height of the raster, and then of each overview.
    pub(crate) levels: Vec<(usize, usize)>,
    /// Of each piece, except the last ones of a row or a column.
    pub(crate) size: (usize, usize),
    /// The kind of number of each band. `None` for one whose pixels cannot be changed.
    pub(crate) numbers: Vec<Option<Numbers>>,
}

/// The pixels of one piece, which never change.
#[derive(Debug, Clone)]
pub(crate) struct Piece {
    pub(crate) file: Arc<PieceFile>,
    /// Counted from 1.
    pub(crate) band: usize,
    /// How many pieces lie above it in the file.
    pub(crate) slot: usize,
}

impl PartialEq for Piece {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.file, &other.file) && (self.band, self.slot) == (other.band, other.slot)
    }
}

pub(crate) type Changed = HashMap<Place, Piece>;

/// A file with pieces. It is deleted when nothing uses it any more.
#[derive(Debug)]
pub(crate) struct PieceFile {
    pub(crate) path: PathBuf,
    pub(crate) size: (usize, usize),
    pub(crate) numbers: Numbers,
}

impl Drop for PieceFile {
    fn drop(&mut self) {
        // What stays goes with the folder.
        let _ = fs::remove_file(&self.path);
    }
}

impl Pieces {
    pub(crate) fn of(raster: &Raster) -> Result<Self> {
        let info = raster.info();
        let count = info.bands.iter().map(|band| band.overviews).min();
        let mut levels = vec![(info.width, info.height)];
        for overview in 0..count.unwrap_or(0) {
            levels.push(raster.band(1)?.overview(overview)?.size());
        }
        let mut side = SHORTEST;
        while info
            .width
            .div_ceil(side)
            .saturating_mul(info.height.div_ceil(side))
            > MOST_PIECES
            && side < LONGEST
        {
            side *= 2;
        }
        Ok(Pieces {
            levels,
            size: (side.min(info.width), side.min(info.height)),
            numbers: (info.bands.iter())
                .map(|band| Numbers::named(&band.data_type))
                .collect(),
        })
    }

    pub(crate) fn numbers(&self, layer: Layer) -> Result<Numbers> {
        match layer {
            Layer::Mask => Ok(Numbers::UInt8),
            Layer::Band(band) => self.numbers[band - 1]
                .ok_or_else(|| Error::new("pixels with this kind of number cannot be changed")),
        }
    }

    /// The pixels of a piece.
    pub(crate) fn window(&self, level: usize, (column, row): (usize, usize)) -> Window {
        let (width, height) = self.levels[level];
        let (x, y) = (column * self.size.0, row * self.size.1);
        Window {
            x,
            y,
            width: self.size.0.min(width - x),
            height: self.size.1.min(height - y),
        }
    }

    /// The columns and rows of the pieces that a window touches, one row after the other.
    pub(crate) fn touched(&self, window: Window) -> impl Iterator<Item = (usize, usize)> + use<> {
        let along = |start: usize, length: usize, side: usize| {
            start / side..(start + length).div_ceil(side)
        };
        let columns = along(window.x, window.width, self.size.0);
        along(window.y, window.height, self.size.1)
            .flat_map(move |row| columns.clone().map(move |column| (column, row)))
    }
}

/// Reads a raster as it is with some of its pieces replaced.
pub(crate) struct Reader<'a> {
    pub(crate) file: Raster,
    pub(crate) pieces: &'a Pieces,
    pub(crate) changed: Changed,
    open: RefCell<HashMap<PathBuf, Rc<Dataset>>>,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(file: Raster, pieces: &'a Pieces, changed: Changed) -> Self {
        Reader {
            file,
            pieces,
            changed,
            open: RefCell::default(),
        }
    }

    /// Pixels as the file stores them, into `pixels`, which is resized to fit.
    pub(crate) fn read(
        &self,
        layer: Layer,
        level: usize,
        window: Window,
        pixels: &mut Vec<u8>,
    ) -> Result<()> {
        let mut pieces = (self.pieces.touched(window))
            .filter_map(|(column, row)| {
                let place = Place {
                    level,
                    row,
                    column,
                    layer,
                };
                let piece = self.changed.get(&place)?;
                let whole = self.pieces.window(level, (column, row));
                Some((piece, whole, whole.overlap(window)?))
            })
            .peekable();
        if let Some(&(piece, whole, shared)) = pieces.peek()
            && shared == window
        {
            return self.read_piece(piece, whole, shared, pixels);
        }
        self.read_file(layer, level, window, pixels)?;
        let bytes = pixels.len() / (window.width * window.height);
        let mut own = Vec::new();
        for (piece, whole, shared) in pieces {
            self.read_piece(piece, whole, shared, &mut own)?;
            let rows = own.chunks_exact(shared.width * bytes);
            for (line, row) in rows.enumerate() {
                let start = (shared.y - window.y + line) * window.width + shared.x - window.x;
                pixels[start * bytes..][..row.len()].copy_from_slice(row);
            }
        }
        Ok(())
    }

    pub(crate) fn values(
        &self,
        layer: Layer,
        level: usize,
        window: Window,
        pixels: &mut Vec<u8>,
        values: &mut Vec<f64>,
    ) -> Result<()> {
        let numbers = self.pieces.numbers(layer)?;
        self.read(layer, level, window, pixels)?;
        numbers.values(pixels, values);
        Ok(())
    }

    /// `whole` is where the piece lies, and `part` what is read of it.
    fn read_piece(
        &self,
        piece: &Piece,
        whole: Window,
        part: Window,
        pixels: &mut Vec<u8>,
    ) -> Result<()> {
        let known = self.open.borrow().get(&piece.file.path).cloned();
        let dataset = match known {
            Some(dataset) => dataset,
            None => {
                let mut open = self.open.borrow_mut();
                if open.len() >= MOST_OPEN {
                    // All but the one being written, which something else uses too.
                    open.retain(|_, dataset| Rc::strong_count(dataset) > 1);
                }
                let dataset = Rc::new(Dataset::open(&piece.file.path)?);
                open.insert(piece.file.path.clone(), dataset.clone());
                dataset
            }
        };
        let from = Window {
            x: part.x - whole.x,
            y: piece.slot * self.pieces.size.1 + part.y - whole.y,
            ..part
        };
        read_raw(&dataset.rasterband(piece.band)?, from, pixels)
    }

    fn read_file(
        &self,
        layer: Layer,
        level: usize,
        window: Window,
        pixels: &mut Vec<u8>,
    ) -> Result<()> {
        if layer == Layer::Mask && !self.file.info().has_mask {
            pixels.clear();
            pixels.resize(window.width * window.height, u8::MAX);
            return Ok(());
        }
        with_layer(&self.file, layer, level, |band| {
            check_block_size(band.block_size())?;
            read_raw(band, window, pixels)
        })
    }
}

/// Finds the band of GDAL's that holds a layer.
pub(crate) fn with_layer<T>(
    raster: &Raster,
    layer: Layer,
    level: usize,
    work: impl FnOnce(&RasterBand) -> Result<T>,
) -> Result<T> {
    let band = match layer {
        Layer::Band(band) => raster.band(band)?,
        Layer::Mask => raster.band(1)?,
    };
    match (layer, level) {
        (Layer::Band(_), 0) => work(&band),
        (Layer::Band(_), _) => work(&band.overview(level - 1)?),
        (Layer::Mask, 0) => work(&band.open_mask_band()?),
        (Layer::Mask, _) => work(&band.open_mask_band()?.overview(level - 1)?),
    }
}

/// A file with pieces that is being written.
pub(crate) struct PieceWriter {
    file: Arc<PieceFile>,
    dataset: Rc<Dataset>,
    /// In the order of the bands of the file.
    layers: Vec<Layer>,
    pieces: Pieces,
    slots: HashMap<(usize, usize, usize), usize>,
}

impl PieceWriter {
    /// For these layers, which hold the same kind of number, with at most `most` pieces of each.
    fn create(
        path: PathBuf,
        layers: Vec<Layer>,
        numbers: Numbers,
        pieces: &Pieces,
        most: usize,
    ) -> Result<Self> {
        let (width, height) = pieces.size;
        let too_large = || Error::new("the raster is too large to edit");
        if (width.checked_mul(height)).is_none_or(|pixels| pixels > MAX_BLOCK_BYTES / 8) {
            return Err(too_large());
        }
        let size = (width, height.checked_mul(most).ok_or_else(too_large)?);
        let number = |value: usize| c_int::try_from(value).map_err(|_| too_large());
        let name = name_of(&path)?;
        let predictor = if numbers.is_whole() { 2 } else { 3 };
        let settings = [
            "TILED=YES".to_owned(),
            "SPARSE_OK=TRUE".into(),
            "INTERLEAVE=BAND".into(),
            "COMPRESS=ZSTD".into(),
            "ZSTD_LEVEL=1".into(),
            format!("PREDICTOR={predictor}"),
            "NUM_THREADS=ALL_CPUS".into(),
            "BIGTIFF=IF_SAFER".into(),
        ];
        let mut options = gdal::cpl::CslStringList::new();
        for setting in &settings {
            options.add_string(setting)?;
        }
        let driver = DriverManager::get_driver_by_name("GTiff")?;
        let data_type = CString::new(numbers.name()).expect("a name holds no zero");
        engine::forget_error();
        // SAFETY: the driver, the name and the options outlive the call, which copies what it keeps. The new dataset has no
        // other owner.
        let dataset = unsafe {
            let dataset = gdal_sys::GDALCreate(
                driver.c_driver(),
                name.as_ptr(),
                number(size.0)?,
                number(size.1)?,
                number(layers.len())?,
                gdal_sys::GDALGetDataTypeByName(data_type.as_ptr()),
                options.as_ptr(),
            );
            if dataset.is_null() {
                return Err(engine::last_error().context("cannot write temporary files"));
            }
            Dataset::from_c_dataset(dataset)
        };
        Ok(PieceWriter {
            file: Arc::new(PieceFile {
                path,
                size,
                numbers,
            }),
            dataset: Rc::new(dataset),
            layers,
            pieces: pieces.clone(),
            slots: HashMap::new(),
        })
    }

    fn write(&mut self, place: Place, pixels: &[u8]) -> Result<Piece> {
        let next = self.slots.len();
        let at = (place.level, place.column, place.row);
        let slot = *self.slots.entry(at).or_insert(next);
        let band = (self.layers.iter().position(|layer| *layer == place.layer))
            .expect("the file is for this layer")
            + 1;
        let whole = (self.pieces).window(place.level, (place.column, place.row));
        let to = Window {
            x: 0,
            y: slot * self.pieces.size.1,
            ..whole
        };
        write_raw(&self.dataset.rasterband(band)?, to, pixels).map_err(cannot_keep)?;
        Ok(Piece {
            file: self.file.clone(),
            band,
            slot,
        })
    }
}

fn cannot_keep(error: Error) -> Error {
    error.context("cannot write temporary files")
}

/// Writes the pieces of one change, in a file for each kind of number. What has been written can be read at once.
pub(crate) struct Writers {
    list: Vec<PieceWriter>,
}

impl Writers {
    /// `name` is that of the files, which get a number and an ending. At most `most` pieces of each layer follow.
    pub(crate) fn create(
        folder: &Path,
        name: &str,
        layers: &[Layer],
        pieces: &Pieces,
        most: usize,
    ) -> Result<Self> {
        let mut kinds: Vec<(Numbers, Vec<Layer>)> = Vec::new();
        for &layer in layers {
            let numbers = pieces.numbers(layer)?;
            match kinds.iter_mut().find(|kind| kind.0 == numbers) {
                Some(kind) => kind.1.push(layer),
                None => kinds.push((numbers, vec![layer])),
            }
        }
        let list = (kinds.into_iter().enumerate())
            .map(|(index, (numbers, layers))| {
                let path = folder.join(format!("{name}-{index}.tif"));
                PieceWriter::create(path, layers, numbers, pieces, most.max(1))
            })
            .collect::<Result<_>>()?;
        Ok(Writers { list })
    }

    /// Lets the reader use these files while they are written.
    pub(crate) fn show(&self, reader: &Reader) {
        for writer in &self.list {
            (reader.open.borrow_mut()).insert(writer.file.path.clone(), writer.dataset.clone());
        }
    }

    pub(crate) fn write(&mut self, place: Place, pixels: &[u8]) -> Result<Piece> {
        (self.list.iter_mut())
            .find(|writer| writer.layers.contains(&place.layer))
            .expect("there is a file for each layer")
            .write(place, pixels)
    }

    /// Completes the files. A full disk may show only here. No reader may use them any more.
    pub(crate) fn finish(self) -> Result<()> {
        for writer in self.list {
            let dataset = Rc::into_inner(writer.dataset).expect("nothing else uses the file");
            engine::forget_error();
            let closed = dataset.close().map_err(Error::from);
            engine::system_error()
                .map_or(closed, Err)
                .map_err(cannot_keep)?;
        }
        Ok(())
    }
}
