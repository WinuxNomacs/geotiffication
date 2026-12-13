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
    /// lowest value in black to its highest in white. The file's opacity band or mask decides what shows through.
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

        let opacity = self.opacity(whole, width, height)?;
        let mut rgba = vec![255; width * height * 4];
        if let Some(opacity) = &opacity {
            for (pixel, opacity) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(opacity) {
                pixel[3] = (opacity * 255.0).round() as u8;
            }
        }

        let coloured: Vec<usize> = (1..=info.bands.len())
            .filter(|&band| info.opacity_band != Some(band))
            .take(3)
            .collect();
        let in_colour = coloured.len() == 3
            && coloured
                .iter()
                .all(|&band| info.bands[band - 1].data_type == "Byte");
        let shown = if in_colour {
            &coloured[..]
        } else {
            coloured.get(..1).unwrap_or_default()
        };
        if shown.is_empty() {
            return Err(Error::new("the file has no bands to show"));
        }
        for (index, &band) in shown.iter().enumerate() {
            let values = self.read(band, whole, width, height)?;
            let nodata = info.bands[band - 1].nodata;
            let pixels = rgba.as_chunks_mut::<4>().0;
            for (pixel, &value) in pixels.iter_mut().zip(&values) {
                if !value.is_finite() || nodata == Some(value) {
                    pixel[3] = 0;
                }
            }
            let (low, high) = if in_colour {
                (0.0, 255.0)
            } else {
                pixels
                    .iter()
                    .zip(&values)
                    .filter(|(pixel, _)| pixel[3] > 0)
                    .fold(
                        (f64::INFINITY, f64::NEG_INFINITY),
                        |(low, high), (_, &value)| (low.min(value), high.max(value)),
                    )
            };
            for (pixel, &value) in pixels.iter_mut().zip(&values) {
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
