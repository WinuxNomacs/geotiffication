//! Light and shadow on heights, so that their relief can be seen.

use gdal::spatial_ref::AxisMappingStrategy;

use crate::crs::Conversion;
use crate::placed::Affine;
use crate::raster::{Raster, Window};

/// Where the light that falls on a relief comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    /// In degrees, clockwise from the top of the raster's own coordinate system.
    pub direction: f64,
    /// In degrees above the horizon.
    pub height: f64,
    /// How many times higher the relief is made than it is.
    pub exaggeration: f64,
}

impl Light {
    /// From the top left, as on printed maps. From below, most people see mountains as valleys.
    pub const USUAL: Light = Light {
        direction: 315.0,
        height: 45.0,
        exaggeration: 1.0,
    };

    pub(crate) fn is_possible(&self) -> bool {
        self.direction.is_finite()
            && (1.0..=90.0).contains(&self.height)
            && self.exaggeration.is_finite()
            && self.exaggeration >= 0.0
    }

    /// How bright level ground is.
    pub(crate) fn on_level_ground(&self) -> f64 {
        self.height.to_radians().sin()
    }

    /// Lightens or darkens a colour, which stays as it is on level ground.
    pub(crate) fn shade(&self, colour: &mut [u8], brightness: f64) {
        /// Slopes in full light and in full shadow keep some of their colour, so that it can still be read.
        const MOST_WHITE: f64 = 0.6;
        const MOST_BLACK: f64 = 0.67;
        let level = self.on_level_ground();
        for part in colour {
            let before = f64::from(*part);
            let after = if brightness <= level {
                before * (1.0 - (1.0 - brightness / level) * MOST_BLACK)
            } else {
                before + (255.0 - before) * (brightness - level) / (1.0 - level) * MOST_WHITE
            };
            *part = after.round() as u8;
        }
    }
}

/// Where the pixels of a raster lie, and how far that is on the ground.
pub(crate) struct Ground {
    /// GDAL's six numbers.
    transform: [f64; 6],
    /// Metres for each unit to the right and for each unit upwards, for rows spread evenly over the raster.
    scales: Vec<(f64, f64)>,
    /// How many pixels high the raster is.
    rows: usize,
}

/// The number of places from the first row to the last where the scale is measured.
const PLACES: usize = 257;

impl Ground {
    /// Without a coordinate system a unit counts as a metre, and without a position a pixel does.
    pub(crate) fn of(raster: &Raster) -> Ground {
        let transform = raster.transform().unwrap_or(Affine::UNPLACED.0);
        Ground {
            transform,
            scales: scales(raster, &transform).unwrap_or_else(|| vec![(1.0, 1.0)]),
            rows: raster.info().height,
        }
    }

    fn scale(&self, row: f64) -> (f64, f64) {
        let last = self.scales.len() - 1;
        let place = (row / self.rows as f64).clamp(0.0, 1.0) * last as f64;
        let (one, next) = (
            self.scales[place as usize],
            self.scales[(place as usize + 1).min(last)],
        );
        let between = |one: f64, next: f64| one + (next - one) * place.fract();
        (between(one.0, next.0), between(one.1, next.1))
    }
}

/// In metres on the earth, since a map in degrees or in Mercator's projection stretches it differently in every row.
fn scales(raster: &Raster, transform: &[f64; 6]) -> Option<Vec<(f64, f64)>> {
    let earth = match Surface::of(raster)? {
        Surface::Flat { unit } => return Some(vec![(unit, unit)]),
        Surface::Earth(earth) => earth,
    };
    let (width, height) = (raster.info().width as f64, raster.info().height as f64);
    let [x, across, x_down, y, y_across, down] = *transform;
    // Long enough that rounding does not matter, which it does for the width of a pixel of some millimetres.
    let side = (across.hypot(y_across) * width).max(x_down.hypot(down) * height) / 1000.0;
    let mut points = Vec::with_capacity(PLACES * 4);
    for place in 0..PLACES {
        let (column, row) = (width / 2.0, height * place as f64 / (PLACES - 1) as f64);
        let x = x + column * across + row * x_down;
        let y = y + column * y_across + row * down;
        let half = side / 2.0;
        points.extend([(x - half, y), (x + half, y), (x, y - half), (x, y + half)]);
    }
    let points = earth.in_space(points);
    let scales = points.as_chunks::<4>().0.iter().map(|&[a, b, c, d]| {
        let down = distance(c, d) / side;
        // At a pole all columns meet, and between them lies nothing.
        let across = (distance(a, b) / side).max(down / 1000.0);
        let is_real = across.is_finite() && down.is_finite() && down > 0.0;
        is_real.then_some((across, down))
    });
    let scales: Vec<_> = scales.collect();
    // Beyond the edge of the projection there is no ground. What lies there is as far as at the next place that has some.
    let first = *scales.iter().flatten().next()?;
    let mut last = first;
    let scales = scales.into_iter().map(|scale| {
        last = scale.unwrap_or(last);
        last
    });
    Some(scales.collect())
}

