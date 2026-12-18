//! Filling gaps: pixels without data get a value from the data around them.

use std::num::NonZero;
use std::thread;

use crate::compute::join_all;
use crate::raster::Window;
use crate::smooth::smoothed;

/// How far from a gap data can be used, in pixels. All of it has to be in memory at once.
pub const FARTHEST: usize = 1000;

/// How far from a gap data can be used, in pixels, unless told otherwise.
pub const USUAL_REACH: usize = 100;

/// No row holds data here.
const NONE: usize = usize::MAX;

/// How gaps get values from the data around them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FillGaps {
    /// How far away that data may lie, in pixels, from 1 to [`FARTHEST`].
    pub distance: usize,
    /// Smooths the filled pixels, and no others, within this radius, from 1 to [`SMOOTHEST`](crate::SMOOTHEST).
    pub smoothing: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Gaps {
    /// The farthest that data may lie from a gap, in pixels.
    pub(crate) reach: usize,
    /// Whether a new value may lie between those around it. Otherwise it is the nearest one, as classes need.
    pub(crate) mixes: bool,
    /// The radius within which filled pixels are smoothed. 0 leaves them as they are.
    pub(crate) smoothing: usize,
}

impl Gaps {
    /// How many pixels around a part are needed, for it to get the same values as in the whole.
    pub(crate) fn margin(&self) -> usize {
        self.reach + self.smoothing
    }

    /// The values of the pixels in `part`, with the gaps filled that have data near enough. `values` holds one band, `width`
    /// pixels wide, in which a pixel without data is not a number.
    ///
    /// As `GDALFillNodata` does: the nearest data in each quarter around the gap counts, the more the nearer it lies. Where the
    /// nearest pixel changes from one to another, that leaves a seam, which smoothing evens out.
    pub(crate) fn fill(&self, values: &[f64], width: usize, part: Window, filled: &mut Vec<f64>) {
        let rows = values.chunks_exact(width).skip(part.y).take(part.height);
        let mut pixels = rows.flat_map(|row| &row[part.x..part.x + part.width]);
        if self.smoothing == 0 || !pixels.any(|value| value.is_nan()) {
            return self.fill_plainly(values, width, part, filled);
        }
        // What is filled beside the part counts too, or a seam would show at its edge.
        let height = values.len() / width;
        let (x, y) = (
            part.x.saturating_sub(self.smoothing),
            part.y.saturating_sub(self.smoothing),
        );
        let wide = Window {
            x,
            y,
            width: (part.x + part.width + self.smoothing).min(width) - x,
            height: (part.y + part.height + self.smoothing).min(height) - y,
        };
        let mut plain = Vec::new();
        self.fill_plainly(values, width, wide, &mut plain);
        filled.clear();
        filled.resize(part.width * part.height, f64::NAN);
        let threads = thread::available_parallelism().map_or(1, NonZero::get);
        let rows = part.height.div_ceil(threads);
        thread::scope(|scope| {
            let mut threads = Vec::new();
            for (index, filled) in filled.chunks_mut(rows * part.width).enumerate() {
                let (plain, first) = (&plain, index * rows);
                let own = Window {
                    x: part.x - x,
                    y: part.y - y + first,
                    width: part.width,
                    height: filled.len() / part.width,
                };
                threads.push(scope.spawn(move || {
                    let smooth = smoothed(plain, wide.width, own, self.smoothing);
                    for (index, filled) in filled.iter_mut().enumerate() {
                        let (column, row) = (index % part.width, index / part.width);
                        let old = values[(part.y + first + row) * width + part.x + column];
                        let plain = plain[(own.y + row) * wide.width + own.x + column];
                        // A pixel with data stays, and so does a gap that nothing reaches.
                        *filled = match old.is_nan() && !plain.is_nan() {
                            true => smooth[index],
                            false => old,
                        };
                    }
                }));
            }
            join_all(threads);
        });
    }

