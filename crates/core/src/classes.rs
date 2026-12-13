//! Styles that give each pixel the colour of its class, or of its own value.

use std::iter;

use crate::ramps::{Purpose, Ramp};
use crate::style::{Channel, Range, Within};

/// The most classes in a style.
pub const MOST_CLASSES: usize = 64;

/// The most values that have a colour of their own in a style.
pub const MOST_VALUES: usize = 1000;

/// A band in classes, each with one colour. The first class has no lower end and the last one no upper end, so every pixel
/// with data belongs to one.
#[derive(Debug, Clone, PartialEq)]
pub struct Classes {
    /// Its range is what equal steps divide. Equal numbers of pixels need only the band and the place to look in.
    pub channel: Channel,
    pub split: Split,
    ramp: Ramp,
    is_reversed: bool,
    /// As many as were asked for. There are fewer when many pixels have the same value.
    count: usize,
    /// In rising order, one fewer than there are classes. A value on a limit belongs to the class above it.
    limits: Vec<f64>,
    classes: Vec<Class>,
}

/// What the limits between classes follow from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    EqualSteps,
    EqualCounts,
    /// The user has given them.
    Typed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Class {
    /// Red, green, blue and opacity.
    pub colour: [u8; 4],
    /// Empty when the user has given none.
    pub name: String,
}

impl Classes {
    /// Its limits are still to be found.
    pub fn new(channel: Channel, split: Split, count: usize, ramp: Ramp) -> Self {
        let mut classes = Classes {
            channel,
            split,
            ramp,
            is_reversed: false,
            count: count.clamp(1, MOST_CLASSES),
            limits: Vec::new(),
            classes: Vec::new(),
        };
        classes.set_limits(Vec::new());
        classes
    }

    /// Gives new classes what was saved of others. `None` when that makes no sense.
    pub(crate) fn restore(
        mut self,
        is_reversed: bool,
        limits: Vec<f64>,
        classes: Vec<Class>,
    ) -> Option<Self> {
        let is_possible = limits.len() + 1 == classes.len()
            && classes.len() <= MOST_CLASSES
            && limits.iter().all(|limit| limit.is_finite())
            && limits.is_sorted();
        self.is_reversed = is_reversed;
        (self.limits, self.classes) = (limits, classes);
        is_possible.then_some(self)
    }

    pub fn ramp(&self) -> Ramp {
        self.ramp
    }

    pub fn is_reversed(&self) -> bool {
        self.is_reversed
    }

