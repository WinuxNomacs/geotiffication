use std::any::Any;
use std::ffi::{CString, c_char, c_int, c_void};
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;
use std::ptr;

use gdal::Metadata;
use gdal::raster::RasterBand;

use crate::engine;
use crate::error::{Error, Result};
use crate::job::{OnProgress, report};
use crate::new_file::NewFile;
use crate::parts::Parts;
use crate::raster::{Raster, check_block_size, read_raw};

/// How to store the pixels. Every choice keeps them exactly as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    None,
    Lzw,
    Deflate,
    Zstd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// Squares of pixels: quick to read any part of.
    Tiles,
    /// Rows of pixels, for programs that cannot read tiles.
    Strips,
    /// Tiles with overviews, in an order that suits reading over a network.
    CloudOptimized,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConvertOptions {
    pub compression: Compression,
    pub layout: Layout,
    /// Whether an existing result may be replaced.
    pub overwrite: bool,
}

/// The part of the work that is writing. The rest is comparing the result with the source.
const WRITING: f64 = 0.7;

/// Writes a copy of `source` that is stored in another way, and compares every pixel with the source before the copy
/// takes its name.
pub fn convert(
    source: &Raster,
    result: &Path,
    options: ConvertOptions,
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
    check_is_one_image(source)?;
    for band in &source.info().bands {
        check_block_size(band.block_size)?;
    }

    translate(source, new.path(), options, &mut |done| {
        on_progress(done * WRITING)
    })
    .and_then(|()| {
        let copy = Raster::open(new.path())
            .map_err(|error| error.context("the copy cannot be read back"))?;
        compare(source, &copy, &mut |done| {
            on_progress(WRITING + done * (1.0 - WRITING))
        })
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
            "{} holds {images} images, and only files with one can be converted",
            source.info().path.display()
        )));
    }
    Ok(())
}

fn translate(
    source: &Raster,
    result: &Path,
    options: ConvertOptions,
    on_progress: OnProgress,
) -> Result<()> {
    let name = result
        .to_str()
        .and_then(|name| CString::new(name).ok())
        .ok_or_else(|| Error::new("its name cannot be written as text"))?;
    let arguments: Vec<CString> = arguments(source, options)
        .into_iter()
        .map(|argument| CString::new(argument).expect("no argument holds a zero"))
        .collect();
    let mut pointers: Vec<*mut c_char> = arguments
        .iter()
        .map(|argument| argument.as_ptr().cast_mut())
        .chain([ptr::null_mut()])
        .collect();
    let mut watcher = Watcher {
        on_progress,
        cancelled: false,
        panic: None,
    };

    engine::forget_error();
    // SAFETY: the arguments end with a null pointer, and they, the name and the watcher outlive the calls that use them.
    // GDAL does not change the arguments, though its signature allows it. The options are freed once, and the new
    // dataset is closed once.
    let written = unsafe {
        let options = gdal_sys::GDALTranslateOptionsNew(pointers.as_mut_ptr(), ptr::null_mut());
        if options.is_null() {
            return Err(engine::last_error());
        }
        gdal_sys::GDALTranslateOptionsSetProgress(
            options,
            Some(watch),
            ptr::from_mut(&mut watcher).cast(),
        );
        let dataset = gdal_sys::GDALTranslate(
            name.as_ptr(),
            source.dataset().c_dataset(),
            options,
            ptr::null_mut(),
        );
        gdal_sys::GDALTranslateOptionsFree(options);
        // Closing writes what is still in memory, so a full disk may show only here.
        !dataset.is_null() && gdal_sys::GDALClose(dataset) == gdal_sys::CPLErr::CE_None
    };
    if let Some(panic) = watcher.panic {
        resume_unwind(panic);
    }
    if watcher.cancelled {
        Err(Error::cancelled())
    } else if written {
        engine::system_error().map_or(Ok(()), Err)
    } else {
        Err(engine::last_error())
    }
}

struct Watcher<'a> {
    on_progress: OnProgress<'a>,
    cancelled: bool,
    panic: Option<Box<dyn Any + Send>>,
}

/// Called by GDAL, which stops when the answer is 0.
unsafe extern "C" fn watch(done: f64, _message: *const c_char, watcher: *mut c_void) -> c_int {
    // SAFETY: the pointer is the watcher given to GDAL in `translate`, which nothing else uses meanwhile.
    let watcher = unsafe { &mut *watcher.cast::<Watcher>() };
    // A panic must not travel through C++.
    let answer = catch_unwind(AssertUnwindSafe(|| (watcher.on_progress)(done)));
    match answer {
        Ok(ControlFlow::Continue(())) => return 1,
        Ok(ControlFlow::Break(())) => watcher.cancelled = true,
        Err(panic) => watcher.panic = Some(panic),
    }
    0
}

