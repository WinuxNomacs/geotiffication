//! Light and shadow on heights, so that their relief can be seen.

use gdal::spatial_ref::{AxisMappingStrategy, SpatialRef};

use crate::crs::Conversion;
use crate::error::{Error, Result, printable};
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

    /// How much of the light a slope gets, from 0 to 1. It rises this much for each metre to the east and to the north.
    pub(crate) fn on(&self, (east, north): (f64, f64)) -> f64 {
        let (sin, cos) = self.direction.to_radians().sin_cos();
        let (up, along) = self.height.to_radians().sin_cos();
        let (east, north) = (east * self.exaggeration, north * self.exaggeration);
        let steep = (1.0 + east * east + north * north).sqrt();
        let light = (up - east * sin * along - north * cos * along) / steep;
        match light.is_finite() {
            true => light.max(0.0),
            false => up,
        }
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
    /// For rows spread evenly over the raster.
    scales: Vec<Scale>,
    /// How many pixels high the raster is.
    rows: usize,
}

/// How far it is on the ground, in metres, when the coordinates change by one unit. North is where they go upwards. Where a map
/// shears the earth, as a sinusoidal one does far from its middle, the way to the right is not at right angles to that.
#[derive(Clone, Copy)]
struct Scale {
    /// One unit to the right, to the east and to the north.
    right: (f64, f64),
    /// One unit upwards.
    upwards: f64,
}

impl Scale {
    fn even(unit: f64) -> Scale {
        Scale {
            right: (unit, 0.0),
            upwards: unit,
        }
    }
}

/// The number of places from the first row to the last where the scale is measured.
const PLACES: usize = 257;

impl Ground {
    /// Without a coordinate system a unit counts as a metre, and without a position a pixel does.
    pub(crate) fn of(raster: &Raster) -> Ground {
        let transform = raster.transform().unwrap_or(Affine::UNPLACED.0);
        let crs = raster.dataset().spatial_ref().ok();
        let info = raster.info();
        Ground::under(crs.as_ref(), transform, (info.width, info.height))
    }

    /// The same for pixels that are not those of a file.
    pub(crate) fn under(
        crs: Option<&SpatialRef>,
        transform: [f64; 6],
        size: (usize, usize),
    ) -> Ground {
        let scales = crs.and_then(|crs| scales(crs, &transform, size));
        Ground {
            transform,
            scales: scales.unwrap_or_else(|| vec![Scale::even(1.0)]),
            rows: size.1,
        }
    }

    /// For a place this many rows down, and for squares that are so many pixels wide and high.
    pub(crate) fn steps(&self, row: f64, (columns, rows): (f64, f64)) -> Steps {
        let [_, across, x_down, _, y_across, down] = self.transform;
        let Scale { right, upwards } = self.scale(row);
        let on_ground = |x: f64, y: f64| (x * right.0, x * right.1 + y * upwards);
        Steps {
            right: on_ground(across * columns, y_across * columns),
            below: on_ground(x_down * rows, down * rows),
        }
    }

    fn scale(&self, row: f64) -> Scale {
        let last = self.scales.len() - 1;
        let place = (row / self.rows as f64).clamp(0.0, 1.0) * last as f64;
        let (one, next) = (
            self.scales[place as usize],
            self.scales[(place as usize + 1).min(last)],
        );
        let between = |one: f64, next: f64| one + (next - one) * place.fract();
        Scale {
            right: (
                between(one.right.0, next.right.0),
                between(one.right.1, next.right.1),
            ),
            upwards: between(one.upwards, next.upwards),
        }
    }
}

/// How far it is from one square to the next on the right and to the next one below, in metres to the east and to the north.
#[derive(Clone, Copy)]
pub(crate) struct Steps {
    right: (f64, f64),
    below: (f64, f64),
}

impl Steps {
    /// How much the ground rises for each metre to the east and to the north, from its rise to the next square on the right
    /// and to the next one below.
    pub(crate) fn slope(&self, (to_right, to_below): (f64, f64)) -> (f64, f64) {
        let ((a, b), (c, d)) = (self.right, self.below);
        let size = a * d - b * c;
        (
            (to_right * d - to_below * b) / size,
            (to_below * a - to_right * c) / size,
        )
    }
}

