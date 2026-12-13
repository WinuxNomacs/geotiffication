use crate::error::{Error, Result};
use crate::raster::{Raster, Window};

/// A raster made ready for the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Red, green, blue and opacity of each pixel, row by row. Pixels without data are fully transparent.
    pub rgba: Vec<u8>,
}

impl Raster {
    /// Draws the whole raster so that its longer side is at most `longest_side` pixels.
    ///
    /// Three or more 8-bit bands are shown as red, green and blue. Otherwise the first band is shown in grey, from its
    /// lowest value in black to its highest in white.
    pub fn picture(&self, longest_side: usize) -> Result<Picture> {
        let info = self.info();
        let longest = info.width.max(info.height).max(1);
        let scaled = |length: usize| {
            if longest <= longest_side {
                length
            } else {
                (length as f64 / longest as f64 * longest_side as f64) as usize
            }
            .max(1)
        };
        let (width, height) = (scaled(info.width), scaled(info.height));
        let whole = Window {
            x: 0,
            y: 0,
            width: info.width,
            height: info.height,
        };

        let in_colour =
            info.bands.len() >= 3 && info.bands[..3].iter().all(|band| band.data_type == "Byte");
        let shown = if in_colour {
            &info.bands[..3]
        } else {
            info.bands.get(..1).unwrap_or_default()
        };
        if shown.is_empty() {
            return Err(Error::new("the file has no bands"));
        }
        let mut rgba = vec![255; width * height * 4];
        for (index, band) in shown.iter().enumerate() {
            let values = self.read(index + 1, whole, width, height)?;
            let has_data = |value: f64| value.is_finite() && band.nodata != Some(value);
            let (low, high) = if in_colour {
                (0.0, 255.0)
            } else {
                values
                    .iter()
                    .filter(|&&value| has_data(value))
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), &value| {
                        (low.min(value), high.max(value))
                    })
            };
            for (pixel, &value) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(&values) {
                if !has_data(value) {
                    pixel[3] = 0;
                    continue;
                }
                let level = if high > low {
                    ((value - low) / (high - low) * 255.0).round() as u8
                } else {
                    128
                };
                if in_colour {
                    pixel[index] = level
                } else {
                    pixel[..3].fill(level)
                }
            }
        }
        Ok(Picture {
            width,
            height,
            rgba,
        })
    }
}
