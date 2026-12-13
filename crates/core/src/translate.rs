//! GDAL's own tools for copying and warping, called as a command line would.

use std::ffi::{CString, c_char, c_int};
use std::path::Path;
use std::ptr;

use gdal::Dataset;

use crate::engine;
use crate::error::{Error, Result};
use crate::job::{OnProgress, Watcher, watch};

/// A list of texts that ends with a null pointer, as C functions take it.
struct Arguments {
    _texts: Vec<CString>,
    pointers: Vec<*mut c_char>,
}

impl Arguments {
    fn new(arguments: &[String]) -> Result<Self> {
        let texts = (arguments.iter())
            .map(|argument| {
                CString::new(argument.as_str())
                    .map_err(|_| Error::new("a text holds a character with the number 0"))
            })
            .collect::<Result<Vec<_>>>()?;
        let pointers = (texts.iter())
            .map(|text| text.as_ptr().cast_mut())
            .chain([ptr::null_mut()])
            .collect();
        Ok(Arguments {
            _texts: texts,
            pointers,
        })
    }
}

pub(crate) fn name_of(file: &Path) -> Result<CString> {
    file.to_str()
        .and_then(|name| CString::new(name).ok())
        .ok_or_else(|| Error::new("its name cannot be written as text"))
}

/// Writes a copy of a raster to a file, as `gdal_translate` does.
pub(crate) fn translate(
    source: &Dataset,
    result: &Path,
    arguments: &[String],
    on_progress: OnProgress,
) -> Result<()> {
    let name = name_of(result)?;
    let mut arguments = Arguments::new(arguments)?;
    let mut watcher = Watcher::new(on_progress);

    engine::forget_error();
    // SAFETY: the arguments end with a null pointer, and they, the name and the watcher outlive the calls that use them.
    // GDAL does not change the arguments, though its signature allows it. The options are freed once, and the new
    // dataset is closed once.
    let written = unsafe {
        let options =
            gdal_sys::GDALTranslateOptionsNew(arguments.pointers.as_mut_ptr(), ptr::null_mut());
        if options.is_null() {
            return Err(engine::last_error());
        }
        gdal_sys::GDALTranslateOptionsSetProgress(options, Some(watch), watcher.pointer());
        let dataset =
            gdal_sys::GDALTranslate(name.as_ptr(), source.c_dataset(), options, ptr::null_mut());
        gdal_sys::GDALTranslateOptionsFree(options);
        // Closing writes what is still in memory, so a full disk may show only here.
        !dataset.is_null() && gdal_sys::GDALClose(dataset) == gdal_sys::CPLErr::CE_None
    };
    watcher.outcome(written)
}

/// Some bands of a raster, as a raster of its own in memory that reads from it. Close it before `source`.
pub(crate) fn pick(source: &Dataset, arguments: &[String]) -> Result<Dataset> {
    let mut all = vec!["-of".to_owned(), "VRT".to_owned()];
    all.extend_from_slice(arguments);
    let mut arguments = Arguments::new(&all)?;
    engine::forget_error();
    // SAFETY: as in `translate`. An empty name keeps the result in memory. GDAL counts the uses of the source.
    unsafe {
        let options =
            gdal_sys::GDALTranslateOptionsNew(arguments.pointers.as_mut_ptr(), ptr::null_mut());
        if options.is_null() {
            return Err(engine::last_error());
        }
        let dataset =
            gdal_sys::GDALTranslate(c"".as_ptr(), source.c_dataset(), options, ptr::null_mut());
        gdal_sys::GDALTranslateOptionsFree(options);
        owned(dataset)
    }
}

/// A raster on another grid, as `gdalwarp` makes it. Its pixels are computed when they are read. Close it before `source`.
pub(crate) fn warp(source: &Dataset, arguments: &[String]) -> Result<Dataset> {
    let mut all = vec!["-of".to_owned(), "VRT".to_owned()];
    all.extend_from_slice(arguments);
    let mut arguments = Arguments::new(&all)?;
    let mut sources = [source.c_dataset()];
    let mut is_wrong: c_int = 0;
    engine::forget_error();
    // SAFETY: as in `pick`. The list of sources holds as many as GDAL is told.
    unsafe {
        let options =
            gdal_sys::GDALWarpAppOptionsNew(arguments.pointers.as_mut_ptr(), ptr::null_mut());
        if options.is_null() {
            return Err(engine::last_error());
        }
        let dataset = gdal_sys::GDALWarp(
            c"".as_ptr(),
            ptr::null_mut(),
            1,
            sources.as_mut_ptr(),
            options,
            &raw mut is_wrong,
        );
        gdal_sys::GDALWarpAppOptionsFree(options);
        owned(dataset)
    }
}

/// # Safety
///
/// The handle must be null, or of a dataset that nothing else closes.
unsafe fn owned(dataset: gdal_sys::GDALDatasetH) -> Result<Dataset> {
    if dataset.is_null() {
        return Err(engine::last_error());
    }
    // SAFETY: as the caller promises.
    Ok(unsafe { Dataset::from_c_dataset(dataset) })
}