fn arguments(source: &Raster, options: ConvertOptions) -> Vec<String> {
    let cloud_optimized = options.layout == Layout::CloudOptimized;
    let compression = match options.compression {
        Compression::None => "NONE",
        Compression::Lzw => "LZW",
        Compression::Deflate => "DEFLATE",
        Compression::Zstd => "ZSTD",
    };
    let mut settings = vec![
        format!("COMPRESS={compression}"),
        "NUM_THREADS=ALL_CPUS".into(),
        // More than 4 GB needs a newer kind of TIFF, and the compressed size is not known in advance.
        "BIGTIFF=IF_SAFER".into(),
    ];
    // Storing differences between neighbours makes the file much smaller.
    let has_predictor = options.compression != Compression::None;
    if has_predictor {
        settings.push(format!(
            "PREDICTOR={}",
            match (predictor(source), cloud_optimized) {
                (Predictor::None, false) => "1",
                (Predictor::None, true) => "NO",
                (Predictor::Whole, false) => "2",
                (Predictor::Whole, true) => "STANDARD",
                (Predictor::Real, false) => "3",
                (Predictor::Real, true) => "FLOATING_POINT",
            }
        ));
    }
    if !cloud_optimized {
        if options.layout == Layout::Tiles {
            settings.push("TILED=YES".into());
        }
        if source.info().bands.iter().any(|band| band.overviews > 0) {
            settings.push("COPY_SRC_OVERVIEWS=YES".into());
        }
    }
    let format = if cloud_optimized { "COG" } else { "GTiff" };
    let mut arguments = vec!["-of".to_owned(), format.to_owned()];
    for setting in settings {
        arguments.extend(["-co".to_owned(), setting]);
    }
    arguments
}

/// How TIFF stores the difference between neighbours.
enum Predictor {
    None,
    Whole,
    Real,
}

/// None where TIFF does not allow the others: complex numbers, and whole numbers of an odd size.
fn predictor(source: &Raster) -> Predictor {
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

/// Fails unless the copy means the same as the source and holds the same pixels.
fn compare(source: &Raster, copy: &Raster, on_progress: OnProgress) -> Result<()> {
    let (old, new) = (source.info(), copy.info());
    let differs = |what: &str| Err(Error::new(format!("the copy differs in its {what}")));
    if (old.width, old.height, old.bands.len()) != (new.width, new.height, new.bands.len()) {
        return differs("size");
    }
    if source.dataset().spatial_ref().ok() != copy.dataset().spatial_ref().ok() {
        return differs("coordinate system");
    }
    if !same_place(source, copy) {
        return differs("position");
    }
    if (old.opacity_band, old.has_mask) != (new.opacity_band, new.has_mask) {
        return differs("transparency");
    }
    for (old, new) in old.bands.iter().zip(&new.bands) {
        if old.data_type != new.data_type {
            return differs("type of numbers");
        }
        if old.nodata.map(f64::to_bits) != new.nodata.map(f64::to_bits) {
            return differs("nodata value");
        }
    }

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
        let (old_band, new_band) = (source.band(number)?, copy.band(number)?);
        let (old_mask, new_mask);
        let (old_band, new_band) = if is_mask {
            (old_mask, new_mask) = (old_band.open_mask_band()?, new_band.open_mask_band()?);
            (&old_mask, &new_mask)
        } else {
            (&old_band, &new_band)
        };
        compare_pixels(old_band, new_band, &parts(number), &mut || {
            report(on_progress, done, all)?;
            done += 1;
            Ok(())
        })?;
    }
    report(on_progress, 1, 1)
}

fn compare_pixels(
    source: &RasterBand,
    copy: &RasterBand,
    parts: &Parts,
    before_each: &mut dyn FnMut() -> Result<()>,
) -> Result<()> {
    let (mut old, mut new) = (Vec::new(), Vec::new());
    for window in parts.windows() {
        before_each()?;
        read_raw(source, window, &mut old)?;
        read_raw(copy, window, &mut new)
            .map_err(|error| error.context("the copy cannot be read back"))?;
        if old != new {
            return Err(Error::new(format!(
                "the copy differs in its pixels, in the {} x {} from {}, {}",
                window.width, window.height, window.x, window.y
            )));
        }
    }
    Ok(())
}

/// Within a millionth of a pixel: the file may hold the position in another form.
fn same_place(source: &Raster, copy: &Raster) -> bool {
    match (
        source.dataset().geo_transform(),
        copy.dataset().geo_transform(),
    ) {
        (Ok(old), Ok(new)) => {
            let pixel = old[1].abs() + old[2].abs() + old[4].abs() + old[5].abs();
            old.iter()
                .zip(&new)
                .all(|(old, new)| (old - new).abs() <= pixel * 1e-6)
        }
        (old, new) => old.is_err() && new.is_err(),
    }
}
