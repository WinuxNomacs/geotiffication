//! How the values of a raster become colours.

use crate::classes::{Classes, Split, UniqueValues};
use crate::error::{Error, Result};
use crate::finish::Finish;
use crate::ramps::Ramp;
use crate::raster::RasterInfo;
use crate::relief::Light;

#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub colours: Colours,
    pub finish: Finish,
}

/// What the colours stand for. Bands are counted from 1.
#[derive(Debug, Clone, PartialEq)]
pub enum Colours {
    /// Three bands as red, green and blue.
    Bands([Channel; 3]),
    /// One band, from the first colour of a ramp to its last.
    Ramp {
        channel: Channel,
        ramp: Ramp,
        is_reversed: bool,
        /// Shades the colours by the slopes, for a band that holds heights.
        light: Option<Light>,
    },
    /// One band, with one colour for each range of values.
    Classes(Classes),
    /// One band, with one colour for each value.
    Values(UniqueValues),
    /// The slopes of one band that holds heights, in grey.
    Relief { band: usize, light: Light },
    /// The colour that the file itself gives to each value.
    Palette {
        band: usize,
        /// The values that the file holds, as far as they have been found, in rising order.
        found: Vec<usize>,
    },
}

/// A band, and the values between which its brightness or its colour changes.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub band: usize,
    pub rule: Rule,
    pub within: Within,
    /// `None` when there is no pixel with data to find it from, or when it has not been looked for yet.
    pub range: Option<Range>,
    /// Found from some of the pixels, or from overviews.
    pub is_estimate: bool,
}

/// What the range of a channel follows from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rule {
    /// The values are levels from 0 to 255 already.
    AsStored,
    /// The lowest value and the highest.
    Extremes,
    /// The values that this many percent of the pixels lie below.
    Percentiles { low: f64, high: f64 },
    /// This many standard deviations on each side of the mean.
    Deviations(f64),
    /// The user has given it.
    Typed,
}

/// Which pixels count for a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Within {
    File,
    /// Those that the map showed when the range was found.
    View,
}

/// Two numbers, the second one not lower than the first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    low: f64,
    high: f64,
}

impl Range {
    /// `None` when they are no numbers, or in the wrong order.
    pub fn new(low: f64, high: f64) -> Option<Range> {
        (low.is_finite() && high.is_finite() && low <= high).then_some(Range { low, high })
    }

    pub fn low(&self) -> f64 {
        self.low
    }

    pub fn high(&self) -> f64 {
        self.high
    }

    /// From 0 at the low end to 255 at the high one. In the middle when they are the same.
    pub(crate) fn level(&self, value: f64) -> u8 {
        if self.high > self.low {
            ((value - self.low) / (self.high - self.low) * 255.0).round() as u8
        } else {
            MIDDLE
        }
    }
}

/// The level of everything where there is no range.
pub(crate) const MIDDLE: u8 = 128;

impl Rule {
    /// Leaves out the few values that are far from all others.
    pub const USUAL: Rule = Rule::Percentiles {
        low: 2.0,
        high: 98.0,
    };
}

impl Channel {
    /// Its range is still to be found.
    pub fn new(band: usize, rule: Rule) -> Self {
        Channel {
            band,
            rule,
            within: Within::File,
            range: None,
            is_estimate: false,
        }
    }

    /// Whether the range of one would be that of the other.
    fn asks_the_same(&self, other: &Channel) -> bool {
        (self.band, self.rule, self.within) == (other.band, other.rule, other.within)
    }
}

impl From<Colours> for Style {
    fn from(colours: Colours) -> Self {
        Style {
            colours,
            finish: Finish::default(),
        }
    }
}

impl Style {
    /// One band, from black to white.
    pub fn grey(channel: Channel) -> Self {
        Colours::Ramp {
            channel,
            ramp: Ramp::Grey,
            is_reversed: false,
            light: None,
        }
        .into()
    }

    pub fn channels(&self) -> &[Channel] {
        match &self.colours {
            Colours::Bands(channels) => channels,
            Colours::Ramp { channel, .. } => std::slice::from_ref(channel),
            Colours::Classes(classes) => std::slice::from_ref(&classes.channel),
            Colours::Values(_) | Colours::Relief { .. } | Colours::Palette { .. } => &[],
        }
    }

    pub fn channels_mut(&mut self) -> &mut [Channel] {
        match &mut self.colours {
            Colours::Bands(channels) => channels,
            Colours::Ramp { channel, .. } => std::slice::from_mut(channel),
            Colours::Classes(classes) => std::slice::from_mut(&mut classes.channel),
            Colours::Values(_) | Colours::Relief { .. } | Colours::Palette { .. } => &mut [],
        }
    }

    /// Those that it shows, as often as it shows them.
    pub fn bands(&self) -> Vec<usize> {
        match &self.colours {
            Colours::Palette { band, .. } | Colours::Relief { band, .. } => vec![*band],
            Colours::Values(values) => vec![values.band],
            _ => self.channels().iter().map(|channel| channel.band).collect(),
        }
    }

    /// The light that falls on it, when it shows a relief.
    pub fn light(&self) -> Option<&Light> {
        match &self.colours {
            Colours::Ramp { light, .. } => light.as_ref(),
            Colours::Relief { light, .. } => Some(light),
            _ => None,
        }
    }

