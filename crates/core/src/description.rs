//! What a raster file says about its pixels, and changing it.

use std::ffi::{CString, c_char, c_double, c_int};
use std::ptr;

use gdal::raster::RasterBand;
use gdal::{Dataset, Metadata};

use crate::compute::succeeded;
use crate::crs::{Crs, are_same};
use crate::engine;
use crate::error::{Error, Result, printable};
use crate::numbers::Numbers;
use crate::raster::Raster;

/// The longest name or text that can be given, so that a file stays one that other programs open.
const LONGEST: usize = 32_000;

/// Says where in a pixel its coordinates lie. Changing it would move the raster.
const POINT_OR_AREA: &str = "AREA_OR_POINT";

/// What [`crate::Editing::describe`] can change.
#[derive(Debug, Clone)]
pub struct Description {
    pub crs: Option<Crs>,
    /// The value that marks pixels without data. A GeoTIFF file has one for all bands.
    pub nodata: Option<f64>,
    pub bands: Vec<BandDescription>,
    /// What else the file says, by name.
    pub metadata: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct BandDescription {
    pub name: String,
    pub unit: String,
    /// A value stands for itself times this, plus the offset.
    pub scale: f64,
    pub offset: f64,
}

impl PartialEq for Description {
    fn eq(&self, other: &Self) -> bool {
        self.difference(other).is_none()
    }
}

/// Says nothing: no name, no unit, and values that stand for themselves.
impl Default for BandDescription {
    fn default() -> Self {
        BandDescription {
            name: String::new(),
            unit: String::new(),
            scale: 1.0,
            offset: 0.0,
        }
    }
}

impl PartialEq for BandDescription {
    fn eq(&self, other: &Self) -> bool {
        self.difference(other).is_none()
    }
}

impl BandDescription {
    fn difference(&self, other: &Self) -> Option<&'static str> {
        if self.name != other.name {
            Some("names of bands")
        } else if self.unit != other.unit {
            Some("units")
        } else if (self.scale, self.offset) != (other.scale, other.offset) {
            Some("scale and offset")
        } else {
            None
        }
    }
}

impl Description {
    /// Gives an entry of the metadata a text, or takes it away. Fails when there is none to take away.
    pub fn set_metadata(&mut self, name: &str, text: Option<&str>) -> Result<()> {
        let old = self.metadata.iter().position(|entry| entry.0 == name);
        match (old, text) {
            (Some(old), None) => {
                self.metadata.remove(old);
            }
            (Some(old), Some(text)) => text.clone_into(&mut self.metadata[old].1),
            (None, None) => {
                return Err(Error::new(format!("there is no entry {name} to take away")));
            }
            (None, Some(text)) => self.metadata.push((name.to_owned(), text.to_owned())),
        }
        Ok(())
    }

    pub(crate) fn of(raster: &Raster) -> Result<Self> {
        let info = raster.info();
        let bands = (1..=info.bands.len())
            .map(|number| {
                let band = raster.band(number)?;
                Ok(BandDescription {
                    name: band.description().unwrap_or_default(),
                    unit: band.unit(),
                    scale: band.scale().unwrap_or(1.0),
                    offset: band.offset().unwrap_or(0.0),
                })
            })
            .collect::<Result<_>>()?;
        let entries = raster.dataset().metadata_domain("").unwrap_or_default();
        let metadata = (entries.iter())
            .filter_map(|entry| entry.split_once('='))
            .filter(|(key, _)| *key != POINT_OR_AREA)
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        Ok(Description {
            crs: info.crs.clone(),
            nodata: info.bands.iter().find_map(|band| band.nodata),
            bands,
            metadata,
        })
    }

