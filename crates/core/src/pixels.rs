//! Pixels in the hands of another program: read from a file, and made into a new one.

use std::iter;
use std::path::{Path, PathBuf};

use gdal::Dataset;
use gdal::DriverManager;
use gdal::raster::RasterCreationOptions;

use crate::compute::check_is_exact;
use crate::convert::{
    Compression, ConvertOptions, Layout, STRICT_JPEG, about_making, begin_new, check_room,
    check_storing, store_again,
};
use crate::description::{BandDescription, Description};
use crate::engine::{self, Setting};
use crate::error::{Error, Result};
use crate::job::OnProgress;
use crate::new_file::NewFile;
use crate::numbers::Numbers;
use crate::placed::Affine;
use crate::raster::{
    MAX_PIXELS_PER_READ, Raster, Window, check_block_size, read_raw_resized, write_raw,
};

/// The most bands that a TIFF file can count.
const MOST_BANDS: usize = 65_535;

/// Pixels as a file stores them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub numbers: Numbers,
    /// One band after the other, each row by row from the top. The bytes of a number have the order of this machine.
    pub bytes: Vec<u8>,
}

impl Raster {
    /// Reads part of some bands, counted from 1, as the file stores them. The bands must hold the same kind of number. When the
    /// result has another size than the window, it gets the nearest pixels, from an overview if there is one.
    pub fn read_stored(
        &self,
        bands: &[usize],
        window: Window,
        width: usize,
        height: usize,
    ) -> Result<Stored> {
        self.stored(bands, window, width, height)
            .map_err(|error| self.cannot_read(error))
    }

    fn stored(
        &self,
        bands: &[usize],
        window: Window,
        width: usize,
        height: usize,
    ) -> Result<Stored> {
        let kinds: Vec<Numbers> = (bands.iter())
            .map(|&band| self.numbers_of(band))
            .collect::<Result<_>>()?;
        let Some(&numbers) = kinds.first() else {
            return Err(Error::new("no band is asked for"));
        };
        if kinds.iter().any(|&other| other != numbers) {
            return Err(Error::new(
                "the bands hold different kinds of number: read them one at a time",
            ));
        }
        self.check_part(window, width, height, bands.len())?;
        let mut bytes = Vec::new();
        let mut one = Vec::new();
        for &band in bands {
            let band = self.band(band)?;
            check_block_size(band.block_size())?;
            if bands.len() == 1 {
                read_raw_resized(&band, window, (width, height), &mut bytes)?;
            } else {
                read_raw_resized(&band, window, (width, height), &mut one)?;
                bytes.extend_from_slice(&one);
            }
        }
        Ok(Stored { numbers, bytes })
    }

    /// Reads part of some bands, counted from 1, as what the pixels mean: the scale and offset of the band are applied, and
    /// those without data, or hidden by the file's mask or opacity band, are not a number. One band after the other.
    pub fn read_data(
        &self,
        bands: &[usize],
        window: Window,
        width: usize,
        height: usize,
    ) -> Result<Vec<f64>> {
        self.data(bands, window, width, height)
            .map_err(|error| self.cannot_read(error))
    }

    fn data(
        &self,
        bands: &[usize],
        window: Window,
        width: usize,
        height: usize,
    ) -> Result<Vec<f64>> {
        self.check_part(window, width, height, bands.len())?;
        let opacity_band = self.info().opacity_band;
        let opacity = match bands.iter().any(|band| Some(*band) != opacity_band) {
            true => self.opacity(window, width, height)?,
            false => None,
        };
        let mut data = Vec::with_capacity(bands.len() * width * height);
        for &band in bands {
            let is_large = matches!(self.numbers_of(band)?, Numbers::Int64 | Numbers::UInt64);
            let mut values = self.read(band, window, width, height)?;
            let info = &self.info().bands[band - 1];
            let (scale, offset) = info.conversion;
            for value in &mut values {
                if info.is_missing(*value) {
                    *value = f64::NAN;
                    continue;
                }
                if is_large {
                    check_is_exact(*value)?;
                }
                if (scale, offset) != (1.0, 0.0) {
                    *value = *value * scale + offset;
                }
            }
            // The opacity does not hide itself.
            if let Some(opacity) = opacity.as_ref().filter(|_| Some(band) != opacity_band) {
                for (value, _) in iter::zip(&mut values, opacity).filter(|(_, it)| **it == 0.0) {
                    *value = f64::NAN;
                }
            }
            data.append(&mut values);
        }
        Ok(data)
    }

    fn cannot_read(&self, error: Error) -> Error {
        let path = self.info().path.display();
        about_making(error, format_args!("cannot read {path}"))
    }

    /// The kind of number of a band, counted from 1.
    fn numbers_of(&self, band: usize) -> Result<Numbers> {
        let info = (band.checked_sub(1))
            .and_then(|index| self.info().bands.get(index))
            .ok_or_else(|| Error::new(format!("there is no band {band}")))?;
        Numbers::named(&info.data_type)
            .ok_or_else(|| Error::new(format!("its numbers, {}, cannot be read", info.data_type)))
    }