    /// Whether a value stands for itself alone, so that the mean of two has no meaning.
    pub(crate) fn has_codes(&self) -> bool {
        matches!(self.colours, Colours::Values(_) | Colours::Palette { .. })
    }

    /// Whether both colour every pixel alike. They may differ in the names of classes.
    pub fn looks_like(&self, other: &Style) -> bool {
        let unnamed = |style: &Style| {
            let mut style = style.clone();
            match &mut style.colours {
                Colours::Classes(classes) => {
                    (classes.classes_mut().iter_mut()).for_each(|class| class.name.clear());
                }
                Colours::Values(values) => {
                    (values.values_mut().iter_mut()).for_each(|value| value.name.clear());
                }
                _ => {}
            }
            style
        };
        unnamed(self) == unnamed(other)
    }

    /// An error when the raster lacks something that the style needs, or the style makes no sense.
    pub fn check(&self, info: &RasterInfo) -> Result<()> {
        for number in self.bands() {
            let Some(band) = number.checked_sub(1).and_then(|it| info.bands.get(it)) else {
                return Err(Error::new(format!(
                    "the style shows band {number}, which the file does not have"
                )));
            };
            if matches!(self.colours, Colours::Palette { .. }) && band.palette.is_none() {
                return Err(Error::new(format!(
                    "the style uses the colours of band {number}, which has none"
                )));
            }
        }
        if !self.has_possible_light() {
            return Err(Error::new("no light can come from where the style has it"));
        }
        if !self.finish.is_possible() {
            return Err(Error::new("the style changes its colours by too much"));
        }
        Ok(())
    }

    fn has_possible_light(&self) -> bool {
        self.light().is_none_or(Light::is_possible)
    }

    /// Whether its numbers make sense, for whatever raster.
    pub(crate) fn is_possible(&self) -> bool {
        self.has_possible_light() && self.finish.is_possible()
    }

    /// Takes over the ranges that have been found for another style, where both ask for the same. Says whether every range
    /// has been taken over.
    pub fn take_ranges(&mut self, from: &Style) -> bool {
        if self.finish.hidden != from.finish.hidden {
            return false;
        }
        if let (
            Colours::Palette { band, found },
            Colours::Palette {
                band: other,
                found: new,
            },
        ) = (&mut self.colours, &from.colours)
        {
            if band == other {
                found.clone_from(new);
            }
            return band == other;
        }
        match (&mut self.colours, &from.colours) {
            (Colours::Values(values), Colours::Values(new)) => return values.take_values(new),
            (Colours::Values(_) | Colours::Palette { .. }, _) => return false,
            (Colours::Classes(classes), _) if classes.split == Split::EqualCounts => {
                return matches!(&from.colours, Colours::Classes(new) if classes.take_limits(new));
            }
            (Colours::Classes(classes), _) if classes.split == Split::Typed => return true,
            _ => {}
        }
        let mut has_all = true;
        for channel in self.channels_mut() {
            let same = from.channels().iter().find(|it| it.asks_the_same(channel));
            match same {
                _ if channel.rule == Rule::Typed => {}
                Some(same) => {
                    channel.range = same.range;
                    channel.is_estimate = same.is_estimate;
                }
                None => has_all = false,
            }
        }
        if let Colours::Classes(classes) = &mut self.colours {
            classes.divide_range();
        }
        has_all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_is_two_numbers_in_order() {
        assert!(Range::new(1.0, 0.0).is_none());
        assert!(Range::new(f64::NAN, 1.0).is_none());
        assert!(Range::new(0.0, f64::INFINITY).is_none());
        let one = Range::new(5.0, 5.0).unwrap();
        assert_eq!([4.0, 5.0, 6.0].map(|value| one.level(value)), [MIDDLE; 3]);
        let bytes = Range::new(0.0, 255.0).unwrap();
        for value in 0..=255 {
            assert_eq!(bytes.level(f64::from(value)), value);
        }
        assert_eq!((bytes.level(-9.0), bytes.level(1e300)), (0, 255));
        // Further apart than the largest number.
        Range::new(f64::MIN, f64::MAX).unwrap().level(0.0);
    }

    #[test]
    fn only_ranges_that_were_asked_for_in_the_same_way_are_taken_over() {
        let range = Range::new(1.0, 2.0);
        let found = |band, rule| Channel {
            range,
            is_estimate: true,
            ..Channel::new(band, rule)
        };
        let from = Colours::Bands([1, 2, 3].map(|band| found(band, Rule::USUAL)));
        let from = Style::from(from);
        let mut same = Style::grey(Channel::new(2, Rule::USUAL));
        assert!(same.take_ranges(&from));
        assert_eq!(same.channels()[0].range, range);
        let mut other = Style::grey(Channel::new(2, Rule::Extremes));
        assert!(!other.take_ranges(&from));
        assert_eq!(other.channels()[0].range, None);

        let typed = Channel {
            range: Range::new(7.0, 8.0),
            ..Channel::new(2, Rule::Typed)
        };
        let mut typed = Style::grey(typed);
        let before = typed.clone();
        assert!(typed.take_ranges(&from));
        assert_eq!(typed, before);

        // With other values left out the range can be another one.
        same.finish.hidden.extend(Range::new(0.0, 0.0));
        assert!(!same.take_ranges(&from));
    }
}