/// In metres on the earth, since a map in degrees or in Mercator's projection stretches it differently in every row.
fn scales(
    crs: &SpatialRef,
    transform: &[f64; 6],
    (width, height): (usize, usize),
) -> Option<Vec<Scale>> {
    let earth = match Surface::under(crs)? {
        Surface::Flat { unit } => return Some(vec![Scale::even(unit)]),
        Surface::Earth(earth) => earth,
    };
    let (width, height) = (width as f64, height as f64);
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
        let upwards = distance(c, d) / side;
        let across = distance(a, b) / side;
        let along: f64 = (0..3)
            .map(|axis| (b[axis] - a[axis]) * (d[axis] - c[axis]))
            .sum();
        let north = along / (side * side) / upwards;
        // At a pole all columns meet, and between them lies nothing.
        let east = (across * across - north * north).max(0.0).sqrt();
        let east = east.max(upwards / 1000.0);
        let is_real = across.is_finite() && upwards.is_finite() && upwards > 0.0;
        is_real.then_some(Scale {
            right: (east, north),
            upwards,
        })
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
    pub(crate) fn under(crs: &SpatialRef) -> Option<Surface> {
        let mut reference = crs.clone();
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

/// Metres for each step in the values of a band, to show it. One that does not name its unit holds metres, and so does one whose
/// unit is not known.
pub(crate) fn height_unit(raster: &Raster, band: usize) -> f64 {
    raster.band(band).map_or(1.0, |band| {
        let scale = band.scale().filter(|it| it.is_finite() && *it != 0.0);
        metres(&band.unit()).unwrap_or(1.0) * scale.unwrap_or(1.0)
    })
}

/// How long one of this unit is. Without a name it is a metre. `None` when it is not known, since a guess would be wrong by a
/// factor that nobody sees.
fn metres(unit: &str) -> Option<f64> {
    let unit = unit.trim().to_lowercase().replace("u.s.", "us");
    if unit.is_empty() {
        return Some(1.0);
    }
    // As in "US survey foot", "foot (US)", "Foot_US", "us-ft" and "ftUS".
    let words = unit.split(|sign: char| !sign.is_alphanumeric());
    let (about, name): (Vec<&str>, Vec<&str>) = (words.filter(|word| !word.is_empty()))
        .partition(|word| ["us", "survey", "international", "intl"].contains(word));
    let name = name.concat();
    let plain = (name.strip_prefix("us")).or_else(|| name.strip_suffix("us"));
    let is_american = plain.is_some() || about.iter().any(|word| ["us", "survey"].contains(word));
    let foot = match is_american {
        true => 1200.0 / 3937.0,
        false => 0.3048,
    };
    Some(match plain.unwrap_or(&name) {
        "ft" | "foot" | "feet" => foot,
        "in" | "inch" | "inches" => foot / 12.0,
        "yd" | "yard" | "yards" => foot * 3.0,
        "fathom" | "fathoms" => foot * 6.0,
        "mi" | "mile" | "miles" => foot * 5280.0,
        "m" | "metre" | "meter" | "metres" | "meters" => 1.0,
        "dm" | "decimetre" | "decimeter" | "decimetres" | "decimeters" => 0.1,
        "cm" | "centimetre" | "centimeter" | "centimetres" | "centimeters" => 0.01,
        "mm" | "millimetre" | "millimeter" | "millimetres" | "millimeters" => 0.001,
        "km" | "kilometre" | "kilometer" | "kilometres" | "kilometers" => 1000.0,
        _ => return None,
    })
}

/// The same, to compute with.
pub(crate) fn metres_of(unit: Option<&str>) -> Result<f64> {
    let unit = unit.unwrap_or_default();
    metres(unit).ok_or_else(|| {
        Error::new(format!(
            "its values are in \"{}\", which is not known as a unit of length. Give the band another unit first, such as m or ft",
            printable(unit)
        ))
    })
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
    /// How much of the light each pixel gets, from 0 to 1.
    pub(crate) fn brightness(&self, light: &Light, ground: &Ground) -> Vec<f64> {
        let columns = self.window.width as f64 / self.width as f64;
        let rows = self.window.height as f64 / self.height as f64;
        let mut brightness = Vec::with_capacity(self.values.len());
        for row in 0..self.height {
            let middle = self.window.y as f64 + (row as f64 + 0.5) * rows;
            let steps = ground.steps(middle, (columns, rows));
            for column in 0..self.width {
                let rises = self.square(column, row).map(|square| square.rises());
                let (to_right, to_below) = rises.unwrap_or_default();
                brightness
                    .push(light.on(steps.slope((to_right * self.unit, to_below * self.unit))));
            }
        }
        brightness
    }

    /// The pixel and those around it. `None` when the pixel itself is missing.
    ///
    /// Where a neighbour is missing, the ground goes on evenly: one at a side lies in line with the pixel and the neighbour
    /// opposite to it, and one at a corner where the two sides beside it lead.
    pub(crate) fn square(&self, column: usize, row: usize) -> Option<Square> {
        let index = row * self.width + column;
        if (self.is_missing)(index) {
            return None;
        }
        let centre = self.values[index];
        let found = |place: usize| {
            let column = (column + place % 3).checked_sub(1)?;
            let row = (row + place / 3).checked_sub(1)?;
            let index = row * self.width + column;
            let is_there = column < self.width && row < self.height && !(self.is_missing)(index);
            is_there.then(|| self.values[index])
        };
        let side = |place: usize| {
            found(place).unwrap_or_else(|| {
                found(8 - place).map_or(centre, |opposite| 2.0 * centre - opposite)
            })
        };
        let [above, left, right, below] = [1, 3, 5, 7].map(side);
        let corner =
            |place: usize, one: f64, other: f64| found(place).unwrap_or(one + other - centre);
        Some(Square([
            corner(0, above, left),
            above,
            corner(2, above, right),
            left,
            centre,
            right,
            corner(6, below, left),
            below,
            corner(8, below, right),
        ]))
    }
}

/// A pixel in the middle of its eight neighbours, row by row.
pub(crate) struct Square(pub(crate) [f64; 9]);

impl Square {
    /// How much the ground rises to the next pixel on the right, and to the next one below, as Horn (1981) finds it.
    pub(crate) fn rises(&self) -> (f64, f64) {
        let [a, b, c, d, _, f, g, h, i] = self.0;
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

    /// Far from the middle of a sinusoidal map, lines that go up on it go far to the side on the ground.
    #[test]
    fn a_slope_is_that_of_the_ground_also_where_the_map_shears_it() {
        const RADIUS: f64 = 6_371_007.181;
        let definition = format!("+proj=sinu +lon_0=0 +R={RADIUS} +units=m +no_defs");
        let crs = SpatialRef::from_definition(&definition).unwrap();
        // At 60 degrees east and 45 degrees north, with pixels of 100 metres.
        let (longitude, latitude) = (60_f64.to_radians(), 45_f64.to_radians());
        let corner = (RADIUS * longitude * latitude.cos(), RADIUS * latitude);
        let ground = Ground::under(
            Some(&crs),
            [corner.0, 100.0, 0.0, corner.1, 0.0, -100.0],
            (2, 2),
        );
        // The ground rises by a tenth to the east, and by a fifth to the north.
        let height = |x: f64, y: f64| {
            let north = y / RADIUS;
            let east = x / (RADIUS * north.cos());
            let to_east = (east - longitude) * RADIUS * latitude.cos();
            0.1 * to_east + 0.2 * (north - latitude) * RADIUS
        };
        let here = height(corner.0, corner.1);
        let rises = (
            height(corner.0 + 100.0, corner.1) - here,
            height(corner.0, corner.1 - 100.0) - here,
        );
        let (east, north) = ground.steps(0.0, (1.0, 1.0)).slope(rises);
        let steepness = east.hypot(north);
        assert!((steepness - 0.1_f64.hypot(0.2)).abs() < 1e-4, "{steepness}");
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
        for unit in ["", "m", " Metre ", "meters"] {
            assert_eq!(metres(unit), Some(1.0), "{unit}");
        }
        for unit in ["ft", "Feet", "international foot"] {
            assert_eq!(metres(unit), Some(0.3048), "{unit}");
        }
        for unit in [
            "US survey foot",
            "us-ft",
            "ftUS",
            "US foot",
            "foot (US)",
            "Foot_US",
            "U.S. survey feet",
        ] {
            let found = metres(unit).unwrap();
            assert!((found - 0.304_800_609_6).abs() < 1e-9, "{unit}: {found}");
        }
        assert!((metres("yard").unwrap() - 0.9144).abs() < 1e-12);
        assert!((metres("inches").unwrap() - 0.0254).abs() < 1e-12);
        // None of these is a length that is known.
        for unit in ["m/s", "m²", "m^2", "°C", "dB", "s", "us", "?", "furlong"] {
            assert_eq!(metres(unit), None, "{unit}");
        }
    }
}