    fn fill_plainly(&self, values: &[f64], width: usize, part: Window, filled: &mut Vec<f64>) {
        filled.clear();
        for row in values.chunks_exact(width).skip(part.y).take(part.height) {
            filled.extend_from_slice(&row[part.x..part.x + part.width]);
        }
        if !filled.iter().any(|value| value.is_nan()) {
            return;
        }
        let threads = thread::available_parallelism().map_or(1, NonZero::get);
        let rows = part.height.div_ceil(threads);
        thread::scope(|scope| {
            let mut threads = Vec::new();
            for (index, filled) in filled.chunks_mut(rows * part.width).enumerate() {
                let first = part.y + index * rows;
                threads
                    .push(scope.spawn(move || self.fill_rows(values, width, part, first, filled)));
            }
            join_all(threads);
        });
    }

    /// Fills the rows of the part from `first` on.
    fn fill_rows(
        &self,
        values: &[f64],
        width: usize,
        part: Window,
        first: usize,
        filled: &mut [f64],
    ) {
        let height = values.len() / width;
        let has_data = |x: usize, y: usize| !values[y * width + x].is_nan();
        // For each column, the nearest rows with data: the first includes the row itself, the second does not.
        let mut above = vec![NONE; width];
        let mut below = vec![first; width];
        for y in first.saturating_sub(self.reach)..first {
            for (x, above) in above.iter_mut().enumerate() {
                if has_data(x, y) {
                    *above = y;
                }
            }
        }
        // How many columns before this one have data near enough.
        let mut usable = vec![0_usize; width + 1];
        for (row, filled) in filled.chunks_exact_mut(part.width).enumerate() {
            let y = first + row;
            for x in 0..width {
                if has_data(x, y) {
                    above[x] = y;
                }
                if below[x] != NONE && below[x] <= y {
                    below[x] = (y + 1..height)
                        .find(|&below| has_data(x, below))
                        .unwrap_or(NONE);
                }
                let is_near = |row: usize| row != NONE && row.abs_diff(y) <= self.reach;
                usable[x + 1] = usable[x] + usize::from(is_near(above[x]) || is_near(below[x]));
            }
            for (offset, value) in filled.iter_mut().enumerate() {
                let x = part.x + offset;
                let (from, to) = (
                    x.saturating_sub(self.reach),
                    (x + self.reach + 1).min(width),
                );
                if !value.is_nan() || usable[to] == usable[from] {
                    continue;
                }
                let place = Place { x, y, width };
                if let Some(found) = self.around(values, place, &above, &below) {
                    *value = found;
                }
            }
        }
    }

    fn around(
        &self,
        values: &[f64],
        place: Place,
        above: &[usize],
        below: &[usize],
    ) -> Option<f64> {
        let Place { x, y, width } = place;
        // The distance, and the value.
        let mut quarters = [(f64::INFINITY, 0.0); 4];
        let look = |quarter: &mut (f64, f64), column: usize, row: usize| {
            if row == NONE {
                return;
            }
            let distance = column.abs_diff(x).pow(2) + row.abs_diff(y).pow(2);
            // The root is rounded, so this also decides between two at the same distance as GDAL does.
            if (distance as f64) < quarter.0 * quarter.0 {
                *quarter = ((distance as f64).sqrt(), values[row * width + column]);
            }
        };
        for step in 0..=self.reach {
            // What lies farther to the side is farther away than all that was found.
            if quarters.iter().all(|quarter| step as f64 > quarter.0) {
                break;
            }
            if let Some(column) = x.checked_sub(step) {
                look(&mut quarters[0], column, above[column]);
                look(&mut quarters[1], column, below[column]);
            }
            if step > 0 && x + step < width {
                look(&mut quarters[2], x + step, above[x + step]);
                look(&mut quarters[3], x + step, below[x + step]);
            }
        }
        let near = (quarters.into_iter()).filter(|quarter| quarter.0 <= self.reach as f64);
        if !self.mixes {
            return near
                .min_by(|one, other| one.0.total_cmp(&other.0))
                .map(|quarter| quarter.1);
        }
        let (sum, weights) = near.fold((0.0, 0.0), |(sum, weights), (distance, value)| {
            let weight = 1.0 / distance;
            (sum + value * weight, weights + weight)
        });
        (weights > 0.0).then(|| sum / weights)
    }
}

