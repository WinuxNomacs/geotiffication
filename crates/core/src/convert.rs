//! Making a new file from another one: stored in another way, or with other pixels, bands or numbers.

use std::path::Path;

use gdal::raster::RasterBand;
use gdal::{Dataset, Metadata};

use crate::accuracy::{Accuracy, accuracy};
use crate::compute::{Computed, Marking};
use crate::crs::{Conversion, Crs};
use crate::cut::{Cut, Fill, Polygon, Shape};
use crate::engine::Setting;
use crate::error::{Error, Result};
use crate::job::{OnProgress, report};
use crate::new_file::NewFile;
use crate::numbers::Numbers;
use crate::parts::Parts;
use crate::placed::{Affine, Area};
use crate::raster::{BandInfo, Raster, Window, check_block_size, read_raw, value_bytes};
use crate::style::Range;
use crate::translate::{pick, translate, warp};

/// How to store the pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Compression {
    None,
    Lzw,
    #[default]
    Deflate,
    Zstd,
    /// For photographs, with one or three bands of 8 bits. Loses detail: the more, the lower the quality, from 1 to 100.
    Jpeg {
        quality: u8,
    },
    /// For heights and other fractions. No value changes by more than `tolerance`.
    Rounded {
        tolerance: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    /// Squares of pixels: quick to read any part of.
    #[default]
    Tiles,
    /// Rows of pixels, for programs that cannot read tiles.
    Strips,
    /// Tiles with overviews, in an order that suits reading over a network.
    CloudOptimized,
}

/// How a pixel of the result follows from those of the source, when they do not lie on each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resampling {
    /// The nearest one alone, which makes up no new values.
    Nearest,
    Bilinear,
    Cubic,
    /// The mean of all that it covers.
    Average,
    /// The value that most of those have that it covers.
    MostCommon,
}

impl Resampling {
    pub const ALL: [Resampling; 5] = [
        Resampling::Nearest,
        Resampling::Bilinear,
        Resampling::Cubic,
        Resampling::Average,
        Resampling::MostCommon,
    ];

    fn name(self) -> &'static str {
        match self {
            Resampling::Nearest => "near",
            Resampling::Bilinear => "bilinear",
            Resampling::Cubic => "cubic",
            Resampling::Average => "average",
            Resampling::MostCommon => "mode",
        }
    }

    /// Whether it gives values that no pixel of the source has.
    fn mixes(self) -> bool {
        !matches!(self, Resampling::Nearest | Resampling::MostCommon)
    }
}

/// What to do with values that the new kind of number cannot hold.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Fit {
    /// Fail, and say how many there are.
    #[default]
    Refuse,
    /// Store the nearest value that fits.
    CutOff,
    /// Spread a range of values over all that the new kind can hold, from 0 on. Values outside it are cut off. Without a
    /// range, it goes from the lowest to the highest value. The file says how to get the old values back.
    Stretch(Option<Range>),
}

/// What the result is to be. What is not set stays as it is in the source.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ConvertOptions {
    /// The part to keep.
    pub cut: Option<Cut>,
    pub crs: Option<Crs>,
    /// The side of a pixel, in the units of the coordinate system of the result.
    pub pixel_size: Option<f64>,
    /// Without one: the nearest pixel for classes and palettes, the average when pixels become much larger, and bilinear
    /// otherwise.
    pub resampling: Option<Resampling>,
    /// Counted from 1, in the order they are to have. Empty for all. What an opacity band hides stays hidden without it.
    pub bands: Vec<usize>,
    pub numbers: Option<Numbers>,
    pub fit: Fit,
    pub compression: Compression,
    pub layout: Layout,
    /// Whether an existing result may be replaced.
    pub overwrite: bool,
}

/// What a conversion will make, known before it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Outlook {
    pub width: usize,
    pub height: usize,
    pub bands: usize,
    pub pixel_width: f64,
    pub pixel_height: f64,
    /// The size of the pixels before they are compressed.
    pub bytes: u64,
    /// How new pixels are found. `None` when they are those of the source.
    pub resampling: Option<Resampling>,
    /// How accurate the change of coordinate system is in the middle of the result. `None` without such a change.
    pub accuracy: Option<Accuracy>,
}

/// The part of the work that is writing. The rest is checking the result.
const WRITING: f64 = 0.7;

/// From this many times the old size on, new pixels are averages.
const MUCH_LARGER: f64 = 1.5;