    fn check_part(&self, window: Window, width: usize, height: usize, bands: usize) -> Result<()> {
        let values = width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(bands));
        if !values.is_some_and(|values| values > 0 && values <= MAX_PIXELS_PER_READ) {
            return Err(Error::new(format!(
                "{width} x {height} pixels of {bands} bands cannot be read at once"
            )));
        }
        let info = self.info();
        match window.lies_in(info.width, info.height) {
            true => Ok(()),
            false => Err(Error::new("the area to read is not inside the raster")),
        }
    }

    /// Where the pixels lie: a pixel at `column` and `row`, counted from 0, has its top left corner at
    /// `[0] + column * [1] + row * [2]` and `[3] + column * [4] + row * [5]`. `None` when the file does not say.
    pub fn position(&self) -> Option<[f64; 6]> {
        self.transform()
    }

    /// The same for a file that holds only this part.
    pub fn position_of(&self, window: Window) -> Option<[f64; 6]> {
        (self.transform()).map(|transform| crate::convert::moved(transform, window))
    }
}

/// What a file that is made from pixels is to be.
#[derive(Debug, Clone)]
pub struct Blank {
    pub width: usize,
    pub height: usize,
    pub numbers: Numbers,
    /// Where the pixels lie, as [`Raster::position`] says it.
    pub position: Option<[f64; 6]>,
    /// With an entry for each band.
    pub about: Description,
    /// The last band says how opaque pixels are.
    pub has_opacity: bool,
    pub compression: Compression,
    pub layout: Layout,
    /// Whether an existing result may be replaced.
    pub overwrite: bool,
}

/// A new file that is given its pixels in parts. It takes its name only in [`NewRaster::finish`], after it was checked: when it
/// is given up before, nothing stays of it.
pub struct NewRaster {
    /// Closed before its folder is deleted, so it comes before `new`.
    dataset: Dataset,
    new: NewFile,
    pixels: PathBuf,
    result: PathBuf,
    blank: Blank,
    /// A part could not be written.
    is_broken: bool,
}

impl NewRaster {
    /// `sources` are files that the pixels come from: the result never replaces one of them.
    pub fn create(result: &Path, blank: Blank, sources: &[&Path]) -> Result<Self> {
        engine::start();
        NewRaster::begin(result, blank, sources).map_err(|error| cannot_write(error, result))
    }

    fn begin(result: &Path, blank: Blank, sources: &[&Path]) -> Result<Self> {
        let bands = blank.about.bands.len();
        if bands == 0 || bands > MOST_BANDS {
            return Err(Error::new(format!(
                "a file can have 1 to {MOST_BANDS} bands"
            )));
        }
        let is_size = |side: usize| side > 0 && i32::try_from(side).is_ok();
        if !is_size(blank.width) || !is_size(blank.height) {
            return Err(Error::new(format!(
                "a file cannot have {} x {} pixels",
                blank.width, blank.height
            )));
        }
        if let Some(position) = blank.position
            && !(position.iter().all(|it| it.is_finite()) && Affine(position).inverse().is_some())
        {
            return Err(Error::new("its position gives the pixels no size"));
        }
        if blank.has_opacity && bands == 1 {
            return Err(Error::new("the only band cannot say how opaque pixels are"));
        }
        let colours = bands - usize::from(blank.has_opacity);
        check_storing(&blank.storing(), Some(blank.numbers), colours, false)?;
        if blank.has_opacity && matches!(blank.compression, Compression::Jpeg { .. }) {
            return Err(Error::new(
                "JPEG cannot hold how opaque pixels are: leave that band out, or choose another compression",
            ));
        }
        let nothing = Description {
            crs: None,
            nodata: None,
            bands: vec![BandDescription::default(); bands],
            metadata: Vec::new(),
        };
        (blank.about).check(&nothing, &vec![Some(blank.numbers); bands])?;

        let new = begin_new(sources, result, blank.overwrite)?;
        let bytes = [blank.height, bands, blank.numbers.bytes()]
            .into_iter()
            .fold(blank.width as u64, |all, it| all.saturating_mul(it as u64));
        let size = (blank.width, blank.height);
        check_room(&new, size, bytes, blank.compression)?;

        let pixels = new.path().with_file_name("geotiffy-pixels");
        let is_photograph = colours == 3 && blank.numbers == Numbers::UInt8;
        // Said for each, since GDAL guesses what three or four bands of 8 bits mean.
        let options = RasterCreationOptions::from_iter([
            "COMPRESS=ZSTD",
            "ZSTD_LEVEL=1",
            "TILED=YES",
            "NUM_THREADS=ALL_CPUS",
            "BIGTIFF=IF_SAFER",
            if is_photograph {
                "PHOTOMETRIC=RGB"
            } else {
                "PHOTOMETRIC=MINISBLACK"
            },
            if blank.has_opacity {
                "ALPHA=YES"
            } else {
                "ALPHA=NO"
            },
        ]);
        let mut dataset = create(&pixels, &blank, &options)?;
        if let Some(position) = &blank.position {
            dataset.set_geo_transform(position)?;
        }
        blank.about.write(&mut dataset, &nothing)?;
        Ok(NewRaster {
            dataset,
            new,
            pixels,
            result: result.to_owned(),
            blank,
            is_broken: false,
        })
    }

