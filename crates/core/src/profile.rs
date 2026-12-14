//! The values along a line, as for a section through a landscape.

use crate::error::{Error, Result};
use crate::identify::shortest;
use crate::placed::PlacedRaster;
use crate::raster::Window;
use crate::ruler::Ruler;
use crate::table::{Cell, Table};

/// The most places at which one line is looked at.
const MOST_POINTS: usize = 100_000;

/// Each side of the line is measured in this many pieces, since a straight side on a map can be a curve on the earth.
const PIECES: usize = 64;

/// How many places are read together, and the most pixels around them.
const TOGETHER: usize = 256;
const MOST_AROUND: usize = 1024 * 1024;

/// Places along a line on a map.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    /// Evenly spread, and one for each corner of the line.
    pub points: Vec<ProfilePoint>,
    /// Whether the distances are in metres. If not, they are in the units of the map.
    pub in_metres: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProfilePoint {
    /// From the start, along the line as the map shows it.
    pub distance: f64,
    /// On the map.
    pub place: (f64, f64),
}

/// What a band of a raster holds along a line.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileValues {
    /// For each place that of the nearest pixel, converted when the file says how. `None` where there is no data.
    pub values: Vec<Option<f64>>,
    /// What they are measured in, when the file says it.
    pub unit: Option<String>,
}

impl Profile {
    /// Places that lie `step` units of the map apart, or further on a line that is longer than 100,000 of them. `ruler` is
    /// that of the map.
    pub fn along(line: &[(f64, f64)], ruler: &Ruler, step: f64) -> Result<Profile> {
        if !(line.iter()).all(|place| place.0.is_finite() && place.1.is_finite()) {
            return Err(Error::new("the line has places that are not numbers"));
        }
        if !(step.is_finite() && step > 0.0) {
            return Err(Error::new("the places cannot lie this close together"));
        }
        let mut line = line.to_vec();
        line.dedup();
        if line.len() < 2 {
            return Err(Error::new("a line takes two places or more"));
        }
        let length = |side: &[(f64, f64)]| (side[1].0 - side[0].0).hypot(side[1].1 - side[0].1);
        let whole: f64 = line.windows(2).map(length).sum();
        let step = step.max(whole / MOST_POINTS as f64);
        let mut points = vec![ProfilePoint {
            distance: 0.0,
            place: line[0],
        }];
        let (mut reached, mut in_metres) = (0.0, true);
        for side in line.windows(2) {
            let at = |part: f64| {
                let between = |from: f64, to: f64| from + (to - from) * part;
                (between(side[0].0, side[1].0), between(side[0].1, side[1].1))
            };
            let count = ((length(side) / step).ceil() as usize).max(1);
            let pieces = count.min(PIECES);
            let mut ends = vec![reached];
            for piece in 0..pieces {
                let [from, to] = [piece, piece + 1].map(|it| at(it as f64 / pieces as f64));
                let measure = ruler
                    .length(&[from, to])
                    .ok_or_else(|| Error::new("a part of the line lies nowhere on the earth"))?;
                in_metres = measure.in_metres;
                reached += measure.value;
                ends.push(reached);
            }
            for index in 1..=count {
                let part = index as f64 / count as f64;
                let piece = ((part * pieces as f64) as usize).min(pieces - 1);
                let within = part * pieces as f64 - piece as f64;
                points.push(ProfilePoint {
                    distance: ends[piece] + (ends[piece + 1] - ends[piece]) * within,
                    // Exactly the corner, not what rounding makes of it.
                    place: if index == count { side[1] } else { at(part) },
                });
            }
        }
        Ok(Profile { points, in_metres })
    }

    /// The places with the values of some rasters, each with its name.
    pub fn table(&self, values: &[(&str, &[Option<f64>])]) -> Table {
        let titles = ["distance", "x", "y"].into_iter();
        let titles = titles.chain(values.iter().map(|(name, _)| *name));
        let rows = self.points.iter().enumerate().map(|(index, point)| {
            let numbers = [point.distance, point.place.0, point.place.1];
            let values = values.iter().map(|(_, values)| values[index].into());
            numbers
                .map(Cell::Number)
                .into_iter()
                .chain(values)
                .collect()
        });
        Table::new(titles.map(str::to_owned).collect(), rows.collect())
    }
}