/// Pixels of real data hardly ever become this many times smaller.
const MOST_COMPRESSED: u64 = 100;

/// What [`convert`] would make with these options. Reads none or few of the pixels.
pub fn preview(source: &Raster, options: &ConvertOptions) -> Result<Outlook> {
    let plan = Plan::new(source, options)?;
    let mut outlook = plan.outlook();
    if let (Some(old), Some(new)) = (&source.info().crs, &options.crs) {
        let middle = (outlook.width as f64 / 2.0, outlook.height as f64 / 2.0);
        outlook.accuracy = (plan.transform)
            .and_then(|transform| accuracy(new, old, Affine(transform).apply(middle)).ok());
    }
    Ok(outlook)
}

/// Writes a new file made from `source`, and checks it before it takes its name. Where the pixels are only stored in
/// another way, every one is compared with the source.
pub fn convert(
    source: &Raster,
    result: &Path,
    options: &ConvertOptions,
    on_progress: OnProgress,
) -> Result<()> {
    let is_tiff = result.extension().is_some_and(|extension| {
        ["tif", "tiff"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    });
    let new = if is_tiff {
        NewFile::create(result, &[&source.info().path], options.overwrite)
    } else {
        Err(Error::new("its name must end in .tif or .tiff"))
    }
    .map_err(|error| error.context(format_args!("cannot write {}", result.display())))?;

    Plan::new(source, options)
        .and_then(|plan| {
            plan.check_room(&new, options.compression)?;
            plan.write(&new, options, on_progress)
        })
        .and_then(|()| new.finish())
        .map_err(|error| {
            if error.is_cancelled() {
                error
            } else {
                error.context(format_args!(
                    "cannot convert {} to {}",
                    source.info().path.display(),
                    result.display()
                ))
            }
        })
}

/// Only the first image of a file is read, so the others would be lost without a word.
fn check_is_one_image(source: &Raster) -> Result<()> {
    let names = source
        .dataset()
        .metadata_domain("SUBDATASETS")
        .unwrap_or_default();
    let images = names
        .iter()
        .filter(|entry| entry.contains("_NAME="))
        .count();
    if images > 1 {
        return Err(Error::new(format!(
            "it holds {images} images, and only files with one can be converted"
        )));
    }
    Ok(())
}

/// How to get from the source to the result.
struct Plan<'a> {
    source: &'a Raster,
    /// Bands of the source, in the order of the result.
    picked: Vec<usize>,
    /// The pixels of the new grid that are kept, or of the source when it keeps its own.
    window: Window,
    /// Where the top left pixel of the window lies. `None` when the source has no position.
    transform: Option<[f64; 6]>,
    /// Of all bands together.
    pixel_bytes: usize,
    /// `None` when the pixels are only stored in another way.
    computed: Option<Computed<'a>>,
    resampling: Option<Resampling>,
    /// Between two values lies no meaning.
    has_classes: bool,
}

