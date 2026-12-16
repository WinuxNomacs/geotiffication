//! How often the values of a band occur.

use std::collections::HashMap;

use crate::areas::PixelAreas;
use crate::compute::check_is_exact;
use crate::error::{Error, Result};
use crate::finish::Finish;
use crate::identify::shortest;
use crate::job::OnProgress;
use crate::raster::Raster;
use crate::style::Range;
use crate::table::{Cell, Table};

/// The most different values that are counted one by one.
pub const MOST_COUNTED: usize = 100_000;

/// The most steps of a histogram.
pub const MOST_STEPS: usize = 65_536;

/// As many steps as a chart can show.
const STEPS: usize = 256;

/// How many pixels have values in each of some equal steps.
#[derive(Debug, Clone, PartialEq)]
pub struct Histogram {
    pub range: Range,
    /// From the lowest step to the highest. A value between two steps belongs to the upper one.
    pub counts: Vec<u64>,
    /// From some of the pixels.
    pub is_estimate: bool,
}

impl Histogram {
    fn new(range: Range, steps: usize) -> Self {
        Histogram {
            range,
            counts: vec![0; steps],
            is_estimate: false,
        }
    }

    /// In what the values stand for: each times the first number plus the second one, as [`BandInfo::conversion`] has them.
    /// Stays as it is when these numbers make no sense.
    ///
    /// [`BandInfo::conversion`]: crate::BandInfo::conversion
    pub fn converted(mut self, (scale, offset): (f64, f64)) -> Self {
        let [low, high] = [self.range.low(), self.range.high()].map(|it| it * scale + offset);
        if let Some(range) = Range::new(low.min(high), low.max(high)).filter(|_| scale != 0.0) {
            self.range = range;
            if scale < 0.0 {
                self.counts.reverse();
            }
        }
        self
    }

    /// Where a step begins, or where the last one ends.
    pub fn edge(&self, step: usize) -> f64 {
        let part = step as f64 / self.counts.len() as f64;
        match step == self.counts.len() {
            true => self.range.high(),
            false => self.range.low() + (self.range.high() - self.range.low()) * part,
        }
    }

    /// The step that a value lies in.
    pub fn step(&self, value: f64) -> Option<usize> {
        if !(self.range.low()..=self.range.high()).contains(&value) {
            return None;
        }
        let last = self.counts.len() - 1;
        let part = (value - self.range.low()) / (self.range.high() - self.range.low());
        let step = ((part * self.counts.len() as f64) as usize).min(last);
        // Rounding can take a value that lies on an edge to the other side of it.
        Some(if value < self.edge(step) {
            step - 1
        } else if step < last && value >= self.edge(step + 1) {
            step + 1
        } else {
            step
        })
    }

    pub fn table(&self) -> Table {
        let rows = self.counts.iter().enumerate().map(|(step, &count)| {
            let [from, to] = [step, step + 1].map(|it| Cell::Number(self.edge(it)));
            vec![from, to, Cell::Count(count)]
        });
        let titles = ["from", "to", "pixels"].map(str::to_owned);
        Table::new(titles.to_vec(), rows.collect())
    }

    fn add(&mut self, value: f64) {
        if let Some(step) = self.step(value) {
            self.counts[step] += 1;
        }
    }
}

/// How many pixels hold each value.
#[derive(Debug, Clone, PartialEq)]
pub struct Counted {
    /// In rising order.
    pub values: Vec<ValueCount>,
    /// Whether the areas are in square metres. If not, they are in square units of the file, which has no known place.
    pub in_metres: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueCount {
    pub value: f64,
    pub pixels: u64,
    /// How much ground these pixels cover.
    pub area: f64,
}

impl Counted {
    /// The same as [`Histogram::converted`].
    pub fn converted(mut self, (scale, offset): (f64, f64)) -> Self {
        if scale.is_finite() && offset.is_finite() && scale != 0.0 {
            (self.values.iter_mut()).for_each(|it| it.value = it.value * scale + offset);
            if scale < 0.0 {
                self.values.reverse();
            }
        }
        self
    }

    pub fn table(&self) -> Table {
        let area = match self.in_metres {
            true => "square metres",
            false => "square units",
        };
        let rows = self.values.iter().map(|it| {
            let (value, area) = (Cell::Number(it.value), Cell::Number(it.area));
            vec![value, Cell::Count(it.pixels), area]
        });
        let titles = ["value", "pixels", area].map(str::to_owned);
        Table::new(titles.to_vec(), rows.collect())
    }
}

impl Raster {
    /// Counts every pixel of a band, counted from 1, in equal steps from one end of the range to the other.
    pub fn histogram(
        &self,
        band: usize,
        range: Range,
        steps: usize,
        on_progress: OnProgress,
    ) -> Result<Histogram> {
        if !(1..=MOST_STEPS).contains(&steps) {
            return Err(Error::new(format!(
                "a histogram can have 1 to {MOST_STEPS} steps"
            )));
        }
        let mut histogram = Histogram::new(with_width(range), steps);
        self.each_part(band, on_progress, &mut |_, values| {
            values.iter().for_each(|&value| histogram.add(value));
            Ok(())
        })?;
        Ok(histogram)
    }

