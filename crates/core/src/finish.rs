//! What is done to the colours of a raster after they have been found, whatever they stand for.

use std::ops::RangeInclusive;

use crate::raster::BandInfo;
use crate::style::Range;

/// The most values, or ranges of them, that a style hides.
pub const MOST_HIDDEN: usize = 100;

#[derive(Debug, Clone, PartialEq)]
pub struct Finish {
    /// In percent. 0 leaves the colours as they are, 100 makes them white and -100 black.
    pub brightness: f64,
    /// In percent. 0 leaves the colours as they are, and -100 makes all of them the same grey.
    pub contrast: f64,
    /// Above 1 the dark colours become lighter, below 1 the light ones darker.
    pub gamma: f64,
    /// In percent. 0 leaves the colours as they are, and -100 makes them grey.
    pub saturation: f64,
    pub smoothing: Smoothing,
    /// Values that count as no data. A pixel is hidden when every band that is shown holds one of them.
    pub hidden: Vec<Range>,
}

/// How a pixel of the drawing follows from those of the raster around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Smoothing {
    /// The nearest one alone.
    None,
    /// The four around it.
    Bilinear,
    /// The sixteen around it, which keeps edges sharper.
    Cubic,
}

impl Default for Finish {
    fn default() -> Self {
        Finish {
            brightness: 0.0,
            contrast: 0.0,
            gamma: 1.0,
            saturation: 0.0,
            smoothing: Smoothing::None,
            hidden: Vec::new(),
        }
    }
}

impl Finish {
    /// What brightness, contrast and saturation can be.
    pub const PERCENT: RangeInclusive<f64> = -100.0..=100.0;
    pub const GAMMA: RangeInclusive<f64> = 0.1..=10.0;

    pub(crate) fn is_possible(&self) -> bool {
        [self.brightness, self.contrast, self.saturation]
            .iter()
            .all(|it| Self::PERCENT.contains(it))
            && Self::GAMMA.contains(&self.gamma)
            && self.hidden.len() <= MOST_HIDDEN
    }

    /// Whether a value of this band is one of those to hide.
    pub(crate) fn hides(&self, band: &BandInfo, value: f64) -> bool {
        self.hidden.iter().any(|range| {
            // A number such as 0.1 is another one in 32 bits.
            let is_same = || band.data_type == "Float32" && value as f32 == range.low() as f32;
            (range.low()..=range.high()).contains(&value)
                || range.low() == range.high() && is_same()
        })
    }

    /// Changes colours as the style asks for. Their opacity stays.
    pub fn adjust(&self, colours: &mut [[u8; 4]]) {
        let has_levels = (self.brightness, self.contrast, self.gamma) != (0.0, 0.0, 1.0);
        if has_levels {
            let levels: [u8; 256] = std::array::from_fn(|level| self.level(level));
            for colour in &mut *colours {
                for part in &mut colour[..3] {
                    *part = levels[usize::from(*part)];
                }
            }
        }
        if self.saturation != 0.0 {
            let strength = 1.0 + self.saturation / 100.0;
            for colour in colours {
                let [red, green, blue, _] = colour.map(f64::from);
                // How bright each colour looks (ITU-R BT.709).
                let grey = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
                for part in &mut colour[..3] {
                    *part = (grey + (f64::from(*part) - grey) * strength).round() as u8;
                }
            }
        }
    }

    fn level(&self, level: usize) -> u8 {
        let light = (level as f64 / 255.0).powf(1.0 / self.gamma);
        let steep = (1.0 + self.contrast / 100.0).powi(2);
        let light = (light - 0.5) * steep + 0.5 + self.brightness / 100.0;
        (light * 255.0).round() as u8
    }
}

impl Smoothing {
    /// How many pixels on each side a pixel follows from.
    pub(crate) fn reach(self) -> u8 {
        match self {
            Smoothing::None => 0,
            Smoothing::Bilinear => 1,
            Smoothing::Cubic => 2,
        }
    }

    /// The colour at a place between the pixels of a picture that is `width` pixels wide.
    pub(crate) fn colour(self, pixels: &[[u8; 4]], width: usize, (x, y): (f64, f64)) -> [u8; 4] {
        let height = pixels.len() / width;
        let within = |place: f64, length: usize| (place.max(0.0) as usize).min(length - 1);
        if self == Smoothing::None {
            return pixels[within(y, height) * width + within(x, width)];
        }
        // From the middle of one pixel to the middle of the next.
        let (x, y) = (x - 0.5, y - 0.5);
        let (across, down) = (self.weights(x - x.floor()), self.weights(y - y.floor()));
        let mut sum = [0.0; 4];
        for (row, down) in down.into_iter().enumerate() {
            let row = within(y.floor() + row as f64 - 1.0, height) * width;
            for (column, across) in across.into_iter().enumerate() {
                let weight = across * down;
                if weight == 0.0 {
                    continue;
                }
                let pixel = pixels[row + within(x.floor() + column as f64 - 1.0, width)];
                // What cannot be seen has no colour to give.
                let opacity = weight * f64::from(pixel[3]);
                for part in 0..3 {
                    sum[part] += opacity * f64::from(pixel[part]);
                }
                sum[3] += opacity;
            }
        }
        if sum[3] <= 0.5 {
            return [0; 4];
        }
        let colour = |part: usize| (sum[part] / sum[3]).round() as u8;
        [colour(0), colour(1), colour(2), sum[3].round() as u8]
    }