impl<'a> Plan<'a> {
    fn new(source: &'a Raster, options: &ConvertOptions) -> Result<Self> {
        let info = source.info();
        check_is_one_image(source)?;
        for band in &info.bands {
            check_block_size(band.block_size)?;
        }
        let mut picked = picked(&info.bands, &options.bands)?;
        // A band that says how opaque pixels are belongs to the others, unless it is all that is asked for.
        let opacity = info.opacity_band.filter(|band| picked != [*band]);
        let colours: Vec<usize> = (picked.iter().copied())
            .filter(|band| Some(*band) != opacity)
            .collect();
        let first = &info.bands[colours[0] - 1];
        let has_classes = first.palette.is_some() || source.seems_classified();

        // Where the pixels lie.
        let new_crs = match (&info.crs, &options.crs) {
            (Some(own), Some(new)) => Conversion::between(own, new)?.map(|_| new),
            (None, Some(_)) => {
                return Err(Error::new(
                    "the file has no coordinate system, so it cannot be converted to another",
                ));
            }
            _ => None,
        };
        let own_transform = (source.dataset().geo_transform().ok())
            .filter(|transform| Affine(*transform).inverse().is_some());
        if new_crs.is_some() && own_transform.is_none() {
            return Err(Error::new(
                "the file does not say where it lies, so it cannot be converted to another coordinate system",
            ));
        }
        let transform = own_transform.unwrap_or(Affine::UNPLACED.0);
        let own_size = pixel_size(transform);
        if (options.pixel_size).is_some_and(|size| !(size.is_finite() && size > 0.0)) {
            return Err(Error::new("the size of a pixel must be more than 0"));
        }
        let new_size = options.pixel_size.filter(|size| {
            let differs = |own: f64| (size - own).abs() > own * 1e-9;
            new_crs.is_some() || differs(own_size.0) || differs(own_size.1)
        });
        let is_resampled = new_crs.is_some() || new_size.is_some();
        let has_polygons =
            (options.cut.as_ref()).is_some_and(|cut| matches!(cut.shape, Shape::Polygons(_)));

        // What they hold.
        let old_numbers = Numbers::named(&first.data_type);
        let new_numbers = (options.numbers).filter(|numbers| numbers.name() != first.data_type);
        let numbers = new_numbers.or(old_numbers);
        check_compression(options.compression, numbers, colours.len(), first)?;
        let is_stretched = matches!(options.fit, Fit::Stretch(_));
        if is_stretched && numbers.is_some_and(|numbers| !numbers.is_whole()) {
            return Err(Error::new(
                "values can only be stretched over a kind of whole number",
            ));
        }
        let is_jpeg = matches!(options.compression, Compression::Jpeg { .. });
        let keeps_opacity =
            opacity.is_some_and(|band| picked.contains(&band)) && new_numbers.is_none() && !is_jpeg;
        if !keeps_opacity {
            picked.clone_from(&colours);
        }
        let nodata = first.nodata;
        let is_copy = !is_resampled
            && !has_polygons
            && new_numbers.is_none()
            && !is_stretched
            && (opacity.is_none() || keeps_opacity)
            && match options.compression {
                Compression::Jpeg { .. } => nodata.is_none(),
                // Rounding could turn the nodata value into another.
                Compression::Rounded { .. } => nodata.is_none_or(f64::is_nan),
                _ => true,
            };
        let pixel_bytes = match new_numbers {
            Some(numbers) => numbers.bytes() * picked.len(),
            None => (picked.iter())
                .map(|&band| Ok(value_bytes(&source.band(band)?)))
                .sum::<Result<usize>>()?,
        };

        if is_copy {
            let mut window = Window {
                x: 0,
                y: 0,
                width: info.width,
                height: info.height,
            };
            if let Some(cut) = &options.cut {
                let outlines =
                    cut.outlines(info.crs.as_ref(), own_size.0.min(own_size.1) / 10.0)?;
                window = touched(&outlines, transform, (info.width, info.height))?;
            }
            return Ok(Plan {
                source,
                picked,
                window,
                transform: own_transform.map(|transform| moved(transform, window)),
                pixel_bytes,
                computed: None,
                resampling: None,
                has_classes,
            });
        }

        if info.bands.iter().any(BandInfo::is_complex) {
            return Err(Error::new(
                "it holds complex numbers, which can only be copied as they are",
            ));
        }
        // SAFETY: the handle belongs to the source, which outlives the call.
        if unsafe { gdal_sys::GDALGetGCPCount(source.dataset().c_dataset()) } > 0 {
            return Err(Error::new(
                "control points say where it lies, and only a copy with the same pixels keeps them",
            ));
        }
        let Some(numbers) = numbers else {
            return Err(Error::new(format!(
                "its numbers are of the kind {}: choose another kind for the result",
                first.data_type
            )));
        };
        let has_fractions = !old_numbers.is_some_and(Numbers::is_whole);
        let can_miss = info.has_mask
            || opacity.is_some()
            || nodata.is_some()
            || has_fractions
            || has_polygons
            || is_resampled;
        let marking = if !can_miss {
            Marking::None
        } else if keeps_opacity {
            Marking::Opacity
        } else if is_jpeg || info.has_mask || opacity.is_some() {
            Marking::Mask
        } else if matches!(options.compression, Compression::Rounded { .. }) {
            Marking::Nodata(f64::NAN)
        } else if let Some(nodata) = nodata.filter(|&nodata| numbers.holds_nodata(nodata)) {
            Marking::Nodata(nodata)
        } else if numbers.is_whole() {
            Marking::Mask
        } else {
            Marking::Nodata(f64::NAN)
        };

        let (mut grid, mut size) = (transform, (info.width, info.height));
        let (mut resampling, mut warped) = (None, None);
        if is_resampled {
            let warping = Warping {
                source,
                colours: &colours,
                opacity,
                crs: new_crs,
                has_fractions,
            };
            let method = match options.resampling {
                Some(method) if method.mixes() && first.palette.is_some() => {
                    return Err(Error::new(
                        "the values of a palette cannot be mixed: take the nearest or the most common one",
                    ));
                }
                Some(method) => method,
                None if has_classes => Resampling::Nearest,
                None if warping.growth(new_size)? >= MUCH_LARGER => Resampling::Average,
                None => Resampling::Bilinear,
            };
            let (new, chosen) = warping.run(method, new_size)?;
            grid = new.geo_transform()?;
            size = new.raster_size();
            resampling = Some(method);
            warped = Some((new, chosen));
        }

        let mut window = Window {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        };
        let mut fill = None;
        if let Some(cut) = &options.cut {
            let (width, height) = pixel_size(grid);
            let crs = new_crs.or(info.crs.as_ref());
            let outlines = cut.outlines(crs, width.min(height) / 10.0)?;
            window = touched(&outlines, grid, size)?;
            if has_polygons {
                let to_pixels = Affine(grid).inverse().expect("the grid has pixels");
                fill = Some(Fill::new(&outlines, |corner| to_pixels.apply(corner)));
            }
        }
        let transform = own_transform.map(|_| moved(grid, window));
        let crs = match new_crs {
            Some(crs) => Some(crs.reference()?),
            None => source.dataset().spatial_ref().ok(),
        };
        Ok(Plan {
            source,
            window,
            transform,
            pixel_bytes,
            computed: Some(Computed {
                source,
                crs,
                transform,
                window,
                warped,
                picked: picked.clone(),
                colours,
                opacity,
                fill,
                numbers,
                fit: options.fit,
                marking,
            }),
            picked,
            resampling,
            has_classes,
        })
    }