    /// What differs first, in words.
    pub(crate) fn difference(&self, other: &Self) -> Option<&'static str> {
        let sorted = |metadata: &[(String, String)]| {
            let mut metadata = metadata.to_vec();
            metadata.sort();
            metadata
        };
        if !same_crs(self.crs.as_ref(), other.crs.as_ref()) {
            Some("coordinate system")
        } else if !same_nodata(self.nodata, other.nodata) {
            Some("nodata value")
        } else if self.bands.len() != other.bands.len() {
            Some("number of bands")
        } else if let Some(what) =
            (self.bands.iter().zip(&other.bands)).find_map(|(one, other)| one.difference(other))
        {
            Some(what)
        } else if sorted(&self.metadata) != sorted(&other.metadata) {
            Some("metadata")
        } else {
            None
        }
    }

    /// Fails unless a file with these kinds of number can say all this. `old` is what it says now.
    pub(crate) fn check(&self, old: &Description, numbers: &[Option<Numbers>]) -> Result<()> {
        if self.bands.len() != old.bands.len() {
            return Err(Error::new(format!(
                "the file has {} bands",
                old.bands.len()
            )));
        }
        if self.crs.is_none() && old.crs.is_some() {
            return Err(Error::new(
                "a coordinate system can be replaced by another, but not taken away",
            ));
        }
        if let Some(crs) = &self.crs
            && Some(crs) != old.crs.as_ref()
        {
            crs.reference()?;
        }
        if let Some(nodata) = self.nodata
            && !same_nodata(self.nodata, old.nodata)
        {
            for numbers in numbers {
                let numbers = numbers.ok_or_else(|| {
                    Error::new("a nodata value cannot be set for this kind of number")
                })?;
                if !numbers.holds_nodata(nodata) {
                    return Err(Error::new(format!(
                        "its kind of number, {}, cannot hold the nodata value {nodata}",
                        numbers.name()
                    )));
                }
            }
        }
        for band in &self.bands {
            if !band.scale.is_finite() || band.scale == 0.0 {
                return Err(Error::new("a scale is a number other than 0"));
            }
            if !band.offset.is_finite() {
                return Err(Error::new("an offset is a number"));
            }
        }
        let texts = (self.bands.iter().flat_map(|band| [&band.name, &band.unit]))
            .chain(self.metadata.iter().flat_map(|(key, value)| [key, value]));
        for text in texts {
            if text.len() > LONGEST {
                return Err(Error::new(format!(
                    "a text is longer than {LONGEST} characters"
                )));
            }
            if text.contains('\0') {
                return Err(Error::new("a text holds a character with the number 0"));
            }
        }
        for (index, (key, _)) in self.metadata.iter().enumerate() {
            if key.is_empty() || key.contains(['=', ':']) || key.chars().any(char::is_control) {
                return Err(Error::new(format!(
                    "\"{key}\" cannot be the name of an entry: it must not be empty or hold =, : or a line break"
                )));
            }
            if key == POINT_OR_AREA {
                return Err(Error::new(format!(
                    "{POINT_OR_AREA} says where the pixels lie, so it cannot be changed"
                )));
            }
            // GDAL finds an entry by its name in any case.
            if (self.metadata[..index].iter()).any(|other| other.0.eq_ignore_ascii_case(key)) {
                return Err(Error::new(format!("{key} is there twice")));
            }
        }
        for (key, value) in self
            .metadata
            .iter()
            .filter(|entry| !old.metadata.contains(entry))
        {
            if key.trim() != key {
                return Err(Error::new(format!(
                    "\"{key}\" cannot be the name of an entry: it begins or ends with a space"
                )));
            }
            if value.is_empty() || !is_kept(value) {
                return Err(Error::new(format!(
                    "a GeoTIFF file cannot keep the text of {key}: it must not be empty, begin with a space or hold \
                     control characters"
                )));
            }
        }
        let is_new = |text: &&String| {
            !(old.bands.iter()).any(|band| [&band.name, &band.unit].contains(text))
        };
        let of_bands = self.bands.iter().flat_map(|band| [&band.name, &band.unit]);
        if let Some(text) = of_bands.filter(is_new).find(|text| !is_kept(text)) {
            return Err(Error::new(format!(
                "a GeoTIFF file cannot keep \"{}\": a name and a unit must not begin with a space or hold control \
                 characters",
                printable(text)
            )));
        }
        Ok(())
    }

    /// Makes `dataset`, which says `now`, say all this.
    pub(crate) fn write(&self, dataset: &mut Dataset, now: &Description) -> Result<()> {
        if !same_crs(self.crs.as_ref(), now.crs.as_ref())
            && let Some(crs) = &self.crs
        {
            dataset.set_spatial_ref(&crs.reference()?)?;
        }
        for (index, band) in self.bands.iter().enumerate() {
            let target = dataset.rasterband(index + 1)?;
            let own = target.no_data_value();
            if !same_nodata(self.nodata, now.nodata) && !same_nodata(own, self.nodata) {
                set_nodata(&target, self.nodata)?;
            }
            let now = now.bands.get(index);
            if now == Some(band) {
                continue;
            }
            let (name, unit) = (text(&band.name)?, text(&band.unit)?);
            // SAFETY: the handle belongs to the dataset, and the texts outlive the calls, which copy them.
            unsafe {
                let handle = target.c_rasterband();
                if now.is_none_or(|now| now.name != band.name) {
                    gdal_sys::GDALSetDescription(handle, name.as_ptr());
                }
                if now.is_none_or(|now| now.unit != band.unit) {
                    succeeded(gdal_sys::GDALSetRasterUnitType(handle, unit.as_ptr()))?;
                }
                if now.is_none_or(|now| (now.scale, now.offset) != (band.scale, band.offset)) {
                    let (scale, offset): (c_double, c_double) = (band.scale, band.offset);
                    succeeded(gdal_sys::GDALSetRasterScale(handle, scale))?;
                    succeeded(gdal_sys::GDALSetRasterOffset(handle, offset))?;
                }
            }
        }
        let handle = dataset.c_dataset();
        for (key, _) in &now.metadata {
            if !self.metadata.iter().any(|(own, _)| own == key) {
                // SAFETY: the dataset outlives the call.
                unsafe { set_entry(handle, key, None)? };
            }
        }
        for entry in &self.metadata {
            if !now.metadata.contains(entry) {
                // SAFETY: as above.
                unsafe { set_entry(handle, &entry.0, Some(&entry.1))? };
            }
        }
        Ok(())
    }
}

