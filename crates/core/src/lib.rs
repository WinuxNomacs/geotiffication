//! The raster engine behind the geotiffication app, command line and SDK.
//!
//! GDAL is an implementation detail: none of its types appear in this crate's public API.

use std::fmt;

use gdal::spatial_ref::{AxisMappingStrategy, CoordTransform, SpatialRef};

/// What went wrong, in words meant for the person using the program.
#[derive(Debug)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<gdal::errors::GdalError> for Error {
    fn from(error: gdal::errors::GdalError) -> Self {
        Error(error.to_string())
    }
}

/// The version of the raster engine linked into this build, such as `3.13.1`.
pub fn engine_version() -> String {
    gdal::version::version_info("RELEASE_NAME")
}

/// Converts a point between two coordinate systems given as EPSG codes.
///
/// `x` is always the easting or longitude and `y` the northing or latitude, whatever axis order the coordinate system
/// itself declares.
pub fn transform_point(from_epsg: u32, to_epsg: u32, x: f64, y: f64) -> Result<(f64, f64), Error> {
    let from = spatial_ref(from_epsg)?;
    let to = spatial_ref(to_epsg)?;
    let transform = CoordTransform::new(&from, &to)?;
    let (mut xs, mut ys) = ([x], [y]);
    transform.transform_coords(&mut xs, &mut ys, &mut [])?;
    Ok((xs[0], ys[0]))
}

fn spatial_ref(epsg: u32) -> Result<SpatialRef, Error> {
    let mut srs = SpatialRef::from_epsg(epsg)?;
    srs.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    Ok(srs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reference values from pyproj 3 with PROJ 9.8.1, `always_xy=True`.
    const REFERENCE: (f64, f64) = (500_000.000_000_000_7, 4_982_950.400_226_552);
    const MILLIMETRE: f64 = 0.001;

    #[test]
    fn converts_longitude_latitude_to_utm_like_proj_does() {
        let (x, y) = transform_point(4326, 32631, 3.0, 45.0).unwrap();
        assert!((x - REFERENCE.0).abs() < MILLIMETRE, "easting {x}");
        assert!((y - REFERENCE.1).abs() < MILLIMETRE, "northing {y}");
    }

    #[test]
    fn the_engine_is_the_release_this_repository_builds() {
        assert_eq!(engine_version(), "3.13.4");
    }

    #[test]
    fn the_engine_supports_the_common_geotiff_compressions() {
        let driver = gdal::DriverManager::get_driver_by_name("GTiff").unwrap();
        let options = gdal::Metadata::metadata_item(&driver, "DMD_CREATIONOPTIONLIST", "").unwrap();
        for codec in [
            "LZW",
            "DEFLATE",
            "PACKBITS",
            "JPEG",
            "ZSTD",
            "LERC",
            "LERC_DEFLATE",
            "LERC_ZSTD",
        ] {
            assert!(
                options.contains(&format!("<Value>{codec}</Value>")),
                "{codec} is missing"
            );
        }
    }

    #[test]
    fn an_unknown_epsg_code_is_an_error() {
        assert!(transform_point(4326, 999_999, 3.0, 45.0).is_err());
    }
}