    fn outlook(&self) -> Outlook {
        let Window { width, height, .. } = self.window;
        let (pixel_width, pixel_height) = pixel_size(self.transform.unwrap_or(Affine::UNPLACED.0));
        Outlook {
            width,
            height,
            bands: self.picked.len(),
            pixel_width,
            pixel_height,
            bytes: (width as u64)
                .saturating_mul(height as u64)
                .saturating_mul(self.pixel_bytes as u64),
            resampling: self.resampling,
            accuracy: None,
        }
    }

    /// A tiny pixel size or a faraway coordinate system can ask for far more than a disk holds.
    fn check_room(&self, new: &NewFile, compression: Compression) -> Result<()> {
        let outlook = self.outlook();
        let least = match compression {
            Compression::None => outlook.bytes,
            // A copy does not grow.
            _ if self.computed.is_none() => 0,
            _ => outlook.bytes / MOST_COMPRESSED,
        };
        match new.free_space() {
            Some(free) if least > free => Err(Error::new(format!(
                "the result would have {} x {} pixels, which is more than fits on the disk",
                outlook.width, outlook.height
            ))),
            _ => Ok(()),
        }
    }

    fn write(
        &self,
        new: &NewFile,
        options: &ConvertOptions,
        on_progress: OnProgress,
    ) -> Result<()> {
        // So that the result is one file.
        let _mask = Setting::set(c"GDAL_TIFF_INTERNAL_MASK", "YES");
        let store = Store {
            compression: options.compression,
            layout: options.layout,
            has_classes: self.has_classes,
        };
        let Some(computed) = &self.computed else {
            return self.copy(new.path(), store, on_progress);
        };
        let predictor = || match computed.numbers.is_whole() {
            true => Predictor::Whole,
            false => Predictor::Real,
        };
        if options.layout != Layout::CloudOptimized {
            let settings = store.settings(predictor(), self.picked.len());
            computed.write(new.path(), &settings, &mut |done| {
                on_progress(done * WRITING)
            })?;
            return computed.check(new.path(), &mut |done| {
                on_progress(WRITING + done * (1.0 - WRITING))
            });
        }

        // The order of a cloud-optimized file is known only when all pixels are.
        let path = new.path().with_file_name("geotiffication-pixels");
        let quick = Store {
            compression: Compression::Zstd,
            layout: Layout::Tiles,
            ..store
        };
        let mut settings = quick.settings(predictor(), self.picked.len());
        settings.push("ZSTD_LEVEL=1".into());
        computed.write(&path, &settings, &mut |done| on_progress(done * 0.5))?;
        let pixels = Raster::open(&path)?;
        let as_they_are = ConvertOptions {
            compression: options.compression,
            layout: options.layout,
            ..Default::default()
        };
        let plan = Plan::new(&pixels, &as_they_are)?;
        plan.copy(new.path(), store, &mut |done| on_progress(0.5 + done * 0.5))
    }

