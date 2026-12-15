//! Edits that work out new values from those the pixels have: filling from around, raising or lowering, multiplying and
//! smoothing. And which pixels a brush stroke covers.

use crate::cut::Fill;
use crate::gaps::Gaps;
use crate::numbers::Numbers;
use crate::raster::Window;
use crate::repaint::is_missing;

/// The most pixels of a piece that are worked out at once, without the margin around them.
const SIDE_AT_ONCE: usize = 1024;

/// The pixels that an edit may change, of those in its window.
pub(crate) enum Chosen {
    /// Those whose middle lies in a polygon.
    Outline(Fill),
    /// Those whose middle lies at most `radius` from a line, in columns and rows of the file.
    Stroke { line: Vec<(f64, f64)>, radius: f64 },
}

impl Chosen {
    pub(crate) fn inside(&self, window: Window) -> Vec<bool> {
        match self {
            Chosen::Outline(fill) => fill.inside(window),
            Chosen::Stroke { line, radius } => stroked(line, *radius, window),
        }
    }
}

/// Which pixels of the window have their middle near enough to the line, or that the line crosses, so that a thin brush leaves
/// no holes. A line of one point is a circle.
fn stroked(line: &[(f64, f64)], radius: f64, window: Window) -> Vec<bool> {
    let mut inside = vec![false; window.width * window.height];
    let sides = line.iter().zip(
        line.iter()
            .skip(1)
            .chain(line.last().filter(|_| line.len() == 1)),
    );
    for (&one, &other) in sides {
        // Only the pixels around this part of the line, so that a long stroke does not take long.
        let first = |a: f64, b: f64, start: usize| {
            ((a.min(b) - radius - 0.5).floor().max(start as f64)) as usize
        };
        let last = |a: f64, b: f64, end: usize| {
            ((a.max(b) + radius + 0.5).ceil().max(0.0) as usize).min(end)
        };
        let (x0, x1) = (
            first(one.0, other.0, window.x),
            last(one.0, other.0, window.x + window.width),
        );
        let (y0, y1) = (
            first(one.1, other.1, window.y),
            last(one.1, other.1, window.y + window.height),
        );
        for y in y0..y1 {
            for x in x0..x1 {
                let middle = (x as f64 + 0.5, y as f64 + 0.5);
                if distance(middle, one, other) <= radius || crosses(one, other, x, y) {
                    inside[(y - window.y) * window.width + x - window.x] = true;
                }
            }
        }
    }
    inside
}

/// Whether the line between two points passes through the pixel in column `x` and row `y`.
fn crosses(one: (f64, f64), other: (f64, f64), x: usize, y: usize) -> bool {
    let (x, y) = (x as f64, y as f64);
    let (dx, dy) = (other.0 - one.0, other.1 - one.1);
    // The part of the line, from 0 to 1, that lies within each side.
    let (mut from, mut to) = (0.0_f64, 1.0_f64);
    for (towards, room, is_far) in [
        (-dx, one.0 - x, false),
        (dx, x + 1.0 - one.0, true),
        (-dy, one.1 - y, false),
        (dy, y + 1.0 - one.1, true),
    ] {
        if towards == 0.0 {
            // Along the side: a line on the far side belongs to the next pixel.
            if room < 0.0 || is_far && room == 0.0 {
                return false;
            }
        } else if towards < 0.0 {
            from = from.max(room / towards);
        } else {
            to = to.min(room / towards);
        }
    }
    from <= to
}

/// From a point to the line between two others.
fn distance(point: (f64, f64), one: (f64, f64), other: (f64, f64)) -> f64 {
    let (dx, dy) = (other.0 - one.0, other.1 - one.1);
    let length = dx * dx + dy * dy;
    let along = match length > 0.0 {
        true => (((point.0 - one.0) * dx + (point.1 - one.1) * dy) / length).clamp(0.0, 1.0),
        false => 0.0,
    };
    (point.0 - one.0 - along * dx).hypot(point.1 - one.1 - along * dy)
}

pub(crate) enum How {
    /// The chosen pixels, or only those without data, get values from the data around them.
    Fill { gaps: Gaps, only_gaps: bool },
    /// Added to what each band means.
    Add,
    /// What each band means is multiplied by it.
    Multiply,
    /// A weighted mean of the pixels with data within the radius.
    Smooth { radius: usize },
}