    /// How much the pixel before, the two beside and the one after count, at this part of the way between those beside.
    fn weights(self, part: f64) -> [f64; 4] {
        match self {
            Smoothing::None => [0.0, 1.0, 0.0, 0.0],
            Smoothing::Bilinear => [0.0, 1.0 - part, part, 0.0],
            // Keys (1981), which goes through the pixels themselves.
            Smoothing::Cubic => {
                let near = |far: f64| (1.5 * far - 2.5) * far * far + 1.0;
                let further = |far: f64| ((-0.5 * far + 2.5) * far - 4.0) * far + 2.0;
                [
                    further(1.0 + part),
                    near(part),
                    near(1.0 - part),
                    further(2.0 - part),
                ]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adjusted(finish: &Finish, colour: [u8; 4]) -> [u8; 4] {
        let mut colours = [colour];
        finish.adjust(&mut colours);
        colours[0]
    }

    #[test]
    fn colours_stay_until_something_is_asked_for() {
        let colour = [0, 100, 255, 9];
        assert_eq!(adjusted(&Finish::default(), colour), colour);
        let usual = Finish::default;
        for (finish, expected) in [
            (
                Finish {
                    brightness: 20.0,
                    ..usual()
                },
                [51, 151, 255, 9],
            ),
            (
                Finish {
                    contrast: -100.0,
                    ..usual()
                },
                [128, 128, 128, 9],
            ),
            (
                Finish {
                    gamma: 2.0,
                    ..usual()
                },
                [0, 160, 255, 9],
            ),
            (
                Finish {
                    saturation: -100.0,
                    ..usual()
                },
                [90, 90, 90, 9],
            ),
        ] {
            assert_eq!(adjusted(&finish, colour), expected, "{finish:?}");
        }
    }

    #[test]
    fn only_numbers_that_make_sense_are_possible() {
        assert!(Finish::default().is_possible());
        for finish in [
            Finish {
                brightness: 101.0,
                ..Finish::default()
            },
            Finish {
                gamma: 0.0,
                ..Finish::default()
            },
            Finish {
                contrast: f64::NAN,
                ..Finish::default()
            },
            Finish {
                hidden: vec![Range::new(0.0, 1.0).unwrap(); MOST_HIDDEN + 1],
                ..Finish::default()
            },
        ] {
            assert!(!finish.is_possible(), "{finish:?}");
        }
    }

    #[test]
    fn smoothing_goes_through_the_pixels_and_evenly_between_them() {
        let grey = |level: u8| [level, level, level, 255];
        let pixels = [10, 20, 30, 40, 10, 20, 30, 40].map(grey);
        for smoothing in [Smoothing::Bilinear, Smoothing::Cubic] {
            for (index, level) in [10, 20, 30, 40].into_iter().enumerate() {
                let middle = (index as f64 + 0.5, 0.5);
                assert_eq!(smoothing.colour(&pixels, 4, middle), grey(level));
            }
            assert_eq!(smoothing.colour(&pixels, 4, (2.0, 1.0)), grey(25));
            // Beyond the edge the last pixel goes on.
            assert_eq!(smoothing.colour(&pixels, 4, (-9.0, 99.0)), grey(10));
            for part in [0.0, 0.3, 0.9] {
                let sum: f64 = smoothing.weights(part).iter().sum();
                assert!((sum - 1.0).abs() < 1e-12);
            }
        }
        assert_eq!(Smoothing::None.colour(&pixels, 4, (1.99, 0.0)), grey(20));
    }

    #[test]
    fn a_pixel_that_is_not_seen_gives_no_colour_to_those_beside_it() {
        let pixels = [[200, 0, 0, 255], [0, 255, 0, 0]];
        let between = Smoothing::Bilinear.colour(&pixels, 2, (1.0, 0.5));
        assert_eq!(between, [200, 0, 0, 128]);
        let hidden = Smoothing::Bilinear.colour(&pixels, 2, (1.5, 0.5));
        assert_eq!(hidden, [0; 4]);
    }
}