    /// Stores the pixels in another way, without changing them.
    fn copy(&self, result: &Path, store: Store, on_progress: OnProgress) -> Result<()> {
        let info = self.source.info();
        let mut arguments = store.arguments(predictor(self.source), self.picked.len());
        let Window {
            x,
            y,
            width,
            height,
        } = self.window;
        let is_whole = (width, height) == (info.width, info.height);
        let has_all = self.picked.iter().copied().eq(1..=info.bands.len());
        if !is_whole {
            arguments.push("-srcwin".into());
            arguments.extend([x, y, width, height].map(|number| number.to_string()));
        }
        if !has_all {
            for band in &self.picked {
                arguments.extend(["-b".to_owned(), band.to_string()]);
            }
        }
        if is_whole
            && has_all
            && store.layout != Layout::CloudOptimized
            && info.bands.iter().any(|band| band.overviews > 0)
        {
            arguments.extend(["-co", "COPY_SRC_OVERVIEWS=YES"].map(String::from));
        }
        translate(self.source.dataset(), result, &arguments, &mut |done| {
            on_progress(done * WRITING)
        })?;
        let copy =
            Raster::open(result).map_err(|error| error.context("the copy cannot be read back"))?;
        self.compare(&copy, store.compression, &mut |done| {
            on_progress(WRITING + done * (1.0 - WRITING))
        })
    }

    /// Fails unless the copy means the same as the source and holds the same pixels.
    fn compare(
        &self,
        copy: &Raster,
        compression: Compression,
        on_progress: OnProgress,
    ) -> Result<()> {
        let source = self.source;
        let (old, new) = (source.info(), copy.info());
        let differs = |what: &str| Err(Error::new(format!("the copy differs in its {what}")));
        let Window { width, height, .. } = self.window;
        if (width, height, self.picked.len()) != (new.width, new.height, new.bands.len()) {
            return differs("size");
        }
        if source.dataset().spatial_ref().ok() != copy.dataset().spatial_ref().ok() {
            return differs("coordinate system");
        }
        if !same_place(self.transform, copy.dataset()) {
            return differs("position");
        }
        let opacity = (old.opacity_band)
            .and_then(|band| self.picked.iter().position(|&picked| picked == band))
            .map(|index| index + 1);
        // On its own, a band of opacity is like any other.
        let is_alone = opacity.is_some() && self.picked.len() == 1;
        if opacity != new.opacity_band && !is_alone || old.has_mask != new.has_mask {
            return differs("transparency");
        }
        for (&number, new) in self.picked.iter().zip(&new.bands) {
            let old = &old.bands[number - 1];
            if old.data_type != new.data_type {
                return differs("type of numbers");
            }
            if old.nodata.map(f64::to_bits) != new.nodata.map(f64::to_bits) {
                return differs("nodata value");
            }
        }

        if matches!(compression, Compression::Jpeg { .. }) {
            return check_blocks(copy, on_progress);
        }
        let tolerance = match compression {
            Compression::Rounded { tolerance } => Some(tolerance),
            _ => None,
        };
        let parts = |number: usize| {
            let block = new.bands[number - 1].block_size;
            Parts::of(new.width, new.height, block)
        };
        let layers = new.bands.len() + usize::from(new.has_mask);
        let all: usize = (1..=layers)
            .map(|layer| parts(layer.min(new.bands.len())).count())
            .sum();
        let mut done = 0;
        for layer in 1..=layers {
            let is_mask = layer > new.bands.len();
            let number = if is_mask { 1 } else { layer };
            let old_band = source.band(self.picked[number - 1])?;
            let new_band = copy.band(number)?;
            let (old_mask, new_mask);
            let (old_band, new_band) = if is_mask {
                (old_mask, new_mask) = (old_band.open_mask_band()?, new_band.open_mask_band()?);
                (&old_mask, &new_mask)
            } else {
                (&old_band, &new_band)
            };
            let comparison = Comparison {
                source: old_band,
                copy: new_band,
                from: (self.window.x, self.window.y),
                tolerance: tolerance.filter(|_| !is_mask),
            };
            comparison.run(&parts(number), &mut || {
                report(on_progress, done, all)?;
                done += 1;
                Ok(())
            })?;
        }
        report(on_progress, 1, 1)
    }
}

