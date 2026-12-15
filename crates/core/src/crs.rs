use std::ffi::{CString, c_char};
use std::{iter, ptr};

use gdal::spatial_ref::{AxisMappingStrategy, CoordTransform, SpatialRef};
use serde::Deserialize;

use crate::engine;
use crate::error::{Error, Result, printable};
use crate::placed::Area;

/// A coordinate system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crs {
    pub name: String,
    /// The EPSG code, when the file names one.
    pub epsg: Option<i32>,
    /// All of it, as PROJJSON. GDAL wrote it, so it is never a path or an address for GDAL to look up. `None` when the
    /// file describes a system that cannot be written down whole.
    definition: Option<String>,
}

impl Crs {
    /// The coordinate system with this code in the EPSG register.
    pub fn from_epsg(code: u32) -> Result<Self> {
        engine::start();
        SpatialRef::from_epsg(code)
            .map(|srs| Crs::of(&srs))
            .map_err(|_| Error::new(format!("there is no coordinate system EPSG:{code}")))
    }

    /// A system written as PROJJSON by someone else. GDAL may neither open a file nor connect anywhere to read it.
    pub fn from_projjson(text: &str) -> Result<Self> {
        engine::start();
        let wrong = || Error::new("its coordinate system is not one that can be read");
        if !text.starts_with('{') {
            return Err(wrong());
        }
        if let Some(srs) = registered(text) {
            return Ok(Crs::of(&srs));
        }
        let text = CString::new(text).map_err(|_| wrong())?;
        let limits = [c"ALLOW_NETWORK_ACCESS=NO", c"ALLOW_FILE_ACCESS=NO"];
        // Only read, although the binding asks for a list that could be changed.
        let mut options: Vec<*mut c_char> =
            limits.iter().map(|it| it.as_ptr().cast_mut()).collect();
        options.push(ptr::null_mut());
        // SAFETY: the handle is released below, and the strings outlive the call, which only reads them.
        unsafe {
            let handle = gdal_sys::OSRNewSpatialReference(ptr::null());
            if handle.is_null() {
                return Err(wrong());
            }
            let read = gdal_sys::OSRSetFromUserInputEx(handle, text.as_ptr(), options.as_mut_ptr());
            let srs =
                (read == gdal_sys::OGRErr::OGRERR_NONE).then(|| SpatialRef::from_c_obj(handle));
            gdal_sys::OSRRelease(handle);
            Ok(Crs::of(&srs.ok_or_else(wrong)?.map_err(|_| wrong())?))
        }
    }

    pub(crate) fn of(srs: &SpatialRef) -> Self {
        let is_epsg = srs.auth_name().is_some_and(|name| name == "EPSG");
        Crs {
            name: srs
                .name()
                .map(|name| printable(&name))
                .unwrap_or_else(|| "unnamed".into()),
            epsg: is_epsg.then(|| srs.auth_code().ok()).flatten(),
            definition: srs
                .to_projjson()
                .ok()
                .filter(|definition| definition.starts_with('{')),
        }
    }

    /// All of it, as PROJJSON. Fails when the file describes a system that cannot be written down whole.
    pub fn definition(&self) -> Result<&str> {
        self.definition
            .as_deref()
            .ok_or_else(|| Error::new(format!("the coordinate system {} is incomplete", self.name)))
    }

    pub(crate) fn reference(&self) -> Result<SpatialRef> {
        let definition = self.definition()?;
        let mut reference = match registered(definition) {
            Some(reference) => reference,
            None => SpatialRef::from_definition(definition)?,
        };
        reference.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
        Ok(reference)
    }
}

/// The system of the EPSG register, when it is defined in exactly these words. PROJ needs 50 ms to read a definition, and none
/// for a code that it has met before.
fn registered(definition: &str) -> Option<SpatialRef> {
    #[derive(Deserialize)]
    struct Named {
        id: Id,
    }
    #[derive(Deserialize)]
    struct Id {
        authority: String,
        code: u32,
    }
    let Named { id } = serde_json::from_str(definition).ok()?;
    let srs = (id.authority == "EPSG").then(|| SpatialRef::from_epsg(id.code).ok())??;
    (srs.to_projjson().ok()? == definition).then_some(srs)
}

