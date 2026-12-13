use crate::error::{Error, Result};
use crate::job::{OnProgress, report};
use crate::parts::Parts;
use crate::raster::Raster;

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

impl Raster {
    /// Reads a whole band, counted from 1, part by part, and sums it up.
    pub fn statistics(&self, band: usize, on_progress: OnProgress) -> Result<Statistics> {
        let info = self.info();
        let Some(about) = band.checked_sub(1).and_then(|index| info.bands.get(index)) else {
            return Err(Error::new(format!("there is no band {band}")));
        };
        if about.is_complex() {
            return Err(Error::new(format!(
                "band {band} holds complex numbers, which have no lowest or highest value"
            )));
        }
        let parts = Parts::of(info.width, info.height, about.block_size);
        let mut sum = Sum::default();
        for (done, window) in parts.windows().enumerate() {
            report(on_progress, done, parts.count())?;
            let values = self.read(band, window, window.width, window.height)?;
            // The opacity band does not hide itself.
            let opacity = if info.opacity_band == Some(band) {
                None
            } else {
                self.opacity(window, window.width, window.height)?
            };
            for (index, &value) in values.iter().enumerate() {
                let hidden = opacity
                    .as_ref()
                    .is_some_and(|opacity| opacity[index] == 0.0);
                if !hidden && !about.is_missing(value) {
                    sum.add(value);
                }
            }
        }
        report(on_progress, 1, 1)?;
        Ok(Statistics {
            pixels: info.width as u64 * info.height as u64,
            pixels_with_data: sum.count,
            values: (sum.count > 0).then(|| Values {
                lowest: sum.lowest,
                highest: sum.highest,
                mean: sum.mean,
                standard_deviation: (sum.squares / sum.count as f64).sqrt(),
            }),
        })
    }
}

/// Welford's method: the mean and the spread stay exact over billions of values, where a plain sum of squares does not.
struct Sum {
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
    fn add(&mut self, value: f64) {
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