/// A gap in a band that is `width` pixels wide.
#[derive(Clone, Copy)]
struct Place {
    x: usize,
    y: usize,
    width: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAP: f64 = f64::NAN;

    fn fill(gaps: Gaps, values: &[f64], width: usize, part: Window) -> Vec<f64> {
        let mut filled = Vec::new();
        gaps.fill(values, width, part, &mut filled);
        filled
    }

    fn all(width: usize, height: usize) -> Window {
        Window {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    #[test]
    fn near_data_counts_more_and_far_data_does_not_count() {
        let gaps = Gaps {
            reach: 3,
            mixes: true,
            smoothing: 0,
        };
        let row = [10.0, GAP, GAP, GAP, 50.0, GAP, GAP, GAP, GAP];
        let filled = fill(gaps, &row, 9, all(9, 1));
        for (value, expected) in filled
            .iter()
            .zip([10.0, 20.0, 30.0, 40.0, 50.0, 50.0, 50.0, 50.0])
        {
            assert!((value - expected).abs() < 1e-9, "{filled:?}");
        }
        assert!(filled[8].is_nan());
    }

    #[test]
    fn classes_take_the_nearest_value() {
        let gaps = Gaps {
            reach: 5,
            mixes: false,
            smoothing: 0,
        };
        let filled = fill(gaps, &[1.0, GAP, GAP, GAP, 7.0], 5, all(5, 1));
        assert_eq!(filled[1], 1.0);
        assert_eq!(filled[3], 7.0);
    }

    #[test]
    fn a_part_gets_the_same_values_as_the_whole() {
        let (width, height) = (60, 50);
        let values: Vec<f64> = (0..width * height)
            .map(|index| {
                let (x, y) = (index % width, index / width);
                // Data in one place of 23, and none in a large square.
                let is_gap = index * 7 % 23 != 0 || x / 20 == 1 && y / 20 == 1;
                if is_gap { GAP } else { index as f64 }
            })
            .collect();
        for smoothing in [0, 4] {
            let gaps = Gaps {
                reach: 8,
                mixes: true,
                smoothing,
            };
            let whole = fill(gaps, &values, width, all(width, height));
            let part = Window {
                x: 15,
                y: 13,
                width: 30,
                height: 25,
            };
            let filled = fill(gaps, &values, width, part);
            let mut is_empty_somewhere = false;
            for (index, value) in filled.iter().enumerate() {
                let (x, y) = (part.x + index % part.width, part.y + index / part.width);
                let expected = whole[y * width + x];
                assert!(value.to_bits() == expected.to_bits(), "{x}, {y}");
                is_empty_somewhere |= value.is_nan();
            }
            assert!(is_empty_somewhere);
        }
    }

    #[test]
    fn smoothing_changes_only_what_was_filled_and_takes_the_rest_into_account() {
        let (width, height, smoothing) = (40, 30, 3);
        let is_gap = |index: usize| {
            let (x, y) = (index % width, index / width);
            (10..24).contains(&x) && (8..20).contains(&y) || x > 34
        };
        let values: Vec<f64> = (0..width * height)
            .map(|index| match is_gap(index) {
                true => GAP,
                false => (index * 37 % 101) as f64,
            })
            .collect();
        let plain = Gaps {
            reach: 3,
            mixes: true,
            smoothing: 0,
        };
        let filled = fill(plain, &values, width, all(width, height));
        let smooth = Gaps { smoothing, ..plain };
        let smooth = fill(smooth, &values, width, all(width, height));
        // Each pixel by itself, from the plain fill.
        let expected = smoothed(&filled, width, all(width, height), smoothing);
        let (mut changed, mut empty) = (0, 0);
        for index in 0..values.len() {
            let value = smooth[index];
            if !is_gap(index) {
                assert_eq!(value, values[index], "{index}");
            } else if filled[index].is_nan() {
                assert!(value.is_nan(), "{index}");
                empty += 1;
            } else {
                assert!((value - expected[index]).abs() < 1e-9, "{index}");
                changed += usize::from((value - filled[index]).abs() > 0.1);
            }
        }
        assert!(changed > 50 && empty > 0, "{changed} {empty}");
    }
}
