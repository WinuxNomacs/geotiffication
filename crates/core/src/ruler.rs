use gdal::spatial_ref::SpatialRef;
use gdal::vector::{Geometry, OGRwkbGeometryType};

use crate::crs::{Conversion, Crs};
use crate::engine;
use crate::error::Result;

/// Measures on a map. With a coordinate system it measures on the ellipsoid of the earth, so that the result does not
/// depend on how the map is bent.
pub struct Ruler {
    map: Option<SpatialRef>,
    to_degrees: Option<ToDegrees>,
}

enum ToDegrees {
    /// The map is in longitude and latitude itself.
    Same,
    Convert(Conversion),
}

/// A length or an area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measure {
    pub value: f64,
    /// Metres, or square metres. If not, it is in the units of the map, which has no known place on the earth.
    pub in_metres: bool,
}

impl Ruler {
    pub fn new(map: Option<&Crs>) -> Result<Self> {
        engine::start();
        let Some(map) = map else {
            return Ok(Ruler {
                map: None,
                to_degrees: None,
            });
        };
        let reference = map.reference()?;
        // SAFETY: the handle outlives the call. What it returns is ours to destroy, or null.
        let is_on_earth = unsafe {
            let geographic = gdal_sys::OSRCloneGeogCS(reference.to_c_hsrs());
            if !geographic.is_null() {
                gdal_sys::OSRDestroySpatialReference(geographic);
            }
            !geographic.is_null()
        };
        let to_degrees = Conversion::between(map, &Crs::from_epsg(4326)?)
            .ok()
            .map(|conversion| conversion.map_or(ToDegrees::Same, ToDegrees::Convert));
        Ok(Ruler {
            map: is_on_earth.then_some(reference),
            to_degrees: is_on_earth.then_some(to_degrees).flatten(),
        })
    }

    /// Longitude and latitude in WGS 84, in degrees. `None` when the place has none.
    pub fn longitude_latitude(&self, place: (f64, f64)) -> Option<(f64, f64)> {
        let mut place = [place];
        if let ToDegrees::Convert(conversion) = self.to_degrees.as_ref()? {
            conversion.convert(&mut place);
        }
        let [(longitude, latitude)] = place;
        (longitude.abs() <= 180.0 && latitude.abs() <= 90.0).then_some((longitude, latitude))
    }

    /// The length of a line through these places. `None` when one of them is nowhere on the earth.
    pub fn length(&self, places: &[(f64, f64)]) -> Option<Measure> {
        let Some(map) = &self.map else {
            let length = places
                .windows(2)
                .map(|pair| (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1))
                .sum();
            return in_map_units(length);
        };
        if places.len() < 2 {
            return in_metres(0.0);
        }
        let line = line(map, places.iter().copied())?;
        // SAFETY: the line outlives the call.
        in_metres(unsafe { gdal_sys::OGR_G_GeodesicLength(line.c_geometry()) })
    }

    /// The size of the area inside these corners. Parts of an outline that crosses itself count against each other, see
    /// [`crosses_itself`].
    pub fn area(&self, corners: &[(f64, f64)]) -> Option<Measure> {
        let Some(map) = &self.map else {
            return in_map_units(plane_area(corners));
        };
        if corners.len() < 3 {
            return in_metres(0.0);
        }
        let outline = line(map, corners.iter().chain(&corners[..1]).copied())?;
        // SAFETY: the outline outlives the call.
        in_metres(unsafe { gdal_sys::OGR_G_GeodesicArea(outline.c_geometry()) })
    }
}

fn line(map: &SpatialRef, places: impl Iterator<Item = (f64, f64)>) -> Option<Geometry> {
    let mut line = Geometry::empty(OGRwkbGeometryType::wkbLineString).ok()?;
    for place in places {
        line.add_point_2d(place);
    }
    line.set_spatial_ref(map.clone());
    Some(line)
}

/// GDAL reports a failure as a negative number.
fn in_metres(value: f64) -> Option<Measure> {
    (value.is_finite() && value >= 0.0).then_some(Measure {
        value,
        in_metres: true,
    })
}

fn in_map_units(value: f64) -> Option<Measure> {
    value.is_finite().then_some(Measure {
        value,
        in_metres: false,
    })
}

pub(crate) fn plane_area(corners: &[(f64, f64)]) -> f64 {
    let Some(&origin) = corners.first() else {
        return 0.0;
    };
    // From the first corner, since the products of large coordinates lose digits.
    let from_origin = |corner: (f64, f64)| (corner.0 - origin.0, corner.1 - origin.1);
    let next = corners.iter().cycle().skip(1);
    let twice: f64 = corners
        .iter()
        .zip(next)
        .map(|(&one, &next)| cross(from_origin(one), from_origin(next)))
        .sum();
    (twice / 2.0).abs()
}

fn cross(one: (f64, f64), other: (f64, f64)) -> f64 {
    one.0 * other.1 - one.1 * other.0
}

/// Whether two sides of the outline with these corners cross each other.
pub fn crosses_itself(corners: &[(f64, f64)]) -> bool {
    let count = corners.len();
    let side = |index: usize| (corners[index], corners[(index + 1) % count]);
    (0..count).any(|one| {
        // Not the side before it and the one after it, which it touches.
        (one + 2..count)
            .filter(|&other| (other + 1) % count != one)
            .any(|other| cross_each_other(side(one), side(other)))
    })
}

type Side = ((f64, f64), (f64, f64));

fn cross_each_other(one: Side, other: Side) -> bool {
    let are_apart = |(from, to): Side, (first, second): Side| {
        let direction = (to.0 - from.0, to.1 - from.1);
        let on_side =
            |place: (f64, f64)| cross(direction, (place.0 - from.0, place.1 - from.1)).signum();
        on_side(first) * on_side(second) < 0.0
    };
    are_apart(one, other) && are_apart(other, one)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: [(f64, f64); 4] = [
        (1e6, 1e6),
        (1e6 + 3.0, 1e6),
        (1e6 + 3.0, 1e6 + 2.0),
        (1e6, 1e6 + 2.0),
    ];

    #[test]
    fn without_a_coordinate_system_the_map_is_flat_and_has_its_own_units() {
        let ruler = Ruler::new(None).unwrap();
        let flat = |value| {
            Some(Measure {
                value,
                in_metres: false,
            })
        };
        assert_eq!(ruler.length(&SQUARE), flat(8.0));
        assert_eq!(ruler.area(&SQUARE), flat(6.0));
        assert_eq!(ruler.area(&SQUARE[..1]), flat(0.0));
        assert_eq!(ruler.longitude_latitude((3.0, 45.0)), None);
    }

    #[test]
    fn an_outline_that_crosses_itself_is_noticed() {
        let [a, b, c, d] = SQUARE;
        assert!(!crosses_itself(&SQUARE));
        assert!(!crosses_itself(&[a, b, c]));
        assert!(!crosses_itself(&[a, b]) && !crosses_itself(&[]));
        assert!(crosses_itself(&[a, b, d, c]));
        assert!(crosses_itself(&[a, c, b, d]));
    }
}
