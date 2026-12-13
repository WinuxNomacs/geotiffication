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
