//! Finds the values between which the colours of a style change.

use crate::classes::Split;
use crate::error::{Error, Result};
use crate::finish::Finish;
use crate::picture::MAX_DECODED;
use crate::raster::{Raster, Window};
use crate::style::{Channel, Colours, Range, Rule, Style, Within};

/// A raster of no more pixels than this is read whole.
const MOST_READ: usize = 4 * 1024 * 1024;

/// The longer side of what is read of a larger one: enough pixels to find a range in.
const SIDE: usize = 1024;

/// The values of a band that can be seen.
struct Sample {
    values: Vec<f64>,
    /// These are not all of them.
    is_part: bool,
}

impl Raster {
    /// A style that suits the file: its own palette if it has one, then colour if it has three bands or more, and otherwise
    /// its first band in grey. Values of 8 bits show in colour as they are.
    pub fn first_style(&self) -> Result<Style> {
        let info = self.info();
        let shown: Vec<usize> = (1..=info.bands.len())
            .filter(|&band| info.opacity_band != Some(band))
            .collect();
        let Some(&first) = shown.first() else {
            return Err(Error::new("the file has no bands to show"));
        };
        let with_role = |role: &str| {
            let has_role = |&&band: &&usize| info.bands[band - 1].role.as_deref() == Some(role);
            shown.iter().find(has_role).copied()
        };
        let roles = [with_role("Red"), with_role("Green"), with_role("Blue")];
        let style = if info.bands[first - 1].palette.is_some() {
            let found = Vec::new();
            Colours::Palette { band: first, found }
        } else if shown.len() >= 3 {
            let bands = match roles {
                [Some(red), Some(green), Some(blue)] => [red, green, blue],
                _ => [shown[0], shown[1], shown[2]],
            };
            let is_bytes = (bands.iter()).all(|&band| info.bands[band - 1].data_type == "Byte");
            let rule = if is_bytes {
                Rule::AsStored
            } else {
                Rule::USUAL
            };
            Colours::Bands(bands.map(|band| Channel::new(band, rule)))
        } else {
            return self.find_ranges(&Style::grey(Channel::new(first, Rule::USUAL)));
        };
        self.find_ranges(&style.into())
    }

    /// The style with the ranges that follow from the whole file. Those that were found in a view stay as they are.
    ///
    /// They come from overviews in a large file that has them, from samples in one without, and in a damaged one from what
    /// can be read.
    pub fn find_ranges(&self, style: &Style) -> Result<Style> {
        self.find_ranges_in(style, None)
    }

    /// `view` holds the pixels that the map shows, or none when it does not show the raster.
    pub(crate) fn find_ranges_in(
        &self,
        style: &Style,
        view: Option<Option<Window>>,
    ) -> Result<Style> {
        style.check(self.info())?;
        let mut style = style.clone();
        if let Colours::Palette { band, found } = &mut style.colours {
            let mut values = self.sample(*band, self.whole(), &style.finish)?.values;
            values.sort_unstable_by(f64::total_cmp);
            values.dedup();
            *found = values.into_iter().map(|value| value as usize).collect();
        }
        if let Colours::Values(values) = &mut style.colours {
            let sample = self.sample_codes(values.band, &style.finish)?;
            let palette = self.info().bands[values.band - 1].palette.as_deref();
            values.add_found(sample.values, sample.is_part, palette);
        }
        if let Colours::Classes(classes) = &mut style.colours
            && let Some(within) = classes.needs_values()
        {
            let window = match (within, view) {
                (Within::File, _) => Some(self.whole()),
                (Within::View, Some(window)) => window,
                (Within::View, None) => return Ok(style),
            };
            let mut sample = self.sample_in(classes.channel.band, window, &style.finish)?;
            classes.channel.is_estimate = sample.is_part;
            classes.divide_values(&mut sample.values);
            return Ok(style);
        }
        if matches!(&style.colours, Colours::Classes(classes) if classes.split == Split::Typed) {
            return Ok(style);
        }
        let finish = style.finish.clone();
        for channel in style.channels_mut() {
            if matches!(channel.rule, Rule::Typed) {
                continue;
            }
            if matches!(channel.rule, Rule::AsStored) {
                channel.range = Range::new(0.0, 255.0);
                channel.is_estimate = false;
                continue;
            }
            let window = match (channel.within, view) {
                (Within::File, _) => Some(self.whole()),
                (Within::View, Some(window)) => window,
                (Within::View, None) => continue,
            };
            let sample = self.sample_in(channel.band, window, &finish)?;
            channel.is_estimate = sample.is_part;
            channel.range = range(sample.values, channel.rule);
        }
        if let Colours::Classes(classes) = &mut style.colours {
            classes.divide_range();
        }
        Ok(style)
    }