/// Reads every block of a new file, for when nothing says what its pixels should be.
pub(crate) fn check_blocks(new: &Raster, on_progress: OnProgress) -> Result<()> {
    match new.check(on_progress)?.damage.first() {
        Some(damage) => Err(Error::new(format!(
            "the new file cannot be read back: {}",
            damage.message
        ))),
        None => Ok(()),
    }
}

/// The bands that are asked for, or all.
fn picked(bands: &[BandInfo], asked: &[usize]) -> Result<Vec<usize>> {
    if bands.is_empty() {
        return Err(Error::new("it holds no bands"));
    }
    if asked.is_empty() {
        return Ok((1..=bands.len()).collect());
    }
    for (index, &band) in asked.iter().enumerate() {
        if band == 0 || band > bands.len() {
            return Err(Error::new(format!("there is no band {band}")));
        }
        if asked[..index].contains(&band) {
            return Err(Error::new(format!("band {band} is named twice")));
        }
    }
    Ok(asked.to_vec())
}

fn check_compression(
    compression: Compression,
    numbers: Option<Numbers>,
    colours: usize,
    first: &BandInfo,
) -> Result<()> {
    let problem = match compression {
        Compression::Jpeg { quality } => {
            if !(1..=100).contains(&quality) {
                "the quality of JPEG goes from 1 to 100"
            } else if numbers != Some(Numbers::UInt8) {
                "JPEG holds whole numbers of 8 bits: choose that kind of number too, or another compression"
            } else if ![1, 3].contains(&colours) {
                "JPEG holds one or three bands: choose some of them, or another compression"
            } else if first.palette.is_some() {
                "JPEG would mix the values of the palette: choose another compression"
            } else {
                return Ok(());
            }
        }
        Compression::Rounded { tolerance } => {
            if !(tolerance.is_finite() && tolerance > 0.0) {
                "the largest change by rounding must be more than 0"
            } else if !matches!(numbers, Some(Numbers::Float32 | Numbers::Float64)) {
                "only fractions can be rounded: choose the numbers Float32 or Float64 too, or another compression"
            } else {
                return Ok(());
            }
        }
        _ => return Ok(()),
    };
    Err(Error::new(problem))
}

/// How the pixels of the source get onto another grid.
struct Warping<'a> {
    source: &'a Raster,
    colours: &'a [usize],
    opacity: Option<usize>,
    /// `None` when it stays the same.
    crs: Option<&'a Crs>,
    has_fractions: bool,
}

impl Warping<'_> {
    /// The source on the new grid, and the raster that reads its bands. The first one is to be closed first.
    fn run(&self, method: Resampling, pixel_size: Option<f64>) -> Result<(Dataset, Dataset)> {
        let info = self.source.info();
        // What hides pixels comes last, where GDAL looks for it. It would pass over a mask beside a nodata value, but not
        // over a band of opacity.
        if self.opacity.is_some() && info.has_mask {
            return Err(Error::new(
                "it has both a mask and an opacity band, which only a copy with the same pixels keeps",
            ));
        }
        let mut arguments = vec!["-mask".to_owned(), "none".to_owned()];
        for band in self.colours.iter().chain(&self.opacity) {
            arguments.extend(["-b".to_owned(), band.to_string()]);
        }
        if info.has_mask {
            arguments.extend(["-b", "mask"].map(String::from));
            let last = self.colours.len() + 1;
            arguments.extend([format!("-colorinterp_{last}"), "alpha".to_owned()]);
        }
        if info.placement.is_none() {
            arguments.push("-a_gt".into());
            arguments.extend(Affine::UNPLACED.0.map(|number| number.to_string()));
        }
        let chosen = pick(self.source.dataset(), &arguments)?;

        let mut arguments = vec!["-r".to_owned(), method.name().to_owned()];
        // From the pixels themselves, since overviews can be made in any way.
        arguments.extend(["-ovr", "NONE", "-wo", "NUM_THREADS=ALL_CPUS"].map(String::from));
        if let Some(crs) = self.crs {
            arguments.extend(["-t_srs".to_owned(), crs.definition()?.to_owned()]);
        }
        if let Some(size) = pixel_size {
            arguments.extend(["-tr".to_owned(), size.to_string(), size.to_string()]);
        }
        // What says which pixels of the new grid hold data.
        let has_nodata = info.bands[self.colours[0] - 1].nodata.is_some();
        let hides = self.opacity.is_some() || info.has_mask;
        if hides {
            arguments.push("-srcalpha".into());
        }
        if hides || !has_nodata && !self.has_fractions {
            arguments.push("-dstalpha".into());
        } else if !has_nodata {
            arguments.extend(["-srcnodata", "nan", "-dstnodata", "nan"].map(String::from));
        }
        let new = warp(&chosen, &arguments)?;
        Ok((new, chosen))
    }

    /// How many times as large as before the sides of pixels become.
    fn growth(&self, pixel_size: Option<f64>) -> Result<f64> {
        let Some(size) = pixel_size else {
            return Ok(1.0);
        };
        // In the units of the result, GDAL's own choice is the size that pixels have now.
        let transform = match self.crs {
            Some(_) => {
                let (natural, _chosen) = self.run(Resampling::Nearest, None)?;
                natural.geo_transform()?
            }
            None => (self.source.dataset().geo_transform()).unwrap_or(Affine::UNPLACED.0),
        };
        let (width, height) = self::pixel_size(transform);
        Ok(size / width.min(height))
    }
}