    /// Gives a part of a band, counted from 1, its pixels: numbers of the kind that the file has, row by row from the top, whose
    /// bytes have the order of this machine. Fractions that are not a number become the nodata value, if there is one. Pixels
    /// that are never given any hold the nodata value, or 0.
    pub fn write(&mut self, band: usize, window: Window, pixels: &[u8]) -> Result<()> {
        self.put(band, window, pixels)
            .map_err(|error| cannot_write(error, &self.result))
    }

    fn put(&mut self, band: usize, window: Window, pixels: &[u8]) -> Result<()> {
        let blank = &self.blank;
        if band == 0 || band > blank.about.bands.len() {
            return Err(Error::new(format!("there is no band {band}")));
        }
        if !window.lies_in(blank.width, blank.height) {
            return Err(Error::new("the area to write is not inside the raster"));
        }
        let expected = (window.width * window.height).saturating_mul(blank.numbers.bytes());
        if pixels.len() != expected {
            return Err(Error::new(format!(
                "{} x {} pixels of the kind {} take {expected} bytes, and there are {}",
                window.width,
                window.height,
                blank.numbers.name(),
                pixels.len()
            )));
        }
        let marked = (blank.about.nodata).and_then(|nodata| marked(pixels, blank.numbers, nodata));
        let pixels = marked.as_deref().unwrap_or(pixels);
        let written = (self.dataset.rasterband(band).map_err(Error::from))
            .and_then(|band| write_raw(&band, window, pixels));
        self.is_broken |= written.is_err();
        written
    }

    /// Stores the pixels as was asked for, compares every one with what was given, and gives the file its name.
    pub fn finish(self, on_progress: OnProgress) -> Result<()> {
        let result = self.result.clone();
        self.complete(on_progress)
            .map_err(|error| cannot_write(error, &result))
    }

    fn complete(self, on_progress: OnProgress) -> Result<()> {
        if self.is_broken {
            return Err(Error::new("some of its pixels could not be written"));
        }
        engine::forget_error();
        self.dataset.close()?;
        // GDAL can report success on a full disk.
        if let Some(error) = engine::system_error() {
            return Err(error);
        }
        let _damage = Setting::set(STRICT_JPEG, "YES");
        {
            let pixels = Raster::open(&self.pixels)?;
            let has_classes = pixels.seems_classified();
            let options = self.blank.storing();
            store_again(&pixels, &self.new, &options, has_classes, on_progress)?;
        }
        self.new.finish()
    }
}

impl Blank {
    fn storing(&self) -> ConvertOptions {
        ConvertOptions {
            compression: self.compression,
            layout: self.layout,
            ..Default::default()
        }
    }
}

fn cannot_write(error: Error, result: &Path) -> Error {
    about_making(error, format_args!("cannot write {}", result.display()))
}

fn create(path: &Path, blank: &Blank, options: &RasterCreationOptions) -> Result<Dataset> {
    let driver = DriverManager::get_driver_by_name("GTiff")?;
    let (width, height, bands) = (blank.width, blank.height, blank.about.bands.len());
    macro_rules! of {
        ($number:ty) => {
            driver.create_with_band_type_with_options::<$number, _>(
                path, width, height, bands, options,
            )
        };
    }
    engine::forget_error();
    Ok(match blank.numbers {
        Numbers::UInt8 => of!(u8),
        Numbers::UInt16 => of!(u16),
        Numbers::Int16 => of!(i16),
        Numbers::UInt32 => of!(u32),
        Numbers::Int32 => of!(i32),
        Numbers::Float32 => of!(f32),
        Numbers::Float64 => of!(f64),
        Numbers::Int8 => of!(i8),
        Numbers::Int64 => of!(i64),
        Numbers::UInt64 => of!(u64),
    }?)
}

/// The pixels with the nodata value in place of what is not a number. `None` when nothing has to change.
fn marked(pixels: &[u8], numbers: Numbers, nodata: f64) -> Option<Vec<u8>> {
    fn all<const BYTES: usize>(
        pixels: &[u8],
        is_missing: impl Fn([u8; BYTES]) -> bool,
        nodata: [u8; BYTES],
    ) -> Option<Vec<u8>> {
        let first = (pixels.as_chunks().0.iter()).position(|&bytes| is_missing(bytes))?;
        let mut pixels = pixels.to_vec();
        for bytes in &mut pixels.as_chunks_mut().0[first..] {
            if is_missing(*bytes) {
                *bytes = nodata;
            }
        }
        Some(pixels)
    }
    if nodata.is_nan() {
        return None;
    }
    match numbers {
        Numbers::Float32 => {
            let is_missing = |bytes| f32::from_ne_bytes(bytes).is_nan();
            all(pixels, is_missing, (nodata as f32).to_ne_bytes())
        }
        Numbers::Float64 => {
            let is_missing = |bytes| f64::from_ne_bytes(bytes).is_nan();
            all(pixels, is_missing, nodata.to_ne_bytes())
        }
        _ => None,
    }
}
