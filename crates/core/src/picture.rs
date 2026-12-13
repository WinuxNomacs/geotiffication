use std::iter;

use crate::error::{Error, Result};
use crate::raster::{BandInfo, Raster, Window};

/// A raster made ready for the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Red, green, blue and opacity of each pixel, row by row. Pixels without data are fully transparent.
    pub rgba: Vec<u8>,
}

/// How the values of a raster become colours. Bands are counted from 1.
#[derive(Debug, Clone, PartialEq)]
pub enum Look {
    /// Three 8-bit bands, as red, green and blue.
    Colour([usize; 3]),
    /// One band in grey, from `low` in black to `high` in white.
    Grey { band: usize, low: f64, high: f64 },
}

/// Enough pixels to find the range of values in.
const RANGE_SIDE: usize = 1024;

/// The most pixels worth decoding for one picture. More than this takes over a second, so samples have to do.
pub(crate) const MAX_DECODED: usize = 32 * 1024 * 1024;

/// The side of the square read for each sample.
const PATCH_SIDE: usize = 32;

impl Look {
    fn bands(&self) -> &[usize] {
        match self {
            Look::Colour(bands) => bands,
            Look::Grey { band, .. } => std::slice::from_ref(band),
        }
    }
}

impl Raster {
    /// A look that suits the file: three or more 8-bit bands in colour, anything else by its first band in grey, from its
    /// lowest value to its highest. In a large file without overviews the range comes from samples, and in a damaged one
    /// from those that can be read.
    pub fn look(&self) -> Result<Look> {
        let info = self.info();
        let mut candidates = (1..=info.bands.len()).filter(|&band| info.opacity_band != Some(band));
        let Some(first) = candidates.next() else {
            return Err(Error::new("the file has no bands to show"));
        };
        if let (Some(second), Some(third)) = (candidates.next(), candidates.next()) {
            let bands = [first, second, third];
            if bands
                .iter()
                .all(|&band| info.bands[band - 1].data_type == "Byte")
            {
                return Ok(Look::Colour(bands));
            }
        }

        let (whole, width, height) = self.reduced(RANGE_SIDE);
        let mut range = Range::default();
        let is_quick = self.decoded_pixels(whole, width, height) <= MAX_DECODED;
        if !is_quick || range.add(self, first, whole, width, height).is_err() {
            let (mut any_read, mut problem) = (false, None);
            for patch in self.patches(whole, MAX_DECODED) {
                match range.add(self, first, patch, patch.width, patch.height) {
                    Ok(()) => any_read = true,
                    Err(error) => problem = Some(error),
                }
            }
            if let (false, Some(problem)) = (any_read, problem) {
                return Err(problem);
            }
        }
        Ok(Look::Grey {
            band: first,
            low: range.low,
            high: range.high,
        })
    }

    /// Draws the whole raster so that its longer side is at most `longest_side` pixels.
    pub fn picture(&self, longest_side: usize) -> Result<Picture> {
        let (whole, width, height) = self.reduced(longest_side);
        self.draw_window(&self.look()?, whole, width, height)
    }

    /// The whole raster, and the size that brings its longer side down to `longest_side` pixels.
    fn reduced(&self, longest_side: usize) -> (Window, usize, usize) {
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
        let whole = Window {
            x: 0,
            y: 0,
            width: info.width,
            height: info.height,
        };
        (whole, scaled(info.width), scaled(info.height))
    }

    /// Draws part of the raster in `width` by `height` pixels.
    pub(crate) fn draw_window(
        &self,
        look: &Look,
        window: Window,
        width: usize,
        height: usize,
    ) -> Result<Picture> {
        let values = look
            .bands()
            .iter()
            .map(|&band| self.read(band, window, width, height))
            .collect::<Result<Vec<_>>>()?;
        let opacity = self.opacity(window, width, height)?;
        Ok(self.paint(look, &values, opacity.as_deref(), width, height))
    }

    /// Draws part of the raster roughly, from samples: one colour for each, in as many as can be read quickly.
    pub(crate) fn draw_roughly(&self, look: &Look, window: Window) -> Result<Picture> {
        let patches = self.patches(window, MAX_DECODED / 8);
        let (columns, rows) = (patches.columns, patches.rows);
        let mut values = vec![Vec::with_capacity(columns * rows); look.bands().len()];
        let mut opacities = Vec::with_capacity(columns * rows);
        for patch in patches {
            let (width, height) = (patch.width, patch.height);
            let opacity = self.opacity(patch, width, height)?;
            let seen = |index: usize| opacity.as_ref().map_or(1.0, |opacity| opacity[index]);
            for (&band, means) in look.bands().iter().zip(&mut values) {
                let info = &self.info().bands[band - 1];
                let (mut sum, mut count) = (0.0, 0.0);
                for (index, value) in self.read(band, patch, width, height)?.iter().enumerate() {
                    if seen(index) > 0.0 && !info.is_missing(*value) {
                        sum += value;
                        count += 1.0;
                    }
                }
                means.push(sum / count);
            }
            let pixels = width * height;
            opacities.push((0..pixels).map(seen).sum::<f64>() / pixels as f64);
        }
        Ok(self.paint(look, &values, Some(&opacities), columns, rows))
    }