/// The pixels of a grid that the outlines touch.
fn touched(
    outlines: &[Polygon],
    grid: [f64; 6],
    (width, height): (usize, usize),
) -> Result<Window> {
    /// An edge between two pixels is rarely exact.
    const NEARLY: f64 = 1e-4;
    let outside = || Error::new("the area to keep lies outside the file");
    let to_pixels = Affine(grid).inverse().ok_or_else(outside)?;
    let corners = outlines.iter().flatten().flatten();
    let seen = Area::around(corners.map(|&corner| to_pixels.apply(corner))).ok_or_else(outside)?;
    let along = |from: f64, to: f64, whole: usize| {
        let start = (from + NEARLY).floor().clamp(0.0, whole as f64) as usize;
        let end = (to - NEARLY).ceil().clamp(0.0, whole as f64) as usize;
        (end > start).then(|| (start, end - start))
    };
    let (x, width) = along(seen.west, seen.east, width).ok_or_else(outside)?;
    let (y, height) = along(seen.south, seen.north, height).ok_or_else(outside)?;
    Ok(Window {
        x,
        y,
        width,
        height,
    })
}

/// The grid with its top left corner at that of the window.
fn moved(grid: [f64; 6], window: Window) -> [f64; 6] {
    let corner = Affine(grid).apply((window.x as f64, window.y as f64));
    [corner.0, grid[1], grid[2], corner.1, grid[4], grid[5]]
}

fn pixel_size(grid: [f64; 6]) -> (f64, f64) {
    (grid[1].hypot(grid[4]), grid[2].hypot(grid[5]))
}

/// How to write the file.
#[derive(Clone, Copy)]
struct Store {
    compression: Compression,
    layout: Layout,
    has_classes: bool,
}

impl Store {
    /// For `translate`.
    fn arguments(self, predictor: Predictor, bands: usize) -> Vec<String> {
        let format = match self.layout {
            Layout::CloudOptimized => "COG",
            _ => "GTiff",
        };
        let mut arguments = vec!["-of".to_owned(), format.to_owned()];
        for setting in self.settings(predictor, bands) {
            arguments.extend(["-co".to_owned(), setting]);
        }
        arguments
    }