/// Takes away what a file says about the values that its pixels had before they were changed.
pub(crate) fn forget_statistics(dataset: &Dataset) -> Result<()> {
    for band in dataset.rasterbands() {
        let band = band?;
        for entry in band.metadata_domain("").unwrap_or_default() {
            if let Some((key, _)) = entry.split_once('=')
                && key.starts_with("STATISTICS_")
            {
                // SAFETY: the handle belongs to the dataset, which outlives the call.
                unsafe { set_entry(band.c_rasterband(), key, None)? };
            }
        }
    }
    Ok(())
}

/// # Safety
///
/// `object` must be an open dataset or a band of one.
unsafe fn set_entry(
    object: gdal_sys::GDALMajorObjectH,
    key: &str,
    value: Option<&str>,
) -> Result<()> {
    let key = text(key)?;
    let value = value.map(text).transpose()?;
    let value: *const c_char = value.as_ref().map_or(ptr::null(), |value| value.as_ptr());
    engine::forget_error();
    // SAFETY: as the caller promises. GDAL copies the texts, and null takes an entry away.
    succeeded(unsafe { gdal_sys::GDALSetMetadataItem(object, key.as_ptr(), value, ptr::null()) })
}

fn set_nodata(band: &RasterBand, nodata: Option<f64>) -> Result<()> {
    engine::forget_error();
    // SAFETY: the handle belongs to `band`, which outlives the calls.
    succeeded(unsafe {
        let handle = band.c_rasterband();
        match (nodata, gdal_sys::GDALGetRasterDataType(handle)) {
            (None, _) => gdal_sys::GDALDeleteRasterNoDataValue(handle),
            (Some(nodata), gdal_sys::GDALDataType::GDT_Int64) => {
                gdal_sys::GDALSetRasterNoDataValueAsInt64(handle, nodata as i64)
            }
            (Some(nodata), gdal_sys::GDALDataType::GDT_UInt64) => {
                gdal_sys::GDALSetRasterNoDataValueAsUInt64(handle, nodata as u64)
            }
            (Some(nodata), _) => gdal_sys::GDALSetRasterNoDataValue(handle, nodata),
        }
    })
}

/// Whether GDAL finds a text again as it was written. It keeps texts as XML, and skips the spaces before them.
fn is_kept(text: &str) -> bool {
    !text.starts_with(|first: char| first.is_whitespace())
        && !text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
}

fn text(text: &str) -> Result<CString> {
    CString::new(text).map_err(|_| Error::new("a text holds a character with the number 0"))
}

/// Files write the nodata value as text, often with fewer digits than the pixels have.
pub(crate) fn same_nodata(one: Option<f64>, other: Option<f64>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => one == other || one.is_nan() && other.is_nan(),
        (one, other) => one.is_none() && other.is_none(),
    }
}

fn same_crs(one: Option<&Crs>, other: Option<&Crs>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) if one != other => {
            matches!((one.reference(), other.reference()), (Ok(one), Ok(other)) if are_same(&one, &other))
        }
        (one, other) => one.is_some() == other.is_some(),
    }
}

impl Raster {
    /// What the file says about its pixels, and what else it says.
    pub fn description(&self) -> Result<Description> {
        Description::of(self)
    }
}

/// How many points on the ground say where the raster lies, in place of a position.
pub(crate) fn control_points(raster: &Raster) -> c_int {
    // SAFETY: the handle belongs to the raster, which outlives the call.
    unsafe { gdal_sys::GDALGetGCPCount(raster.dataset().c_dataset()) }
}