/// A band that changes.
pub(crate) struct Band {
    pub(crate) band: usize,
    pub(crate) numbers: Numbers,
    /// The highest value it can hold, which some files keep lower than their kind of number allows.
    pub(crate) highest: f64,
    pub(crate) scale: f64,
    pub(crate) offset: f64,
    /// What is added or multiplied by, as the band means it.
    pub(crate) amount: f64,
}

pub(crate) struct Retouch {
    pub(crate) how: How,
    pub(crate) bands: Vec<Band>,
    pub(crate) nodata: Option<f64>,
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Counts {
    /// Values that the file could not hold, which became the nearest that it can.
    pub(crate) cut_off: u64,
    /// Pixels that filling found no data near enough for.
    pub(crate) out_of_reach: u64,
    /// Pixels that got a value.
    pub(crate) reached: u64,
    /// Pixels that filling was to give a value.
    pub(crate) targets: u64,
}

impl Retouch {
    /// How many pixels around those that change are needed to work them out.
    pub(crate) fn margin(&self) -> usize {
        match self.how {
            How::Fill { gaps, .. } => gaps.reach,
            How::Smooth { radius } => radius,
            How::Add | How::Multiply => 0,
        }
    }

    /// The parts of `part` that are worked out at once, so that the memory used stays bounded.
    pub(crate) fn steps(part: Window) -> impl Iterator<Item = Window> {
        (part.y..part.y + part.height)
            .step_by(SIDE_AT_ONCE)
            .flat_map(move |y| {
                (part.x..part.x + part.width)
                    .step_by(SIDE_AT_ONCE)
                    .map(move |x| Window {
                        x,
                        y,
                        width: SIDE_AT_ONCE.min(part.x + part.width - x),
                        height: SIDE_AT_ONCE.min(part.y + part.height - y),
                    })
            })
    }

    /// The new values of one band in `part`, in the order of its pixels, as the band stores them before they are fitted.
    /// `values` holds the pixels of `around`, with those without data not a number. `None` for a pixel that stays as it was.
    pub(crate) fn work_out(
        &self,
        band: &Band,
        values: &mut [f64],
        around: Window,
        part: Window,
        inside: &[bool],
    ) -> Vec<Option<f64>> {
        let within = Window {
            x: part.x - around.x,
            y: part.y - around.y,
            ..part
        };
        let at = |index: usize| {
            (within.y + index / part.width) * around.width + within.x + index % part.width
        };
        let (scale, offset, amount) = (band.scale, band.offset, band.amount);
        let changed =
            |index: usize, value: f64| (inside[index] && !value.is_nan()).then_some(value);
        match self.how {
            How::Add => (0..inside.len())
                .map(|index| changed(index, values[at(index)]).map(|value| value + amount / scale))
                .collect(),
            How::Multiply => (0..inside.len())
                .map(|index| {
                    let value = changed(index, values[at(index)])?;
                    Some(((value * scale + offset) * amount - offset) / scale)
                })
                .collect(),
            How::Smooth { radius } => {
                let smooth = smoothed(values, around.width, within, radius);
                (0..inside.len())
                    .map(|index| changed(index, values[at(index)]).map(|_| smooth[index]))
                    .collect()
            }
            How::Fill { gaps, only_gaps } => {
                let targets: Vec<bool> = (0..inside.len())
                    .map(|index| inside[index] && (!only_gaps || values[at(index)].is_nan()))
                    .collect();
                for (index, _) in targets.iter().enumerate().filter(|(_, is)| **is) {
                    values[at(index)] = f64::NAN;
                }
                let mut filled = Vec::new();
                gaps.fill(values, around.width, within, &mut filled);
                (targets.iter().zip(filled))
                    .map(|(&is_target, value)| (is_target && !value.is_nan()).then_some(value))
                    .collect()
            }
        }
    }