    /// GDAL's creation options.
    fn settings(self, predictor: Predictor, bands: usize) -> Vec<String> {
        let cloud_optimized = self.layout == Layout::CloudOptimized;
        let compression = match self.compression {
            Compression::None => "NONE",
            Compression::Lzw => "LZW",
            Compression::Deflate => "DEFLATE",
            Compression::Zstd => "ZSTD",
            Compression::Jpeg { .. } => "JPEG",
            Compression::Rounded { .. } => "LERC_DEFLATE",
        };
        let mut settings = vec![
            format!("COMPRESS={compression}"),
            "NUM_THREADS=ALL_CPUS".into(),
            // More than 4 GB needs a newer kind of TIFF, and the compressed size is not known in advance.
            "BIGTIFF=IF_SAFER".into(),
        ];
        match self.compression {
            Compression::None => {}
            // Storing differences between neighbours makes the file much smaller.
            Compression::Lzw | Compression::Deflate | Compression::Zstd => {
                settings.push(format!(
                    "PREDICTOR={}",
                    match (predictor, cloud_optimized) {
                        (Predictor::None, false) => "1",
                        (Predictor::None, true) => "NO",
                        (Predictor::Whole, false) => "2",
                        (Predictor::Whole, true) => "STANDARD",
                        (Predictor::Real, false) => "3",
                        (Predictor::Real, true) => "FLOATING_POINT",
                    }
                ));
            }
            Compression::Jpeg { quality } if cloud_optimized => {
                settings.push(format!("QUALITY={quality}"));
            }
            Compression::Jpeg { quality } => {
                settings.push(format!("JPEG_QUALITY={quality}"));
                if bands == 3 {
                    settings.push("PHOTOMETRIC=YCBCR".into());
                }
            }
            Compression::Rounded { tolerance } => {
                settings.push(format!("MAX_Z_ERROR={tolerance}"));
            }
        }
        match self.layout {
            Layout::Tiles => settings.push("TILED=YES".into()),
            Layout::Strips => {}
            Layout::CloudOptimized => {
                let method = if self.has_classes {
                    "NEAREST"
                } else {
                    "AVERAGE"
                };
                settings.push(format!("OVERVIEW_RESAMPLING={method}"));
            }
        }
        settings
    }
}

/// How TIFF stores the difference between neighbours.
pub(crate) enum Predictor {
    None,
    Whole,
    Real,
}

/// None where TIFF does not allow the others: complex numbers, and whole numbers of an odd size.
pub(crate) fn predictor(source: &Raster) -> Predictor {
    let bands = 1..=source.info().bands.len();
    let odd_size = bands.clone().any(|number| {
        source
            .band(number)
            .is_ok_and(|band| band.metadata_item("NBITS", "IMAGE_STRUCTURE").is_some())
    });
    let types = || source.info().bands.iter();
    if odd_size || types().any(|band| band.is_complex()) {
        Predictor::None
    } else if types().any(|band| band.data_type.starts_with("Float")) {
        Predictor::Real
    } else {
        Predictor::Whole
    }
}

/// Two bands that should hold the same.
struct Comparison<'a> {
    source: &'a RasterBand<'a>,
    copy: &'a RasterBand<'a>,
    /// The pixel of the source that is the first one of the copy.
    from: (usize, usize),
    /// How far values may lie apart. Without one, they are the same bytes.
    tolerance: Option<f64>,
}

impl Comparison<'_> {
    fn run(&self, parts: &Parts, before_each: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        let (mut old, mut new) = (Vec::new(), Vec::new());
        let unreadable = |error: Error| error.context("the copy cannot be read back");
        for window in parts.windows() {
            before_each()?;
            let from = Window {
                x: window.x + self.from.0,
                y: window.y + self.from.1,
                ..window
            };
            let is_same = match self.tolerance {
                None => {
                    read_raw(self.source, from, &mut old)?;
                    read_raw(self.copy, window, &mut new).map_err(unreadable)?;
                    old == new
                }
                Some(tolerance) => {
                    let old = read_values(self.source, from)?;
                    let new = read_values(self.copy, window).map_err(unreadable)?;
                    old.iter().zip(&new).all(|(&old, &new)| {
                        // The last digit of a number of 32 bits is not exact either.
                        let most = tolerance * 1.0001 + old.abs() * f64::from(f32::EPSILON);
                        old == new || old.is_nan() && new.is_nan() || (old - new).abs() <= most
                    })
                }
            };
            if !is_same {
                return Err(Error::new(format!(
                    "the copy differs in its pixels, in the {} x {} from {}, {}",
                    window.width, window.height, window.x, window.y
                )));
            }
        }
        Ok(())
    }
}

fn read_values(band: &RasterBand, window: Window) -> Result<Vec<f64>> {
    let size = (window.width, window.height);
    let corner = (window.x as isize, window.y as isize);
    Ok(band
        .read_as::<f64>(corner, size, size, None)?
        .into_shape_and_vec()
        .1)
}

/// Within a millionth of a pixel: the file may hold the position in another form.
pub(crate) fn same_place(expected: Option<[f64; 6]>, copy: &Dataset) -> bool {
    match (expected, copy.geo_transform()) {
        (Some(old), Ok(new)) => {
            let pixel = old[1].abs() + old[2].abs() + old[4].abs() + old[5].abs();
            old.iter()
                .zip(&new)
                .all(|(old, new)| (old - new).abs() <= pixel * 1e-6)
        }
        (old, new) => old.is_none() && new.is_err(),
    }
}