    /// Gives every class its colour from a ramp.
    pub fn set_ramp(&mut self, ramp: Ramp, is_reversed: bool) {
        (self.ramp, self.is_reversed) = (ramp, is_reversed);
        let colours = along(ramp, is_reversed, self.classes.len());
        for (class, colour) in iter::zip(&mut self.classes, colours) {
            class.colour = colour;
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// Asks for another number of classes. Where the user has given the limits, it adds or removes classes at the upper
    /// end; otherwise the limits are to be found again.
    pub fn set_count(&mut self, count: usize) {
        self.count = count.clamp(1, MOST_CLASSES);
        if self.split != Split::Typed {
            return;
        }
        let mut limits = self.limits.clone();
        limits.truncate(self.count - 1);
        while limits.len() < self.count - 1 {
            let next = match limits[..] {
                [.., before, last] => last + (last - before),
                [last] => last + 1.0,
                [] => 0.0,
            };
            limits.push(if next.is_finite() { next } else { f64::MAX });
        }
        let before = std::mem::take(&mut self.classes);
        self.set_limits(limits);
        for (class, before) in iter::zip(&mut self.classes, before) {
            *class = before;
        }
    }

    pub fn limits(&self) -> &[f64] {
        &self.limits
    }

    /// Moves a limit, not past the ones beside it.
    pub fn set_limit(&mut self, index: usize, value: f64) {
        if index >= self.limits.len() || !value.is_finite() {
            return;
        }
        let below = index.checked_sub(1).map_or(f64::MIN, |it| self.limits[it]);
        let above = self.limits.get(index + 1).copied().unwrap_or(f64::MAX);
        self.limits[index] = value.clamp(below, above);
        self.split = Split::Typed;
        self.count = self.classes.len();
    }

    pub fn classes(&self) -> &[Class] {
        &self.classes
    }

    pub fn classes_mut(&mut self) -> &mut [Class] {
        &mut self.classes
    }

    pub(crate) fn colour(&self, value: f64) -> [u8; 4] {
        self.classes[self.limits.partition_point(|&limit| limit <= value)].colour
    }

    /// Colours and names stay when there are as many classes as before.
    fn set_limits(&mut self, limits: Vec<f64>) {
        let count = limits.len() + 1;
        self.limits = limits;
        if self.classes.len() != count {
            let colours = along(self.ramp, self.is_reversed, count);
            let class = |colour| Class {
                colour,
                name: String::new(),
            };
            self.classes = colours.map(class).collect();
        }
    }

    /// Divides the range of the channel into equal steps, if that is what the classes follow.
    pub(crate) fn divide_range(&mut self) {
        if self.split != Split::EqualSteps {
            return;
        }
        let limits = match &self.channel.range {
            Some(range) => {
                let at = |step: usize| {
                    let part = step as f64 / self.count as f64;
                    range.low() * (1.0 - part) + range.high() * part
                };
                rising((1..self.count).map(at), range.low())
            }
            None => Vec::new(),
        };
        self.set_limits(limits);
    }

    /// Divides the values of the pixels, which get sorted, into classes of equal size.
    pub(crate) fn divide_values(&mut self, values: &mut [f64]) {
        values.sort_unstable_by(f64::total_cmp);
        let (Some(&low), Some(&high)) = (values.first(), values.last()) else {
            self.channel.range = None;
            self.set_limits(Vec::new());
            return;
        };
        self.channel.range = Range::new(low, high);
        let at = |step: usize| {
            let place = step as f64 / self.count as f64 * (values.len() - 1) as f64;
            let below = values[place as usize];
            let above = values[(place as usize + 1).min(values.len() - 1)];
            below * (1.0 - place.fract()) + above * place.fract()
        };
        let limits = rising((1..self.count).map(at), low);
        self.set_limits(limits);
    }

    /// Takes over the limits that have been found for other classes, if both ask for the same.
    pub(crate) fn take_limits(&mut self, from: &Classes) -> bool {
        let asks = |classes: &Classes| {
            let (band, within) = (classes.channel.band, classes.channel.within);
            (classes.split, classes.count, band, within)
        };
        let is_same = asks(self) == asks(from);
        if is_same {
            self.channel = from.channel.clone();
            self.set_limits(from.limits.clone());
        }
        is_same
    }

    /// Of which pixels the values are needed to find the limits.
    pub(crate) fn needs_values(&self) -> Option<Within> {
        (self.split == Split::EqualCounts).then_some(self.channel.within)
    }
}

/// Leaves out limits that no value would lie below, or that come twice.
fn rising(limits: impl Iterator<Item = f64>, lowest: f64) -> Vec<f64> {
    let mut last = lowest;
    limits
        .filter(|&limit| {
            let is_higher = limit > last;
            last = last.max(limit);
            is_higher
        })
        .collect()
}

/// Colours spread evenly over a ramp.
fn along(ramp: Ramp, is_reversed: bool, count: usize) -> impl Iterator<Item = [u8; 4]> {
    // Where the last colour is the first one again, two classes would look the same.
    let steps = match ramp.purpose() {
        Purpose::Directions => count,
        _ => count.saturating_sub(1),
    };
    (0..count).map(move |index| {
        let level = match steps {
            0 => 128,
            _ => (index * 255 + steps / 2) / steps,
        };
        let level = if is_reversed { 255 - level } else { level };
        let [red, green, blue] = ramp.colours()[level];
        [red, green, blue, 255]
    })
}

/// A band whose values each have a colour, as for the codes of a land cover map.
#[derive(Debug, Clone, PartialEq)]
pub struct UniqueValues {
    pub band: usize,
    /// For every value that is not in the list.
    pub others: [u8; 4],
    ramp: Option<Ramp>,
    is_reversed: bool,
    values: Vec<UniqueValue>,
    /// Found in some of the pixels, so rare values may be missing.
    is_estimate: bool,
    /// How many different values the pixels had, which can be more than the list holds.
    found: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UniqueValue {
    value: f64,
    /// Red, green, blue and opacity.
    pub colour: [u8; 4],
    /// Empty when the user has given none.
    pub name: String,
}

impl UniqueValue {
    pub fn value(&self) -> f64 {
        self.value
    }
}

impl UniqueValues {
    /// Its values are still to be found.
    pub fn new(band: usize) -> Self {
        UniqueValues {
            band,
            others: [128, 128, 128, 255],
            ramp: None,
            is_reversed: false,
            values: Vec::new(),
            is_estimate: false,
            found: 0,
        }
    }

    /// The values that were saved, each with its colour and its name. `None` when they make no sense.
    pub(crate) fn restore(
        band: usize,
        ramp: Option<Ramp>,
        is_reversed: bool,
        saved: Vec<(f64, [u8; 4], String)>,
    ) -> Option<Self> {
        let values = saved.into_iter().map(|(value, colour, name)| UniqueValue {
            value,
            colour,
            name,
        });
        let values: Vec<_> = values.collect();
        let is_possible = values.len() <= MOST_VALUES
            && values.iter().all(|it| it.value.is_finite())
            && values.is_sorted_by(|one, next| one.value < next.value);
        is_possible.then(|| UniqueValues {
            ramp,
            is_reversed,
            found: values.len(),
            values,
            ..UniqueValues::new(band)
        })
    }

    /// `None` for colours that differ as much as possible, or those of the file itself.
    pub fn ramp(&self) -> Option<Ramp> {
        self.ramp
    }

    pub fn is_reversed(&self) -> bool {
        self.is_reversed
    }

    /// Gives every value its colour anew. `palette` holds those of the file, if it has any.
    pub fn set_ramp(&mut self, ramp: Option<Ramp>, is_reversed: bool, palette: Option<&[[u8; 4]]>) {
        (self.ramp, self.is_reversed) = (ramp, is_reversed);
        let colours: Vec<_> = (0..self.values.len())
            .map(|index| self.first_colour(index, palette))
            .collect();
        for (value, colour) in iter::zip(&mut self.values, colours) {
            value.colour = colour;
        }
    }

    /// In rising order.
    pub fn values(&self) -> &[UniqueValue] {
        &self.values
    }

    pub fn values_mut(&mut self) -> &mut [UniqueValue] {
        &mut self.values
    }

    pub fn is_estimate(&self) -> bool {
        self.is_estimate
    }

    /// How many different values the pixels had, which can be more than the list holds.
    pub fn found(&self) -> usize {
        self.found
    }

    /// Adds a value that has not been found. Says whether it is in the list now.
    pub fn add(&mut self, value: f64, palette: Option<&[[u8; 4]]>) -> bool {
        if !value.is_finite() {
            return false;
        }
        let place = self.place(value);
        if self.values.get(place).is_some_and(|it| it.value == value) {
            return true;
        }
        if self.values.len() >= MOST_VALUES {
            return false;
        }
        self.values.insert(
            place,
            UniqueValue {
                value,
                colour: [0; 4],
                name: String::new(),
            },
        );
        // Distinct colours go by how many there are, so that the new one differs from all others.
        let last = match self.ramp {
            None if palette.is_none() => self.values.len() - 1,
            _ => place,
        };
        self.values[place].colour = self.first_colour(last, palette);
        true
    }

    fn first_colour(&self, index: usize, palette: Option<&[[u8; 4]]>) -> [u8; 4] {
        match (self.ramp, palette) {
            (Some(ramp), _) => along(ramp, self.is_reversed, self.values.len())
                .nth(index)
                .unwrap_or(self.others),
            (None, Some(palette)) => {
                let value = self.values[index].value;
                let is_whole = value >= 0.0 && value.fract() == 0.0;
                let colour = is_whole.then(|| palette.get(value as usize)).flatten();
                *colour.unwrap_or(&self.others)
            }
            (None, None) => distinct(index),
        }
    }

    fn place(&self, value: f64) -> usize {
        self.values.partition_point(|it| it.value < value)
    }

    pub(crate) fn colour(&self, value: f64) -> [u8; 4] {
        match self.values.get(self.place(value)) {
            Some(it) if it.value == value => it.colour,
            _ => self.others,
        }
    }

    /// Adds the values of these pixels, the most common ones if there are too many. Those in the list keep their colours.
    pub(crate) fn add_found(
        &mut self,
        mut pixels: Vec<f64>,
        is_estimate: bool,
        palette: Option<&[[u8; 4]]>,
    ) {
        pixels.sort_unstable_by(f64::total_cmp);
        let mut counted: Vec<(f64, usize)> = pixels
            .chunk_by(|one, next| one == next)
            .map(|same| (same[0], same.len()))
            .collect();
        (self.is_estimate, self.found) = (is_estimate, counted.len());
        if counted.len() > MOST_VALUES {
            counted.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
            counted.truncate(MOST_VALUES);
            counted.sort_unstable_by(|one, next| one.0.total_cmp(&next.0));
        }
        let was_empty = self.values.is_empty();
        for (value, _) in counted {
            self.add(value, palette);
        }
        if was_empty {
            self.set_ramp(self.ramp, self.is_reversed, palette);
        }
    }

    /// Takes over the values that have been found for another style of the same band.
    pub(crate) fn take_values(&mut self, from: &UniqueValues) -> bool {
        if self.band != from.band {
            return false;
        }
        (self.is_estimate, self.found) = (from.is_estimate, from.found);
        for value in &from.values {
            let place = self.place(value.value);
            let is_known = (self.values.get(place)).is_some_and(|it| it.value == value.value);
            if !is_known && self.values.len() < MOST_VALUES {
                self.values.insert(place, value.clone());
            }
        }
        true
    }
}

/// Colours that are easy to tell apart: each hue is far from those before it, in three lightnesses.
fn distinct(index: usize) -> [u8; 4] {
    /// Of a full turn. No other angle spreads any number of hues as evenly.
    const GOLDEN: f64 = 0.381_966_011_250_105;
    let hue = (0.07 + index as f64 * GOLDEN).fract() * std::f64::consts::TAU;
    let (lightness, strength) = [(0.68, 0.14), (0.50, 0.12), (0.83, 0.10)][index % 3];
    let [red, green, blue] = oklab(lightness, strength * hue.cos(), strength * hue.sin());
    [red, green, blue, 255]
}

/// A colour in Oklab, in which equal distances look equal (Björn Ottosson, 2020, <https://bottosson.github.io/posts/oklab>).
fn oklab(lightness: f64, a: f64, b: f64) -> [u8; 3] {
    let l = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s = (lightness - 0.089_484_177_5 * a - 1.291_485_548_0 * b).powi(3);
    let linear = [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_700_9 * s,
    ];
    linear.map(|part| {
        let part = part.clamp(0.0, 1.0);
        let level = match part {
            _ if part <= 0.003_130_8 => 12.92 * part,
            _ => 1.055 * part.powf(1.0 / 2.4) - 0.055,
        };
        (level * 255.0).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::Rule;

    fn steps(low: f64, high: f64, count: usize) -> Classes {
        let channel = Channel {
            range: Range::new(low, high),
            ..Channel::new(1, Rule::Extremes)
        };
        let mut classes = Classes::new(channel, Split::EqualSteps, count, Ramp::Viridis);
        classes.divide_range();
        classes
    }

    #[test]
    fn equal_steps_divide_the_range_and_leave_no_value_out() {
        let classes = steps(0.0, 100.0, 4);
        assert_eq!(classes.limits(), [25.0, 50.0, 75.0]);
        let colours: Vec<_> = classes.classes().iter().map(|it| it.colour).collect();
        assert_eq!(colours.len(), 4);
        for (value, class) in [(-1e300, 0), (24.9, 0), (25.0, 1), (75.0, 3), (1e300, 3)] {
            assert_eq!(classes.colour(value), colours[class], "{value}");
        }
        // Nothing to divide, and a range further apart than the largest number.
        assert_eq!(steps(5.0, 5.0, 4).classes().len(), 1);
        assert_eq!(steps(f64::MIN, f64::MAX, 2).limits(), [0.0]);
    }

    #[test]
    fn classes_of_equal_size_hold_equal_numbers_of_pixels() {
        let channel = Channel::new(1, Rule::Extremes);
        let mut classes = Classes::new(channel, Split::EqualCounts, 4, Ramp::Grey);
        let mut values: Vec<f64> = (0..1000).map(|it| f64::from(it * it)).rev().collect();
        classes.divide_values(&mut values);
        let of = |value: &f64| classes.limits().partition_point(|limit| limit <= value);
        for class in 0..4 {
            assert_eq!(values.iter().filter(|&it| of(it) == class).count(), 250);
        }
        // One value that most pixels have cannot be divided.
        let mut values = vec![7.0; 900];
        values.extend((8..108).map(f64::from));
        classes.divide_values(&mut values);
        assert!(classes.classes().len() < 4 && classes.count() == 4);
        assert!(classes.limits().iter().all(|&limit| limit > 7.0));
        classes.divide_values(&mut []);
        assert_eq!((classes.classes().len(), classes.channel.range), (1, None));
    }

    #[test]
    fn colours_and_names_stay_while_the_number_of_classes_does() {
        let mut classes = steps(0.0, 100.0, 3);
        classes.classes_mut()[1] = Class {
            colour: [1, 2, 3, 0],
            name: "wet".into(),
        };
        classes.channel.range = Range::new(0.0, 30.0);
        classes.divide_range();
        assert_eq!(classes.limits(), [10.0, 20.0]);
        assert_eq!(classes.classes()[1].name, "wet");
        assert_eq!(classes.colour(15.0), [1, 2, 3, 0]);
        classes.set_count(5);
        classes.divide_range();
        assert!(classes.classes().iter().all(|class| class.name.is_empty()));
    }

    #[test]
    fn a_limit_that_is_typed_stays_between_those_beside_it() {
        let mut classes = steps(0.0, 40.0, 4);
        classes.set_limit(1, 500.0);
        assert_eq!(classes.limits(), [10.0, 30.0, 30.0]);
        classes.set_limit(0, f64::NAN);
        classes.set_limit(9, 1.0);
        classes.set_limit(0, -5.0);
        assert_eq!(classes.limits(), [-5.0, 30.0, 30.0]);
        assert_eq!(classes.split, Split::Typed);
        // More classes are added at the upper end.
        classes.set_limit(2, 40.0);
        classes.classes_mut()[0].name = "low".into();
        classes.set_count(6);
        assert_eq!(classes.limits(), [-5.0, 30.0, 40.0, 50.0, 60.0]);
        assert_eq!(classes.classes()[0].name, "low");
        classes.set_count(2);
        assert_eq!(classes.limits(), [-5.0]);
        classes.set_count(usize::MAX);
        assert_eq!(classes.classes().len(), MOST_CLASSES);
    }

    #[test]
    fn each_value_has_its_own_colour_and_the_others_share_one() {
        let mut values = UniqueValues::new(1);
        values.add_found(vec![30.0, 10.0, 10.0, -0.0, 0.0], false, None);
        let listed: Vec<_> = values.values().iter().map(UniqueValue::value).collect();
        assert_eq!(listed, [0.0, 10.0, 30.0]);
        assert_eq!(values.colour(20.0), values.others);
        assert_eq!(values.colour(10.0), values.values()[1].colour);
        values.values_mut()[1].name = "water".into();
        values.values_mut()[1].colour = [0, 0, 200, 255];
        assert!(values.add(20.0, None) && !values.add(f64::NAN, None));
        values.add_found(vec![5.0, 10.0], false, None);
        assert_eq!(values.values().len(), 5);
        assert_eq!(values.colour(10.0), [0, 0, 200, 255]);
        let colours = values.values().iter().map(|it| it.colour);
        let mut colours: Vec<_> = colours.collect();
        colours.sort_unstable();
        colours.dedup();
        assert_eq!(colours.len(), 5);
    }

    #[test]
    fn of_too_many_values_the_most_common_are_listed() {
        let mut pixels: Vec<f64> = (0..5000).map(f64::from).collect();
        pixels.extend([4321.0; 3]);
        let mut values = UniqueValues::new(1);
        values.add_found(pixels, false, None);
        assert_eq!((values.values().len(), values.found()), (MOST_VALUES, 5000));
        assert_ne!(values.colour(4321.0), values.others);
        assert!(!values.add(-1.0, None));
    }

    #[test]
    fn the_first_colours_of_a_file_are_those_of_its_palette() {
        let palette = [[9, 9, 9, 255], [1, 2, 3, 255]];
        let mut values = UniqueValues::new(1);
        values.add_found(vec![1.0, 7.0], false, Some(&palette));
        assert_eq!(values.colour(1.0), [1, 2, 3, 255]);
        assert_eq!(values.colour(7.0), values.others);
        values.set_ramp(Some(Ramp::Grey), true, Some(&palette));
        assert_eq!(values.colour(1.0), [255; 4]);
        assert_eq!(values.colour(7.0), [0, 0, 0, 255]);
    }

    #[test]
    fn a_ramp_that_ends_as_it_begins_gives_no_colour_twice() {
        let colours: Vec<_> = along(Ramp::RomaO, false, 4).collect();
        assert_ne!(colours[0], colours[3]);
        assert_eq!(along(Ramp::Grey, false, 2).last(), Some([255; 4]));
    }
}