    /// The value that `band` stores for a worked-out one: rounded, cut off at its limits, and never the nodata value, which would
    /// take the pixel's data away.
    pub(crate) fn fit(&self, band: &Band, value: f64, counts: &mut Counts) -> f64 {
        let numbers = band.numbers;
        let (mut nearest, mut fits) = numbers.nearest(value);
        if nearest > band.highest {
            (nearest, fits) = (band.highest, false);
        }
        counts.cut_off += u64::from(!fits);
        if is_missing(numbers, self.nodata, nearest) {
            nearest = match numbers.beside(nearest) {
                beside if beside > band.highest => nearest - 1.0,
                beside => beside,
            };
        }
        nearest
    }
}

/// The pixels of `part` smoothed: each the mean of those with data at most `radius` columns and rows away, weighted by a bell
/// curve whose standard deviation is half the radius. Pixels without data do not count.
fn smoothed(values: &[f64], width: usize, part: Window, radius: usize) -> Vec<f64> {
    let height = values.len() / width;
    let sigma = radius as f64 / 2.0;
    let weights: Vec<f64> = (0..=radius)
        .map(|step| (-((step * step) as f64) / (2.0 * sigma * sigma)).exp())
        .collect();
    let rows = part.y.saturating_sub(radius)..(part.y + part.height + radius).min(height);
    // Across first: for each row and each column of the part, the weighted sum and the sum of the weights.
    let mut across = vec![(0.0, 0.0); rows.len() * part.width];
    for (line, y) in rows.clone().enumerate() {
        let row = &values[y * width..][..width];
        for column in 0..part.width {
            let x = part.x + column;
            let (mut sum, mut total) = (0.0, 0.0);
            for from in x.saturating_sub(radius)..(x + radius + 1).min(width) {
                let value = row[from];
                if !value.is_nan() {
                    let weight = weights[from.abs_diff(x)];
                    sum += value * weight;
                    total += weight;
                }
            }
            across[line * part.width + column] = (sum, total);
        }
    }
    // Then down.
    let mut smooth = Vec::with_capacity(part.width * part.height);
    for y in part.y..part.y + part.height {
        for column in 0..part.width {
            let (mut sum, mut total) = (0.0, 0.0);
            for from in y.saturating_sub(radius)..(y + radius + 1).min(height) {
                let (part_sum, part_total) = across[(from - rows.start) * part.width + column];
                let weight = weights[from.abs_diff(y)];
                sum += part_sum * weight;
                total += part_total * weight;
            }
            smooth.push(sum / total);
        }
    }
    smooth
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(width: usize, height: usize) -> Window {
        Window {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    #[test]
    fn a_stroke_covers_the_pixels_whose_middle_is_near_its_line() {
        let inside = stroked(&[(2.0, 2.5), (7.0, 2.5)], 1.0, all(10, 5));
        let rows: Vec<String> = (inside.chunks(10))
            .map(|row| row.iter().map(|&is| if is { '#' } else { '.' }).collect())
            .collect();
        let expected = [
            "..........",
            "..#####...",
            ".#######..",
            "..#####...",
            "..........",
        ];
        assert_eq!(rows, expected);
        // A click paints a circle, and only what lies in the window counts.
        let window = Window {
            x: 3,
            y: 3,
            width: 2,
            height: 2,
        };
        assert_eq!(
            stroked(&[(3.0, 3.0)], 1.0, window),
            [true, false, false, false]
        );
        // A thin one takes the pixels that it passes through.
        let row = |line: &[(f64, f64)]| stroked(line, 0.05, all(5, 2));
        let (no, yes) = (false, true);
        assert_eq!(
            row(&[(0.2, 0.5), (3.7, 0.5)]),
            [yes, yes, yes, yes, no, no, no, no, no, no]
        );
        assert_eq!(
            row(&[(2.9, 1.1)]),
            [no, no, no, no, no, no, no, yes, no, no]
        );
        assert_eq!(
            row(&[(0.5, 0.2), (4.5, 1.8)]),
            [yes, yes, yes, no, no, no, no, yes, yes, yes]
        );
    }

    #[test]
    fn smoothing_is_the_same_as_working_out_each_pixel_by_itself() {
        let (width, height, radius) = (23, 17, 4);
        let values: Vec<f64> = (0..width * height)
            .map(|index| match index % 7 {
                3 => f64::NAN,
                _ => ((index * 37) % 101) as f64,
            })
            .collect();
        let part = Window {
            x: 3,
            y: 2,
            width: 15,
            height: 12,
        };
        let smooth = smoothed(&values, width, part, radius);
        let sigma = radius as f64 / 2.0;
        for (index, &value) in smooth.iter().enumerate() {
            let (x, y) = (part.x + index % part.width, part.y + index / part.width);
            let (mut sum, mut total) = (0.0, 0.0);
            for (from, &other) in values.iter().enumerate() {
                let (dx, dy) = ((from % width).abs_diff(x), (from / width).abs_diff(y));
                if dx <= radius && dy <= radius && !other.is_nan() {
                    let weight = (-((dx * dx + dy * dy) as f64) / (2.0 * sigma * sigma)).exp();
                    sum += other * weight;
                    total += weight;
                }
            }
            assert!((value - sum / total).abs() < 1e-9, "{x}, {y}");
        }
    }
}
