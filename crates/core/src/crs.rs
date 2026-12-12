use gdal::spatial_ref::{AxisMappingStrategy, CoordTransform, SpatialRef};

use crate::engine;
use crate::error::{Result, printable};

/// The coordinate system of a raster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crs {
    pub name: String,
    /// The EPSG code, when the file names one.
    pub epsg: Option<i32>,
}

impl Crs {
    pub(crate) fn of(srs: &SpatialRef) -> Self {
        let is_epsg = srs.auth_name().is_some_and(|name| name == "EPSG");
        Crs {
            name: srs
                .name()
                .map(|name| printable(&name))
                .unwrap_or_else(|| "unnamed".into()),
            epsg: is_epsg.then(|| srs.auth_code().ok()).flatten(),
        }
    }
}

/// Converts a point between two coordinate systems given as EPSG codes.
///
/// `x` is always the easting or longitude and `y` the northing or latitude, whatever axis order the coordinate system
/// itself declares.
pub fn transform_point(from_epsg: u32, to_epsg: u32, x: f64, y: f64) -> Result<(f64, f64)> {
    engine::start();
    transform(&mut SpatialRef::from_epsg(from_epsg)?, to_epsg, x, y)
}

pub(crate) fn transform(from: &mut SpatialRef, to_epsg: u32, x: f64, y: f64) -> Result<(f64, f64)> {
    let mut to = SpatialRef::from_epsg(to_epsg)?;
    from.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    to.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    let (mut xs, mut ys) = ([x], [y]);
    CoordTransform::new(from, &to)?.transform_coords(&mut xs, &mut ys, &mut [])?;
    Ok((xs[0], ys[0]))
}
