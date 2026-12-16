use crate::error::{Error, Result};
use crate::job::{OnProgress, report};
use crate::parts::Parts;
use crate::raster::{BandInfo, Raster, Window};

/// What the values of a band amount to. Pixels that hold no data or are fully transparent are left out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Statistics {
    /// The number of pixels in the band.
    pub pixels: u64,
    /// The number of pixels that count.
    pub pixels_with_data: u64,
    /// `None` when no pixel counts.
    pub values: Option<Values>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values {
    pub lowest: f64,
    pub highest: f64,
    pub mean: f64,
    /// Of the values as they are, not an estimate for a larger set.
    pub standard_deviation: f64,
}

impl Statistics {
    /// The same for what the values stand for: each times the first number plus the second one, as
    /// [`BandInfo::conversion`](crate::BandInfo::conversion) has them. Stays as it is when these numbers make no sense.
    pub fn converted(mut self, (scale, offset): (f64, f64)) -> Self {
        let is_possible = scale.is_finite() && offset.is_finite() && scale != 0.0;
        if let Some(values) = self.values.as_mut().filter(|_| is_possible) {
            let ends = [values.lowest, values.highest].map(|end| end * scale + offset);
            *values = Values {
                lowest: ends[0].min(ends[1]),
                highest: ends[0].max(ends[1]),
                mean: values.mean * scale + offset,
                standard_deviation: values.standard_deviation * scale.abs(),
            };
        }
        self
    }
}

impl Raster {
    /// Reads a whole band, counted from 1, part by part, and sums it up.
    pub fn statistics(&self, band: usize, on_progress: OnProgress) -> Result<Statistics> {
        let info = self.info();
        let mut sum = Sum::default();
        self.each_part(band, on_progress, &mut |_, values| {
            let is_there = |value: &&f64| !value.is_nan();
            values.iter().filter(is_there).for_each(|&it| sum.add(it));
            Ok(())
        })?;
        Ok(Statistics {
            pixels: info.width as u64 * info.height as u64,
            pixels_with_data: sum.count,
            values: sum.values(),
        })
    }

    /// What the file says about a band, counted from 1, whose values are plain numbers.
    pub(crate) fn number_band(&self, band: usize) -> Result<&BandInfo> {
        let Some(about) = (band.checked_sub(1)).and_then(|index| self.info().bands.get(index))
        else {
            return Err(Error::new(format!("there is no band {band}")));
        };
        if about.is_complex() {
            return Err(Error::new(format!(
                "band {band} holds complex numbers, which have no lowest or highest value"
            )));
        }
        Ok(about)
    }

    /// Reads a whole band, counted from 1, part by part. Pixels that hold no data or are fully transparent are not a number.
    pub(crate) fn each_part(
        &self,
        band: usize,
        on_progress: OnProgress,
        take: &mut dyn FnMut(Window, &[f64]) -> Result<()>,
    ) -> Result<()> {
        let (info, about) = (self.info(), self.number_band(band)?);
        let parts = Parts::of(info.width, info.height, about.block_size);
        for (done, window) in parts.windows().enumerate() {
            report(on_progress, done, parts.count())?;
            let mut values = self.read(band, window, window.width, window.height)?;
            // The opacity band does not hide itself.
            let opacity = if info.opacity_band == Some(band) {
                None
            } else {
                self.opacity(window, window.width, window.height)?
            };
            for (index, value) in values.iter_mut().enumerate() {
                let hidden = opacity
                    .as_ref()
                    .is_some_and(|opacity| opacity[index] == 0.0);
                if hidden || about.is_missing(*value) {
                    *value = f64::NAN;
                }
            }
            take(window, &values)?;
        }
        report(on_progress, 1, 1)
    }
}

/// Welford's method: the mean and the spread stay exact over billions of values, where a plain sum of squares does not.
pub(crate) struct Sum {
    count: u64,
    lowest: f64,
    highest: f64,
    mean: f64,
    squares: f64,
}

impl Default for Sum {
    fn default() -> Self {
        Sum {
            count: 0,
            lowest: f64::INFINITY,
            highest: f64::NEG_INFINITY,
            mean: 0.0,
            squares: 0.0,
        }
    }
}

impl Sum {
    pub(crate) fn count(&self) -> u64 {
        self.count
    }

    /// `None` when there are none.
    pub(crate) fn values(&self) -> Option<Values> {
        (self.count > 0).then(|| Values {
            lowest: self.lowest,
            highest: self.highest,
            mean: self.mean,
            standard_deviation: (self.squares / self.count as f64).sqrt(),
        })
    }

    pub(crate) fn add(&mut self, value: f64) {
        self.count += 1;
        self.lowest = self.lowest.min(value);
        self.highest = self.highest.max(value);
        let from_mean = value - self.mean;
        self.mean += from_mean / self.count as f64;
        self.squares += from_mean * (value - self.mean);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_negative_scale_turns_the_lowest_into_the_highest_and_a_senseless_one_changes_nothing() {
        let stored = || Statistics {
            pixels: 5,
            pixels_with_data: 4,
            values: Some(Values {
                lowest: 1.0,
                highest: 5.0,
                mean: 2.0,
                standard_deviation: 1.5,
            }),
        };
        let numbers = |found: Statistics| {
            let values = found.values.unwrap();
            let Values {
                lowest,
                highest,
                mean,
                standard_deviation,
            } = values;
            [lowest, highest, mean, standard_deviation]
        };
        assert_eq!(
            numbers(stored().converted((-2.0, 10.0))),
            [0.0, 8.0, 6.0, 3.0]
        );
        for senseless in [(0.0, 1.0), (f64::NAN, 1.0), (1.0, f64::INFINITY)] {
            assert_eq!(numbers(stored().converted(senseless)), [1.0, 5.0, 2.0, 1.5]);
        }
    }

    #[test]
    fn the_mean_and_spread_stay_exact_far_from_zero() {
        let mut sum = Sum::default();
        for step in 0..1_000_000 {
            sum.add(1e9 + f64::from(step % 2));
        }
        assert!((sum.mean - (1e9 + 0.5)).abs() < 1e-6, "{}", sum.mean);
        let deviation = (sum.squares / sum.count as f64).sqrt();
        assert!((deviation - 0.5).abs() < 1e-6, "{deviation}");
    }
}