/// What the coordinates of a raster lie on.
pub(crate) enum Surface {
    /// A plane with a unit of this many metres, such as a building site.
    Flat {
        unit: f64,
    },
    Earth(Earth),
}

/// Takes coordinates to their places on the earth.
pub(crate) struct Earth {
    to_degrees: Option<Conversion>,
    ellipsoid: Ellipsoid,
}

impl Surface {
    /// `None` without a coordinate system, or with one that is incomplete.
    pub(crate) fn of(raster: &Raster) -> Option<Surface> {
        let mut reference = raster.dataset().spatial_ref().ok()?;
        reference.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
        let (is_geographic, is_projected) = (reference.is_geographic(), reference.is_projected());
        if !is_geographic && !is_projected {
            let unit = reference.linear_units();
            return (unit.is_finite() && unit > 0.0).then_some(Surface::Flat { unit });
        }
        let mut degrees = reference.geog_cs().ok()?;
        degrees.set_axis_mapping_strategy(AxisMappingStrategy::TraditionalGisOrder);
        let to_degrees = match is_geographic {
            true => None,
            false => Some(Conversion::from_to(&reference, &degrees).ok()?),
        };
        Some(Surface::Earth(Earth {
            to_degrees,
            ellipsoid: Ellipsoid {
                radius: reference.semi_major().ok()?,
                polar_radius: reference.semi_minor().ok()?,
                angle: degrees.angular_units(),
            },
        }))
    }
}

impl Earth {
    /// In metres from the middle of the earth. Not a number where the coordinates have no place on it.
    pub(crate) fn in_space(&self, mut points: Vec<(f64, f64)>) -> Vec<[f64; 3]> {
        if let Some(conversion) = &self.to_degrees {
            conversion.convert(&mut points);
        }
        let places = points.into_iter().map(|it| self.ellipsoid.in_space(it));
        places.collect()
    }
}

/// In a straight line, which is as good as along the ground for places so close together.
fn distance(one: [f64; 3], other: [f64; 3]) -> f64 {
    let squares = one.iter().zip(other).map(|(a, b)| (a - b).powi(2));
    squares.sum::<f64>().sqrt()
}

struct Ellipsoid {
    radius: f64,
    polar_radius: f64,
    /// Radians for each unit of longitude and latitude.
    angle: f64,
}

impl Ellipsoid {
    fn in_space(&self, (longitude, latitude): (f64, f64)) -> [f64; 3] {
        let (sin, cos) = (latitude * self.angle).sin_cos();
        let (east, start) = (longitude * self.angle).sin_cos();
        let squeezed = (self.polar_radius / self.radius).powi(2);
        let normal = self.radius / (cos * cos + squeezed * sin * sin).sqrt();
        [
            normal * cos * start,
            normal * cos * east,
            normal * squeezed * sin,
        ]
    }
}

/// Metres for each step in the values of a band. One that does not name its unit holds metres.
pub(crate) fn height_unit(raster: &Raster, band: usize) -> f64 {
    raster.band(band).map_or(1.0, |band| {
        let scale = band.scale().filter(|it| it.is_finite() && *it != 0.0);
        metres(&band.unit()) * scale.unwrap_or(1.0)
    })
}

/// How long one of this unit is. An unknown one counts as a metre.
fn metres(unit: &str) -> f64 {
    match unit.trim().to_lowercase().as_str() {
        "ft" | "foot" | "feet" | "international foot" => 0.3048,
        "us-ft" | "ftus" | "us survey foot" | "us survey feet" => 1200.0 / 3937.0,
        "dm" | "decimetre" | "decimeter" => 0.1,
        "cm" | "centimetre" | "centimeter" => 0.01,
        "mm" | "millimetre" | "millimeter" => 0.001,
        "km" | "kilometre" | "kilometer" => 1000.0,
        _ => 1.0,
    }
}

/// The pixels that were read of a band.
pub(crate) struct Heights<'a> {
    pub(crate) values: &'a [f64],
    pub(crate) is_missing: &'a dyn Fn(usize) -> bool,
    pub(crate) window: Window,
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// Metres for each step in the values.
    pub(crate) unit: f64,
}

