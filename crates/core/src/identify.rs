use std::fmt;

use gdal::Metadata;
use gdal::raster::RasterBand;

use crate::engine;
use crate::error::{Error, Result, printable};
use crate::raster::{Raster, Window, check_block_size};

/// One pixel of a raster, as the file stores it.
#[derive(Debug, Clone, PartialEq)]
pub struct Pixel {
    /// Counted from 0, from the top left corner of the raster.
    pub column: usize,
    pub row: usize,
    /// Of every band, in their order.
    pub bands: Vec<BandValue>,
    /// The file's mask or opacity band makes it fully transparent.
    pub is_hidden: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BandValue {
    /// What the file calls the band.
    pub name: Option<String>,
    pub value: Number,
    /// The value says that there is no data.
    pub is_missing: bool,
    /// What the value stands for, when the file says how to convert it.
    pub converted: Option<f64>,
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Number {
    Integer(i128),
    /// The shortest number that the type of the file stores in the same way.
    Real(f64),
    /// The real and the imaginary part.
    Complex(f64, f64),
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Number::Integer(value) => write!(f, "{value}"),
            Number::Real(value) => write!(f, "{value}"),
            Number::Complex(real, imaginary) => write!(f, "{real} {imaginary:+}i"),
        }
    }
}

/// Names and units come from the file, so they can be of any length.
const LONGEST_TEXT: usize = 60;

impl Raster {
    /// The values of every band at a pixel, at full resolution.
    pub(crate) fn pixel(&self, column: usize, row: usize) -> Result<Pixel> {
        let window = Window {
            x: column,
            y: row,
            width: 1,
            height: 1,
        };
        let opacity = self.opacity(window, 1, 1)?;
        let bands = (1..=self.info().bands.len())
            .map(|number| self.band_value(number, column, row))
            .collect::<Result<_>>()?;
        Ok(Pixel {
            column,
            row,
            bands,
            is_hidden: opacity.is_some_and(|opacity| opacity[0] == 0.0),
        })
    }

    fn band_value(&self, number: usize, column: usize, row: usize) -> Result<BandValue> {
        let info = &self.info().bands[number - 1];
        let band = self.band(number)?;
        let value = read(&band, &info.data_type, column, row)?;
        let plain = match value {
            Number::Integer(value) => value as f64,
            Number::Real(value) | Number::Complex(value, _) => value,
        };
        let is_missing = info.is_missing(plain);
        let (scale, offset) = (band.scale().unwrap_or(1.0), band.offset().unwrap_or(0.0));
        let can_convert =
            (scale, offset) != (1.0, 0.0) && !is_missing && !matches!(value, Number::Complex(..));
        Ok(BandValue {
            name: band.description().ok().and_then(|name| short(&name)),
            value,
            is_missing,
            converted: can_convert.then_some(plain * scale + offset),
            unit: short(&band.unit()),
        })
    }
}

pub(crate) fn short(text: &str) -> Option<String> {
    let text = printable(text);
    match text.char_indices().nth(LONGEST_TEXT) {
        _ if text.is_empty() => None,
        Some((end, _)) => Some(format!("{}...", &text[..end])),
        None => Some(text),
    }
}

fn read(band: &RasterBand, data_type: &str, column: usize, row: usize) -> Result<Number> {
    check_block_size(band.block_size())?;
    // A complex number of two f64 holds every other type exactly, except the integers of 64 bits.
    match data_type {
        "Int64" => {
            let mut value = [0_i64];
            read_one(
                band,
                gdal_sys::GDALDataType::GDT_Int64,
                column,
                row,
                &mut value,
            )?;
            return Ok(Number::Integer(value[0].into()));
        }
        "UInt64" => {
            let mut value = [0_u64];
            read_one(
                band,
                gdal_sys::GDALDataType::GDT_UInt64,
                column,
                row,
                &mut value,
            )?;
            return Ok(Number::Integer(value[0].into()));
        }
        _ => {}
    }
    let mut parts = [0.0_f64; 2];
    read_one(
        band,
        gdal_sys::GDALDataType::GDT_CFloat64,
        column,
        row,
        &mut parts,
    )?;
    let [real, imaginary] = match data_type {
        "Float32" | "CFloat32" => parts.map(shortest),
        _ => parts,
    };
    Ok(if data_type.starts_with('C') {
        Number::Complex(real, imaginary)
    } else if data_type.contains("Int") || data_type == "Byte" {
        Number::Integer(real as i128)
    } else {
        Number::Real(real)
    })
}

/// 0.1 is stored as 0.100000001490116 in 32 bits, which no one wrote.
fn shortest(value: f64) -> f64 {
    (value as f32).to_string().parse().unwrap_or(value)
}

/// `T` is a number, and `value` as many of them as `data_type` is made of.
fn read_one<T, const COUNT: usize>(
    band: &RasterBand,
    data_type: gdal_sys::GDALDataType::Type,
    column: usize,
    row: usize,
    value: &mut [T; COUNT],
) -> Result<()> {
    // SAFETY: only looks up the size of a type.
    let bytes = unsafe { gdal_sys::GDALGetDataTypeSizeBytes(data_type) };
    assert_eq!(size_of::<[T; COUNT]>(), bytes as usize);
    let place = |value: usize| {
        i32::try_from(value).map_err(|_| Error::new("the pixel is not inside the raster"))
    };
    let (column, row) = (place(column)?, place(row)?);
    engine::forget_error();
    // SAFETY: the buffer holds one pixel of the type asked for, as checked above. GDAL checks the place.
    let outcome = unsafe {
        gdal_sys::GDALRasterIO(
            band.c_rasterband(),
            gdal_sys::GDALRWFlag::GF_Read,
            column,
            row,
            1,
            1,
            value.as_mut_ptr().cast(),
            1,
            1,
            data_type,
            0,
            0,
        )
    };
    if outcome == gdal_sys::CPLErr::CE_None {
        Ok(())
    } else {
        Err(engine::last_error())
    }
}