    fn paint(
        &self,
        look: &Look,
        values: &[Vec<f64>],
        opacity: Option<&[f64]>,
        width: usize,
        height: usize,
    ) -> Picture {
        let mut rgba = vec![255; width * height * 4];
        let pixels = rgba.as_chunks_mut::<4>().0;
        if let Some(opacity) = opacity {
            for (pixel, opacity) in iter::zip(&mut *pixels, opacity) {
                pixel[3] = (opacity * 255.0).round() as u8;
            }
        }
        for (channel, (&band, values)) in iter::zip(look.bands(), values).enumerate() {
            let band: &BandInfo = &self.info().bands[band - 1];
            for (pixel, &value) in iter::zip(&mut *pixels, values) {
                if band.is_missing(value) {
                    pixel[3] = 0;
                }
                match look {
                    Look::Colour(_) => pixel[channel] = value as u8,
                    Look::Grey { low, high, .. } => {
                        let level = if high > low {
                            ((value - low) / (high - low) * 255.0).round() as u8
                        } else {
                            128
                        };
                        pixel[..3].fill(level);
                    }
                }
            }
        }
        Picture {
            width,
            height,
            rgba,
        }
    }

    /// The number of pixels that GDAL has to decode to read `window` in `width` by `height` pixels.
    pub(crate) fn decoded_pixels(&self, window: Window, width: usize, height: usize) -> usize {
        let Some(band) = self.info().bands.first() else {
            return 0;
        };
        if band.overviews > 0 && width < window.width && height < window.height {
            // The overview that fits best is at most twice as fine as needed.
            return width.saturating_mul(height).saturating_mul(4);
        }
        let blocks = |start: usize, length: usize, block: usize, read: usize| {
            let block = block.max(1);
            ((start + length).div_ceil(block) - start / block).min(read)
        };
        let columns = blocks(window.x, window.width, band.block_size.0, width);
        let rows = blocks(window.y, window.height, band.block_size.1, height);
        columns
            .saturating_mul(rows)
            .saturating_mul(band.block_size.0.saturating_mul(band.block_size.1))
    }

    /// Small squares spread evenly over `window`, each inside one block, so that at most `decoded` pixels have to be
    /// decoded for all of them.
    fn patches(&self, window: Window, decoded: usize) -> Patches {
        let (block_width, block_height) = self
            .info()
            .bands
            .first()
            .map_or((1, 1), |band| band.block_size);
        let block_pixels = block_width.saturating_mul(block_height).max(1);
        let side = (decoded / block_pixels).isqrt().clamp(1, 64);
        Patches {
            window,
            columns: side.min(window.width),
            rows: side.min(window.height),
            block: (block_width.max(1), block_height.max(1)),
            next: 0,
        }
    }
}

/// The lowest and highest value that can be seen.
struct Range {
    low: f64,
    high: f64,
}

impl Default for Range {
    fn default() -> Self {
        Range {
            low: f64::INFINITY,
            high: f64::NEG_INFINITY,
        }
    }
}

impl Range {
    fn add(
        &mut self,
        raster: &Raster,
        band: usize,
        window: Window,
        width: usize,
        height: usize,
    ) -> Result<()> {
        let values = raster.read(band, window, width, height)?;
        let opacity = raster.opacity(window, width, height)?;
        let info = &raster.info().bands[band - 1];
        for (index, &value) in values.iter().enumerate() {
            let hidden = opacity
                .as_ref()
                .is_some_and(|opacity| (opacity[index] * 255.0).round() == 0.0);
            if !hidden && !info.is_missing(value) {
                self.low = self.low.min(value);
                self.high = self.high.max(value);
            }
        }
        Ok(())
    }
}

/// Row by row, from the top left.
struct Patches {
    window: Window,
    columns: usize,
    rows: usize,
    block: (usize, usize),
    next: usize,
}

impl Iterator for Patches {
    type Item = Window;

    fn next(&mut self) -> Option<Window> {
        if self.next >= self.columns * self.rows {
            return None;
        }
        let (column, row) = (self.next % self.columns, self.next / self.columns);
        self.next += 1;
        // Around the middle of the cell, but not past the edge of the block that the middle is in.
        let along = |start: usize, length: usize, cell: usize, cells: usize, block: usize| {
            let middle = start + (length * (2 * cell + 1)) / (2 * cells);
            let block_start = middle / block * block;
            let from = middle
                .saturating_sub(PATCH_SIDE / 2)
                .max(start)
                .max(block_start);
            let to = (from + PATCH_SIDE)
                .min(start + length)
                .min(block_start + block);
            (from, to - from)
        };
        let (window, block) = (self.window, self.block);
        let (x, width) = along(window.x, window.width, column, self.columns, block.0);
        let (y, height) = along(window.y, window.height, row, self.rows, block.1);
        Some(Window {
            x,
            y,
            width,
            height,
        })
    }
}