impl Crs {
    /// What the system is made for, in its own coordinates: all that lies between the meridians and parallels that its
    /// definition names. `None` when it names none.
    pub fn extent(&self) -> Option<Area> {
        const ACROSS: i32 = 20;
        let used = self.reference().ok()?.area_of_use()?;
        let longitudes = [used.west_lon_degree, used.east_lon_degree];
        let latitudes = [used.south_lat_degree, used.north_lat_degree];
        // PROJ says -1000 for what it does not know.
        let is_known = longitudes.iter().all(|it| it.abs() <= 180.0)
            && latitudes.iter().all(|it| it.abs() <= 90.0);
        if !is_known {
            return None;
        }
        // One across the 180th meridian begins in the west with a larger number.
        let east = match used.east_lon_degree < used.west_lon_degree {
            true => used.east_lon_degree + 360.0,
            false => used.east_lon_degree,
        };
        let between = |from: f64, to: f64, part: i32| {
            from + (to - from) * f64::from(part) / f64::from(ACROSS)
        };
        let points: Vec<_> = (0..=ACROSS)
            .flat_map(|down| (0..=ACROSS).map(move |across| (across, down)))
            .map(|(across, down)| {
                (
                    between(used.west_lon_degree, east, across),
                    between(used.south_lat_degree, used.north_lat_degree, down),
                )
            })
            .collect();
        let degrees = Crs::from_epsg(4326).ok()?;
        let placed = convert_points(&degrees, self, &points).ok()?;
        placed
            .into_iter()
            .flatten()
            .map(|(x, y)| Area {
                west: x,
                south: y,
                east: x,
                north: y,
            })
            .reduce(|all, point| all.with(&point))
            .filter(|all| all.width() > 0.0 && all.height() > 0.0)
    }
}

/// Takes points from one coordinate system to another, always as easting and northing, or longitude and latitude.
pub(crate) struct Conversion(CoordTransform);

// SAFETY: one thread after the other may use it, though not two at once. GDAL gives it the context of the current thread before
// each use and before it is deleted (`proj_assign_context` in `OGRProjCT::TransformWithErrorCodes` and in the deleter of its
// `PjPtr`), and nothing else has a hold on it.
unsafe impl Send for Conversion {}

impl Conversion {
    /// `None` when both are the same system, so nothing needs converting.
    pub(crate) fn between(from: &Crs, to: &Crs) -> Result<Option<Self>> {
        if from == to {
            return Ok(None);
        }
        let (from, to) = (from.reference()?, to.reference()?);
        if are_same(&from, &to) {
            return Ok(None);
        }
        Conversion::from_to(&from, &to).map(Some)
    }

    pub(crate) fn from_to(from: &SpatialRef, to: &SpatialRef) -> Result<Self> {
        Ok(Conversion(CoordTransform::new(from, to)?))
    }

    /// Converts the points in place. One that the other system cannot hold becomes infinite or not a number.
    pub(crate) fn convert(&self, points: &mut [(f64, f64)]) {
        let (mut xs, mut ys): (Vec<f64>, Vec<f64>) = points.iter().copied().unzip();
        // It fails as a whole when any point fails, and converts the others all the same.
        let _ = self.0.transform_coords(&mut xs, &mut ys, &mut []);
        for (point, converted) in points.iter_mut().zip(iter::zip(xs, ys)) {
            *point = converted;
        }
    }
}

/// Whether both mean the same, also when they are written in another way.
pub(crate) fn are_same(one: &SpatialRef, other: &SpatialRef) -> bool {
    // SAFETY: both handles outlive the call.
    unsafe { gdal_sys::OSRIsSame(one.to_c_hsrs(), other.to_c_hsrs()) != 0 }
}

/// Converts a point between two coordinate systems given as EPSG codes.
///
/// `x` is always the easting or longitude and `y` the northing or latitude, whatever axis order the coordinate system
/// itself declares.
pub fn transform_point(from_epsg: u32, to_epsg: u32, x: f64, y: f64) -> Result<(f64, f64)> {
    engine::start();
    transform(&mut SpatialRef::from_epsg(from_epsg)?, to_epsg, x, y)
}

/// Converts points between two coordinate systems. A point that cannot be converted is `None`.
pub fn convert_points(
    from: &Crs,
    to: &Crs,
    points: &[(f64, f64)],
) -> Result<Vec<Option<(f64, f64)>>> {
    engine::start();
    let mut points = points.to_vec();
    if let Some(conversion) = Conversion::between(from, to)? {
        conversion.convert(&mut points);
    }
    let is_real = |point: &(f64, f64)| point.0.is_finite() && point.1.is_finite();
    Ok(points
        .into_iter()
        .map(|point| is_real(&point).then_some(point))
        .collect())
}

pub(crate) fn transform(from: &mut SpatialRef, to_epsg: u32, x: f64, y: f64) -> Result<(f64, f64)> {
    let mut to = SpatialRef::from_epsg(to_epsg)?;
    from.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    to.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
    let (mut xs, mut ys) = ([x], [y]);
    CoordTransform::new(from, &to)?.transform_coords(&mut xs, &mut ys, &mut [])?;
    Ok((xs[0], ys[0]))
}