    /// The values that can be seen of a band, counted from 1, or of a large one enough to tell how they are spread. Whether
    /// these are only some of them comes second.
    pub(crate) fn sampled(&self, band: usize, finish: &Finish) -> Result<(Vec<f64>, bool)> {
        self.number_band(band)?;
        let sample = self.sample(band, self.whole(), finish)?;
        Ok((sample.values, sample.is_part))
    }

    fn whole(&self) -> Window {
        Window {
            x: 0,
            y: 0,
            width: self.info().width,
            height: self.info().height,
        }
    }

    fn sample_in(&self, band: usize, window: Option<Window>, finish: &Finish) -> Result<Sample> {
        match window {
            Some(window) => self.sample(band, window, finish),
            None => Ok(Sample {
                values: Vec::new(),
                is_part: false,
            }),
        }
    }

    /// Never from overviews, which hold means of values that stand for something else.
    fn sample_codes(&self, band: usize, finish: &Finish) -> Result<Sample> {
        let whole = self.whole();
        match whole.width.saturating_mul(whole.height) > MOST_READ {
            true => self.sample_patches(band, whole, finish),
            false => self.sample(band, whole, finish),
        }
    }

    /// Whether whole numbers in the first band stand for classes, as far as that can be told: there are only a few.
    pub(crate) fn seems_classified(&self) -> bool {
        /// More than a land cover map has, and fewer than the greys of a photograph.
        const MOST: usize = 40;
        let info = self.info();
        let is_whole = |name: &str| name == "Byte" || name.contains("Int");
        if info.bands.len() != 1 || !is_whole(&info.bands[0].data_type) {
            return false;
        }
        let Ok(mut sample) = self.sample_codes(1, &Finish::default()) else {
            return false;
        };
        sample.values.sort_unstable_by(f64::total_cmp);
        sample.values.dedup();
        sample.values.len() <= MOST
    }

    fn sample(&self, band: usize, window: Window, finish: &Finish) -> Result<Sample> {
        let longest = window.width.max(window.height);
        let is_part = window.width.saturating_mul(window.height) > MOST_READ;
        let reduced = |length: usize| match is_part {
            true => ((length as f64 / longest as f64 * SIDE as f64) as usize).max(1),
            false => length,
        };
        let (width, height) = (reduced(window.width), reduced(window.height));
        if self.decoded_pixels(window, width, height) <= MAX_DECODED
            && let Ok(values) = self.visible_values(band, window, width, height, finish)
        {
            return Ok(Sample { values, is_part });
        }
        self.sample_patches(band, window, finish)
    }

    fn sample_patches(&self, band: usize, window: Window, finish: &Finish) -> Result<Sample> {
        let (mut values, mut any_read, mut problem) = (Vec::new(), false, None);
        for patch in self.patches(window, MAX_DECODED) {
            match self.visible_values(band, patch, patch.width, patch.height, finish) {
                Ok(more) => {
                    any_read = true;
                    values.extend(more);
                }
                Err(error) => problem = Some(error),
            }
        }
        match problem {
            Some(problem) if !any_read => Err(problem),
            _ => Ok(Sample {
                values,
                is_part: true,
            }),
        }
    }