    /// The same for a chart: quickly, so from samples in a large file, and in steps that suit the values. Leaves out what
    /// `finish` hides. `None` when there is no data.
    pub fn quick_histogram(&self, band: usize, finish: &Finish) -> Result<Option<Histogram>> {
        let (values, is_estimate) = self.sampled(band, finish)?;
        let ends = values
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), &value| {
                (low.min(value), high.max(value))
            });
        let Some(range) = Range::new(ends.0, ends.1) else {
            return Ok(None);
        };
        let data_type = &self.info().bands[band - 1].data_type;
        let is_whole = data_type == "Byte" || data_type.contains("Int");
        let mut histogram = match is_whole {
            // Steps that hold different numbers of whole values would look like a comb.
            true => {
                let all = range.high() - range.low() + 1.0;
                let wide = (all / STEPS as f64).ceil();
                let steps = (all / wide).ceil();
                let low = range.low() - 0.5;
                let range = Range::new(low, low + steps * wide).expect("both ends are numbers");
                Histogram::new(range, steps as usize)
            }
            false => Histogram::new(with_width(range), STEPS),
        };
        values.iter().for_each(|&value| histogram.add(value));
        histogram.is_estimate = is_estimate;
        Ok(Some(histogram))
    }

    /// Counts the pixels of each value of a band, counted from 1, and how much ground they cover. Fails when there are more
    /// than [`MOST_COUNTED`] different values.
    pub fn count_values(&self, band: usize, on_progress: OnProgress) -> Result<Counted> {
        let areas = PixelAreas::of(self);
        let data_type = &self.number_band(band)?.data_type;
        let holds_large = ["Int64", "UInt64"].contains(&data_type.as_str());
        let mut sizes = Vec::new();
        let mut counts: HashMap<u64, (u64, f64)> = HashMap::new();
        self.each_part(band, on_progress, &mut |window, values| {
            if holds_large {
                // Two of them can look the same here.
                values.iter().try_for_each(|&value| check_is_exact(value))?;
            }
            for (row, values) in values.chunks_exact(window.width).enumerate() {
                areas.row(window.y + row, window.x, window.width, &mut sizes);
                let mut start = 0;
                for same in values.chunk_by(|one, next| one == next) {
                    let area: f64 = sizes[start..start + same.len()].iter().sum();
                    start += same.len();
                    if same[0].is_nan() {
                        continue;
                    }
                    // So that 0 and -0 are the same.
                    let count = counts.entry((same[0] + 0.0).to_bits()).or_default();
                    count.0 += same.len() as u64;
                    count.1 += area;
                }
                if counts.len() > MOST_COUNTED {
                    return Err(Error::new(format!(
                        "band {band} holds more than {MOST_COUNTED} different values, which is too many to count one by one. A histogram counts them in steps"
                    )));
                }
            }
            Ok(())
        })?;
        let is_short = data_type == "Float32";
        let mut values: Vec<ValueCount> = (counts.into_iter())
            .map(|(value, (pixels, area))| ValueCount {
                value: match is_short {
                    true => shortest(f64::from_bits(value)),
                    false => f64::from_bits(value),
                },
                pixels,
                area,
            })
            .collect();
        values.sort_unstable_by(|one, next| one.value.total_cmp(&next.value));
        Ok(Counted {
            values,
            in_metres: areas.in_metres(),
        })
    }
}

/// One value alone lies in the middle of a range around it, as numpy has it.
fn with_width(range: Range) -> Range {
    match range.high() > range.low() {
        true => range,
        false => Range::new(range.low() - 0.5, range.high() + 0.5).unwrap_or(range),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// These edges are not exact in binary, so some values lie beside them by a rounding error.
    #[test]
    fn a_value_on_an_edge_belongs_to_the_step_that_begins_there() {
        let histogram = |steps| Histogram::new(Range::new(0.1, 1.0).unwrap(), steps);
        for steps in 1..300 {
            let histogram = histogram(steps);
            for step in 0..steps {
                let edge = histogram.edge(step);
                assert_eq!(histogram.step(edge), Some(step), "{steps}");
                let before = histogram.step(edge.next_down());
                assert_eq!(before, step.checked_sub(1), "{steps}");
            }
        }
        let histogram = histogram(10);
        assert_eq!(histogram.step(1.0), Some(9));
        assert_eq!(histogram.step(1.0_f64.next_up()), None);
        assert_eq!(histogram.step(f64::NAN), None);
    }
}