impl Heights<'_> {
    /// How much of the light each pixel gets, from 0 to 1, by the slope that Horn (1981) gives a square of 3 x 3 pixels.
    ///
    /// A neighbour that is missing lies in line with the pixel and the neighbour opposite to it.
    pub(crate) fn brightness(&self, light: &Light, ground: &Ground) -> Vec<f64> {
        let (sin, cos) = light.direction.to_radians().sin_cos();
        let (up, along) = light.height.to_radians().sin_cos();
        let from = (sin * along, cos * along);
        let [_, across, x_down, _, y_across, down] = ground.transform;
        let columns = self.window.width as f64 / self.width as f64;
        let rows = self.window.height as f64 / self.height as f64;
        let higher = light.exaggeration * self.unit;

        let mut brightness = Vec::with_capacity(self.values.len());
        for row in 0..self.height {
            let middle = self.window.y as f64 + (row as f64 + 0.5) * rows;
            let (right, upwards) = ground.scale(middle);
            // One pixel to the right and one down, in metres.
            let (a, b) = (across * columns * right, y_across * columns * upwards);
            let (c, d) = (x_down * rows * right, down * rows * upwards);
            let size = a * d - b * c;
            for column in 0..self.width {
                let (to_right, to_bottom) = self.rises(column, row);
                let east = (to_right * d - to_bottom * b) / size * higher;
                let north = (to_bottom * a - to_right * c) / size * higher;
                let steep = (1.0 + east * east + north * north).sqrt();
                let light = (up - east * from.0 - north * from.1) / steep;
                brightness.push(match light.is_finite() {
                    true => light.max(0.0),
                    false => up,
                });
            }
        }
        brightness
    }

    /// How much the ground rises to the next pixel on the right, and to the next one below.
    fn rises(&self, column: usize, row: usize) -> (f64, f64) {
        let index = row * self.width + column;
        let centre = self.values[index];
        if (self.is_missing)(index) {
            return (0.0, 0.0);
        }
        let value = |right: isize, below: isize| {
            let column = column.checked_add_signed(right)?;
            let row = row.checked_add_signed(below)?;
            let index = row * self.width + column;
            let is_there = column < self.width && row < self.height && !(self.is_missing)(index);
            is_there.then(|| self.values[index])
        };
        let at = |right: isize, below: isize| {
            value(right, below).unwrap_or_else(|| {
                value(-right, -below).map_or(centre, |opposite| 2.0 * centre - opposite)
            })
        };
        let [a, b, c] = [-1, 0, 1].map(|right| at(right, -1));
        let (d, f) = (at(-1, 0), at(1, 0));
        let [g, h, i] = [-1, 0, 1].map(|right| at(right, 1));
        (
            ((c - a) + 2.0 * (f - d) + (i - g)) / 8.0,
            ((g - a) + 2.0 * (h - b) + (i - c)) / 8.0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WGS_84: Ellipsoid = Ellipsoid {
        radius: 6_378_137.0,
        polar_radius: 6_356_752.314_245,
        angle: 0.017_453_292_519_943_295,
    };

    /// Reference: pyproj 3.7.2, `Geod(ellps="WGS84").inv` for a hundredth of a degree.
    #[test]
    fn a_degree_is_as_long_as_it_is_on_the_earth() {
        let between = |one, other| distance(WGS_84.in_space(one), WGS_84.in_space(other));
        for (latitude, across, down) in DEGREES {
            let half = 0.005;
            let found = between((3.0 - half, latitude), (3.0 + half, latitude));
            assert!((found - across).abs() < 0.001, "{latitude}: {found}");
            let found = between((3.0, latitude - half), (3.0, latitude + half));
            assert!((found - down).abs() < 0.001, "{latitude}: {found}");
        }
    }

    const DEGREES: [(f64, f64, f64); 3] = [
        (0.0, 1_113.194_907_933, 1_105.742_758_244),
        (45.0, 788.468_350_439, 1_111.317_774_142),
        (80.0, 193.934_855_043, 1_116.599_404_114),
    ];

    #[test]
    fn colours_stay_on_level_ground_and_change_on_slopes() {
        let light = Light::USUAL;
        let shaded = |brightness| {
            let mut colour = [200, 100, 0];
            light.shade(&mut colour, brightness);
            colour
        };
        assert_eq!(shaded(light.on_level_ground()), [200, 100, 0]);
        assert_eq!(shaded(0.0), [66, 33, 0]);
        assert_eq!(shaded(1.0), [233, 193, 153]);
        // From straight above nothing is brighter than level ground.
        let above = Light {
            height: 90.0,
            ..light
        };
        let mut colour = [200, 100, 0];
        above.shade(&mut colour, 1.0);
        assert_eq!(colour, [200, 100, 0]);
    }

    #[test]
    fn units_of_height_are_known_by_their_usual_names() {
        assert_eq!(metres("ft"), 0.3048);
        assert_eq!(metres(" Metre "), 1.0);
        assert_eq!(metres(""), 1.0);
        assert!((metres("US survey foot") - 0.304_800_609_6).abs() < 1e-9);
    }
}