    fn visible_values(
        &self,
        band: usize,
        window: Window,
        width: usize,
        height: usize,
        finish: &Finish,
    ) -> Result<Vec<f64>> {
        let mut values = self.read(band, window, width, height)?;
        let opacity = self.opacity(window, width, height)?;
        let info = &self.info().bands[band - 1];
        let mut index = 0;
        values.retain(|&value| {
            let hidden = opacity
                .as_ref()
                .is_some_and(|opacity| (opacity[index] * 255.0).round() == 0.0);
            index += 1;
            !hidden && !info.is_missing(value) && !finish.hides(info, value)
        });
        Ok(values)
    }
}

fn range(mut values: Vec<f64>, rule: Rule) -> Option<Range> {
    let (low, high) = values
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), &value| {
            (low.min(value), high.max(value))
        });
    let extremes = Range::new(low, high)?;
    match rule {
        Rule::AsStored | Rule::Extremes | Rule::Typed => Some(extremes),
        Rule::Percentiles { low, high } => {
            let low = percentile(&mut values, low);
            let range = Range::new(low, percentile(&mut values, high));
            // When nearly all pixels have the same value, the others would not be told apart from it.
            Some(range.filter(|it| it.high() > it.low()).unwrap_or(extremes))
        }
        Rule::Deviations(count) => {
            let pixels = values.len() as f64;
            let mean = values.iter().map(|value| value / pixels).sum::<f64>();
            let squares = values.iter().map(|value| (value - mean).powi(2) / pixels);
            let away = squares.sum::<f64>().sqrt() * count.max(0.0);
            Range::new(mean - away, mean + away).or(Some(extremes))
        }
    }
}

/// Between two values, in proportion, as numpy does it. There has to be a value.
fn percentile(values: &mut [f64], percent: f64) -> f64 {
    let place = (percent / 100.0).clamp(0.0, 1.0) * (values.len() - 1) as f64;
    let (_, &mut below, above) = values.select_nth_unstable_by(place as usize, f64::total_cmp);
    let next = above.iter().copied().fold(f64::INFINITY, f64::min);
    match place.fract() {
        0.0 => below,
        part => below + (next - below) * part,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reference: numpy 2, `percentile`, `mean` and `std` of the squares of 0 to 99.
    #[test]
    fn ranges_follow_their_rule_as_numpy_has_it() {
        let values: Vec<f64> = (0..100)
            .map(|value| f64::from(value * value))
            .rev()
            .collect();
        let found = |rule| {
            let range = range(values.clone(), rule).unwrap();
            (range.low(), range.high())
        };
        let close = |found: (f64, f64), expected: (f64, f64)| {
            let is_close =
                (found.0 - expected.0).abs() < 1e-9 && (found.1 - expected.1).abs() < 1e-9;
            assert!(is_close, "{found:?}, {expected:?}");
        };
        assert_eq!(found(Rule::Extremes), (0.0, 9801.0));
        close(found(Rule::USUAL), PERCENTILES);
        close(found(Rule::Deviations(2.0)), DEVIATIONS);
        let (low, high) = (0.0, 100.0);
        assert_eq!(found(Rule::Percentiles { low, high }), (0.0, 9801.0));
        // Nonsense, as a damaged file may ask for it.
        let (low, high) = (f64::NAN, 1e9);
        found(Rule::Percentiles { low, high });
        found(Rule::Deviations(f64::NAN));
    }

    const PERCENTILES: (f64, f64) = (3.94, 9412.9);
    const DEVIATIONS: (f64, f64) = (-2_623.093_282_087_4, 9_190.093_282_087_4);

    #[test]
    fn a_few_pixels_that_differ_from_all_others_still_show() {
        let mut values = vec![0.0; 1000];
        values[7] = 1.0;
        assert_eq!(range(values, Rule::USUAL), Range::new(0.0, 1.0));
        assert_eq!(range(vec![3.0; 9], Rule::USUAL), Range::new(3.0, 3.0));
        assert_eq!(
            range(vec![3.0], Rule::Deviations(2.0)),
            Range::new(3.0, 3.0)
        );
        assert_eq!(range(Vec::new(), Rule::USUAL), None);
    }
}