impl PlacedRaster {
    /// The values of a band, counted from 1, along a line on the map.
    pub fn values_along(&self, profile: &Profile, band: usize) -> Result<ProfileValues> {
        let info = self.raster().info();
        let about = self.raster().number_band(band)?;
        let mut places: Vec<_> = profile.points.iter().map(|point| point.place).collect();
        self.find_pixels(&mut places);
        let pixels: Vec<Option<(usize, usize)>> = (places.into_iter())
            .map(|(x, y)| {
                let is_inside =
                    x >= 0.0 && y >= 0.0 && x < info.width as f64 && y < info.height as f64;
                is_inside.then_some((x as usize, y as usize))
            })
            .collect();
        let mut values = vec![None; pixels.len()];
        let mut start = 0;
        while start < pixels.len() {
            let (length, window) = together(&pixels[start..]);
            if let Some(window) = window {
                let part = start..start + length;
                self.read_pixels(band, window, &pixels[part.clone()], &mut values[part])?;
            }
            start += length;
        }
        let (scale, offset) = about.conversion;
        for value in values.iter_mut().flatten() {
            if about.data_type == "Float32" {
                *value = shortest(*value);
            }
            if (scale, offset) != (1.0, 0.0) {
                *value = *value * scale + offset;
            }
        }
        Ok(ProfileValues {
            values,
            unit: about.unit.clone(),
        })
    }

    fn read_pixels(
        &self,
        band: usize,
        window: Window,
        pixels: &[Option<(usize, usize)>],
        values: &mut [Option<f64>],
    ) -> Result<()> {
        let raster = self.raster();
        let read = raster.read(band, window, window.width, window.height)?;
        let opacity = match raster.info().opacity_band == Some(band) {
            true => None,
            false => raster.opacity(window, window.width, window.height)?,
        };
        let info = &raster.info().bands[band - 1];
        for (value, pixel) in values.iter_mut().zip(pixels) {
            let Some((column, row)) = *pixel else {
                continue;
            };
            let index = (row - window.y) * window.width + column - window.x;
            let is_hidden = (opacity.as_ref()).is_some_and(|opacity| opacity[index] == 0.0);
            *value = Some(read[index]).filter(|&value| !is_hidden && !info.is_missing(value));
        }
        Ok(())
    }
}

/// How many of the next places to read at once, and the pixels that hold them. `None` when all of them lie beside the raster.
fn together(places: &[Option<(usize, usize)>]) -> (usize, Option<Window>) {
    let mut around: Option<Window> = None;
    for (index, place) in places.iter().take(TOGETHER).enumerate() {
        let Some((x, y)) = *place else {
            continue;
        };
        let next = match around {
            None => Window {
                x,
                y,
                width: 1,
                height: 1,
            },
            Some(window) => {
                let (left, top) = (window.x.min(x), window.y.min(y));
                Window {
                    x: left,
                    y: top,
                    width: (window.x + window.width).max(x + 1) - left,
                    height: (window.y + window.height).max(y + 1) - top,
                }
            }
        };
        if next.width * next.height > MOST_AROUND {
            return (index, around);
        }
        around = Some(next);
    }
    (places.len().min(TOGETHER), around)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_far_apart_are_not_read_with_all_that_lies_between_them() {
        let near: Vec<_> = (0..1000).map(|index| Some((index, index / 2))).collect();
        let (count, window) = together(&near);
        let window = window.unwrap();
        assert_eq!((count, window.width, window.height), (256, 256, 128));
        let far = [None, Some((0, 0)), Some((100_000, 100_000)), None];
        let (count, window) = together(&far);
        assert_eq!((count, window.unwrap().width), (2, 1));
        assert_eq!(together(&far[2..]).0, 2);
        assert_eq!(together(&far[..1]), (1, None));
    }
}
