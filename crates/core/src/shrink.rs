//! The pixels of an overview, worked out from a larger raster. They are the same that GDAL gives.

use crate::raster::Window;

/// Positions are not exact, so one this close to the edge of a pixel lies on it.
const NEARLY: f64 = 1e-8;

/// From the pixels of a raster to the larger ones of an overview, along both axes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shrinking {
    from: (usize, usize),
    to: (usize, usize),
}

/// The pixels that one of an overview covers along an axis: the first one, the end, and how much of the first and of the
/// last one it covers.
struct Span {
    start: usize,
    end: usize,
    first: f64,
    last: f64,
}

impl Shrinking {
    pub(crate) fn new(from: (usize, usize), to: (usize, usize)) -> Self {
        Shrinking { from, to }
    }

    /// How many pixels become one, along both axes.
    fn ratio(self) -> (f64, f64) {
        (
            self.from.0 as f64 / self.to.0 as f64,
            self.from.1 as f64 / self.to.1 as f64,
        )
    }

    pub(crate) fn pixels(self) -> f64 {
        let (across, down) = self.ratio();
        across * down
    }

    /// The pixels of the overview in which those of `window` have a part.
    pub(crate) fn reached(self, window: Window) -> Window {
        let along = |start: usize, length: usize, ratio: f64, whole: usize| {
            let end = ((start + length) as f64 / ratio - NEARLY).ceil() as usize;
            let start = ((start as f64 / ratio + NEARLY) as usize).min(whole - 1);
            (start, end.clamp(start + 1, whole) - start)
        };
        let ratio = self.ratio();
        let (x, width) = along(window.x, window.width, ratio.0, self.to.0);
        let (y, height) = along(window.y, window.height, ratio.1, self.to.1);
        Window {
            x,
            y,
            width,
            height,
        }
    }

    /// The pixels of the larger raster that these of the overview are made of.
    pub(crate) fn needed(self, window: Window) -> Window {
        let ratio = self.ratio();
        let along = |start: usize, length: usize, ratio: f64, whole: usize| {
            let end = span(start + length - 1, ratio, whole).end;
            let start = span(start, ratio, whole).start;
            (start, end - start)
        };
        let (x, width) = along(window.x, window.width, ratio.0, self.from.0);
        let (y, height) = along(window.y, window.height, ratio.1, self.from.1);
        Window {
            x,
            y,
            width,
            height,
        }
    }

    /// The pixel that stands for one of the overview where values cannot be mixed.
    pub(crate) fn nearest(self, x: usize, y: usize) -> (usize, usize) {
        let ratio = self.ratio();
        let along = |index: usize, ratio: f64, whole: usize| {
            ((0.5 + index as f64 * ratio) as usize).min(whole - 1)
        };
        (
            along(x, ratio.0, self.from.0),
            along(y, ratio.1, self.from.1),
        )
    }

    /// The means for the pixels of `target`. `values` are those of the window that is [`needed`](Self::needed). Only those
    /// that are `shown` count, and where there are none, the mean is not a number.
    pub(crate) fn average(
        self,
        target: Window,
        values: &[f64],
        shown: &[bool],
        means: &mut Vec<f64>,
    ) {
        let source = self.needed(target);
        let ratio = self.ratio();
        let columns: Vec<Span> = (target.x..target.x + target.width)
            .map(|x| span(x, ratio.0, self.from.0))
            .collect();
        means.clear();
        for y in target.y..target.y + target.height {
            let rows = span(y, ratio.1, self.from.1);
            for columns in &columns {
                let (mut sum, mut weights) = (0.0, 0.0);
                for row in rows.start..rows.end {
                    let start = (row - source.y) * source.width;
                    for column in columns.start..columns.end {
                        let index = start + column - source.x;
                        if shown[index] {
                            let weight = rows.weight(row) * columns.weight(column);
                            sum += values[index] * weight;
                            weights += weight;
                        }
                    }
                }
                means.push(if weights > 0.0 {
                    sum / weights
                } else {
                    f64::NAN
                });
            }
        }
    }
}

impl Span {
    fn weight(&self, index: usize) -> f64 {
        if index == self.start {
            self.first
        } else if index + 1 == self.end {
            self.last
        } else {
            1.0
        }
    }
}

fn span(index: usize, ratio: f64, whole: usize) -> Span {
    let (from, to) = (index as f64 * ratio, (index + 1) as f64 * ratio);
    let start = ((from + NEARLY) as usize).min(whole - 1);
    let end = ((to - NEARLY).ceil() as usize).clamp(start + 1, whole);
    Span {
        start,
        end,
        first: if end == start + 1 {
            1.0
        } else {
            1.0 - (from - start as f64)
        },
        last: 1.0 - (end as f64 - to),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn window(x: usize, y: usize, width: usize, height: usize) -> Window {
        Window {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_change_reaches_every_pixel_that_is_made_of_it_and_no_other() {
        for (from, to) in [((41, 30), (21, 15)), ((100, 7), (34, 3)), ((9, 9), (9, 1))] {
            let shrinking = Shrinking::new(from, to);
            for y in 0..from.1 {
                for x in 0..from.0 {
                    let reached = shrinking.reached(window(x, y, 1, 1));
                    for (over_y, over_x) in (0..to.1).flat_map(|y| (0..to.0).map(move |x| (y, x))) {
                        let here = window(over_x, over_y, 1, 1);
                        let is_part =
                            (shrinking.needed(here).overlap(window(x, y, 1, 1))).is_some();
                        assert_eq!(
                            reached.overlap(here).is_some(),
                            is_part,
                            "{x}, {y} of {from:?} and {over_x}, {over_y} of {to:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_mean_leaves_out_what_is_hidden_and_counts_parts_of_pixels() {
        let halves = Shrinking::new((4, 2), (2, 1));
        let values = [1.0, 2.0, 9.0, 9.0, 3.0, 100.0, 9.0, 9.0];
        let shown = [true, true, false, false, true, false, false, false];
        let mut means = Vec::new();
        halves.average(window(0, 0, 2, 1), &values, &shown, &mut means);
        assert_eq!(means[0], 2.0);
        assert!(means[1].is_nan());
        // Two pixels of three: each covers one and a half.
        let parts = Shrinking::new((3, 1), (2, 1));
        parts.average(window(0, 0, 2, 1), &[2.0, 8.0, 5.0], &[true; 3], &mut means);
        assert_eq!(means, [4.0, 6.0]);
    }
}
