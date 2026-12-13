//! Synthetic GeoTIFF files for the tests, with a value in each pixel that can be worked out from its position.

use std::path::Path;

use gdal::DriverManager;
use gdal::raster::{Buffer, RasterCreationOptions};
use gdal::spatial_ref::SpatialRef;

pub const WIDTH: usize = 300;
pub const HEIGHT: usize = 200;
pub const NODATA: f64 = -9999.0;

/// The value of a pixel. Exact in a 32-bit float.
pub fn value(x: usize, y: usize) -> f32 {
    (3 * x + 7 * y) as f32 * 0.25
}

/// Writes a tiled GeoTIFF in UTM zone 31N with 10 m pixels, whose top left corner is at (500000, 4983000).
pub fn write(path: &Path, compression: &str) {
    let options = RasterCreationOptions::from_iter([
        "TILED=YES",
        "BLOCKXSIZE=128",
        "BLOCKYSIZE=128",
        &format!("COMPRESS={compression}"),
    ]);
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut dataset = driver
        .create_with_band_type_with_options::<f32, _>(path, WIDTH, HEIGHT, 1, &options)
        .unwrap();
    dataset
        .set_spatial_ref(&SpatialRef::from_epsg(32631).unwrap())
        .unwrap();
    dataset
        .set_geo_transform(&[500_000.0, 10.0, 0.0, 4_983_000.0, 0.0, -10.0])
        .unwrap();
    let values = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| value(x, y)))
        .collect();
    let mut band = dataset.rasterband(1).unwrap();
    band.set_no_data_value(Some(NODATA)).unwrap();
    band.write(
        (0, 0),
        (WIDTH, HEIGHT),
        &mut Buffer::new((WIDTH, HEIGHT), values),
    )
    .unwrap();
    dataset.close().unwrap();
}

/// How a file says that a pixel is not to be seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hiding {
    /// A last band with the opacity of each pixel.
    Opacity,
    /// A mask stored inside the file, which is not one of its bands.
    Mask,
}

/// Writes a one-band 16-bit GeoTIFF whose left half is hidden and holds 60000. The right half holds 100 in its first
/// column and 200 in the others. With an opacity band, the last column is half see-through.
pub fn write_half_hidden(path: &Path, hiding: Hiding) {
    let opacity = hiding == Hiding::Opacity;
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut options = RasterCreationOptions::new();
    if opacity {
        options.set_name_value("ALPHA", "YES").unwrap();
    }
    let dataset = driver
        .create_with_band_type_with_options::<u16, _>(
            path,
            WIDTH,
            HEIGHT,
            if opacity { 2 } else { 1 },
            &options,
        )
        .unwrap();
    let rows = |value: fn(usize) -> u16| {
        let values = (0..HEIGHT).flat_map(|_| (0..WIDTH).map(value)).collect();
        Buffer::new((WIDTH, HEIGHT), values)
    };
    let size = (WIDTH, HEIGHT);
    let mut grey = rows(|x| match x {
        _ if x < WIDTH / 2 => 60_000,
        _ if x == WIDTH / 2 => 100,
        _ => 200,
    });
    let mut band = dataset.rasterband(1).unwrap();
    band.write((0, 0), size, &mut grey).unwrap();
    if opacity {
        let mut opacity = rows(|x| match x {
            _ if x < WIDTH / 2 => 0,
            _ if x == WIDTH - 1 => 32_768,
            _ => 65_535,
        });
        let mut band = dataset.rasterband(2).unwrap();
        band.write((0, 0), size, &mut opacity).unwrap();
    } else {
        band.create_mask_band(true).unwrap();
        let mut mask = rows(|x| if x < WIDTH / 2 { 0 } else { 255 });
        let mut band = band.open_mask_band().unwrap();
        band.write((0, 0), size, &mut mask).unwrap();
    }
    dataset.close().unwrap();
}

/// Writes five 8-bit bands as a multispectral camera does: red, green, blue, near infrared and opacity. Each band holds
/// its own number in every pixel, and the opacity is 0 in the left half and 255 in the right.
pub fn write_multispectral(path: &Path) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let dataset = driver
        .create_with_band_type_with_options::<u8, _>(
            path,
            WIDTH,
            HEIGHT,
            5,
            &RasterCreationOptions::from_iter(["PHOTOMETRIC=RGB"]),
        )
        .unwrap();
    // The `gdal` crate has no name for near infrared.
    const NEAR_INFRARED: i32 = 20;
    const OPACITY: i32 = 6;
    for (number, role) in [(4, NEAR_INFRARED), (5, OPACITY)] {
        let band = dataset.rasterband(number).unwrap();
        // SAFETY: the handle belongs to `band`, which outlives the call.
        let outcome =
            unsafe { gdal_sys::GDALSetRasterColorInterpretation(band.c_rasterband(), role as _) };
        assert_eq!(outcome, gdal_sys::CPLErr::CE_None);
    }
    for number in 1..=5 {
        let pixel = |x: usize| match number {
            5 if x < WIDTH / 2 => 0,
            5 => 255,
            _ => number as u8,
        };
        let values = (0..HEIGHT).flat_map(|_| (0..WIDTH).map(pixel)).collect();
        let mut band = dataset.rasterband(number).unwrap();
        band.write(
            (0, 0),
            (WIDTH, HEIGHT),
            &mut Buffer::new((WIDTH, HEIGHT), values),
        )
        .unwrap();
    }
    dataset.close().unwrap();
}

/// Writes 48 MB of pixels that do not compress, so that converting them takes long enough to interrupt.
pub fn write_large(path: &Path) {
    let (width, height) = (6000, 4000);
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let dataset = driver
        .create_with_band_type::<u16, _>(path, width, height, 1)
        .unwrap();
    // A small random number generator (xorshift), the same on every run.
    let mut state = 1_u32;
    let values = std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u16
    })
    .take(width * height)
    .collect();
    let mut band = dataset.rasterband(1).unwrap();
    band.write(
        (0, 0),
        (width, height),
        &mut Buffer::new((width, height), values),
    )
    .unwrap();
    dataset.close().unwrap();
}

/// Spoils some bytes in the middle of the pixels, leaving the description of the file whole.
pub fn damage_pixels(path: &Path) {
    let mut bytes = std::fs::read(path).unwrap();
    let middle = bytes.len() * 3 / 4;
    bytes[middle..middle + 64].fill(0xff);
    std::fs::write(path, bytes).unwrap();
}
