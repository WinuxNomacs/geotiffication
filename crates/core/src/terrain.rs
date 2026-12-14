//! What the shape of a surface says about each of its pixels.

use crate::numbers::Numbers;
use crate::raster::Window;
use crate::relief::{Ground, Heights, Light};

/// What to find out about every pixel of a surface, from its height and those of the eight around it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Terrain {
    /// How steep the ground is: in degrees, from 0 to 90, or in percent, where 100 is as steep as 45 degrees.
    Slope { in_percent: bool },
    /// The direction in which the ground falls, in degrees clockwise from the top of the map. Level ground has none.
    Aspect,
    /// How much of the light each place gets, from 1 to 255.
    Hillshade(Light),
    /// How much the heights around a pixel differ from its own: the root of the sum of the squares (Riley, 1999).
    Ruggedness,
    /// The difference between the highest and the lowest of the nine heights.
    Roughness,
    /// How much higher a pixel lies than the mean of those around it. Below 0 in hollows.
    Position,
}

impl Terrain {
    /// The kind of number that holds the result.
    pub(crate) fn numbers(self) -> Numbers {
        match self {
            Terrain::Hillshade(_) => Numbers::UInt8,
            _ => Numbers::Float32,
        }
    }

    /// The unit of the result, for a surface with this one.
    pub(crate) fn unit(self, of_surface: &str) -> String {
        match self {
            Terrain::Slope { in_percent: true } => "%",
            Terrain::Slope { in_percent: false } | Terrain::Aspect => "°",
            Terrain::Hillshade(_) => "",
            Terrain::Ruggedness | Terrain::Roughness | Terrain::Position => of_surface,
        }
        .to_owned()
    }

    pub(crate) fn is_possible(self) -> bool {
        match self {
            Terrain::Hillshade(light) => light.is_possible(),
            _ => true,
        }
    }
}

/// How to work it out for the pixels of one grid.
pub(crate) struct Survey {
    pub(crate) terrain: Terrain,
    pub(crate) ground: Ground,
    /// Metres for each step in the values.
    pub(crate) unit: f64,
}

impl Survey {
    /// Fills `found` for the rows of `inner` from `first` on. `values` are those of all pixels in `around`, a window of the
    /// grid, and `inner` lies inside that window. A pixel without data is not a number.
    pub(crate) fn run(
        &self,
        values: &[f64],
        around: Window,
        inner: Window,
        first: usize,
        found: &mut [f64],
    ) {
        let heights = Heights {
            values,
            is_missing: &|index| values[index].is_nan(),
            window: around,
            width: around.width,
            height: around.height,
            unit: self.unit,
        };
        for (index, found) in found.chunks_mut(inner.width).enumerate() {
            let row = inner.y + first + index;
            let steps = (self.ground).steps((around.y + row) as f64 + 0.5, (1.0, 1.0));
            for (index, found) in found.iter_mut().enumerate() {
                let Some(square) = heights.square(inner.x + index, row) else {
                    *found = f64::NAN;
                    continue;
                };
                let slope = || {
                    let (to_right, to_below) = square.rises();
                    steps.slope((to_right * self.unit, to_below * self.unit))
                };
                let heights = &square.0;
                let centre = heights[4];
                *found = match self.terrain {
                    Terrain::Slope { in_percent } => {
                        let (east, north) = slope();
                        let rise = east.hypot(north);
                        match in_percent {
                            true => rise * 100.0,
                            false => rise.atan().to_degrees(),
                        }
                    }
                    Terrain::Aspect => fall(slope()),
                    Terrain::Hillshade(light) => 1.0 + 254.0 * light.on(slope()),
                    Terrain::Ruggedness => {
                        let squares = heights.iter().map(|height| (height - centre).powi(2));
                        squares.sum::<f64>().sqrt()
                    }
                    Terrain::Roughness => {
                        let highest = heights.iter().copied().fold(centre, f64::max);
                        highest - heights.iter().copied().fold(centre, f64::min)
                    }
                    Terrain::Position => centre - (heights.iter().sum::<f64>() - centre) / 8.0,
                };
            }
        }
    }
}

/// The direction in which ground falls that rises this much to the east and to the north.
fn fall((east, north): (f64, f64)) -> f64 {
    if (east, north) == (0.0, 0.0) {
        return f64::NAN;
    }
    let direction = (-east).atan2(-north).to_degrees().rem_euclid(360.0);
    // What is just below 360 in 64 bits is 360 in 32.
    match direction as f32 >= 360.0 {
        true => 0.0,
        false => direction,
    }
}
