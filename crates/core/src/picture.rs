use std::iter;

use crate::error::Result;
use crate::raster::{BandInfo, Raster, Window};
use crate::relief::{Ground, Heights, Light, height_unit};
use crate::style::{Colours, MIDDLE, Style};

/// A raster made ready for the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Red, green, blue and opacity of each pixel, row by row. Pixels without data are fully transparent.
    pub rgba: Vec<u8>,
}

/// The pixels of every band that a style shows.
struct Shown {
    values: Vec<Vec<f64>>,
    /// From 0 to 1, or `None` when all pixels are opaque.
    opacity: Option<Vec<f64>>,
}

/// The most pixels worth decoding for one picture. More than this takes over a second, so samples have to do.
pub(crate) const MAX_DECODED: usize = 32 * 1024 * 1024;

/// The same where samples would stay for good, since no overviews come that would replace them. Takes a few seconds.
const MAX_DECODED_FOR_GOOD: usize = 8 * MAX_DECODED;

/// The side of the square read for each sample.
const PATCH_SIDE: usize = 32;

impl Raster {
    /// Draws the whole raster in its first style, so that its longer side is at most `longest_side` pixels.
    pub fn picture(&self, longest_side: usize) -> Result<Picture> {
        let (whole, width, height) = self.reduced(longest_side);
        self.draw_window(&self.first_style()?, whole, width, height)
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
        style: &Style,
        window: Window,
        width: usize,
        height: usize,
    ) -> Result<Picture> {
        style.check(self.info())?;
        let Shown { values, opacity } = self.read_shown(style, window, width, height)?;
        Ok(self.paint(style, &values, opacity.as_deref(), window, width, height))
    }

    /// A pixel that the style hides is not opaque at all.
    fn read_shown(
        &self,
        style: &Style,
        window: Window,
        width: usize,
        height: usize,
    ) -> Result<Shown> {
        let bands = style.bands();
        let values = bands
            .iter()
            .map(|&band| self.read(band, window, width, height))
            .collect::<Result<Vec<_>>>()?;
        let mut opacity = self.opacity(window, width, height)?;
        if !style.finish.hidden.is_empty() {
            let opacity = opacity.get_or_insert_with(|| vec![1.0; width * height]);
            hide(style, &self.inks(style), &slices(&values), opacity);
        }
        Ok(Shown { values, opacity })
    }

    /// What a style shows, band by band.
    pub(crate) fn inks(&self, style: &Style) -> Vec<Ink<'_>> {
        (style.bands().into_iter())
            .map(|number| Ink {
                band: &self.info().bands[number - 1],
                unit: height_unit(self, number),
            })
            .collect()
    }

    /// Draws part of the raster roughly, from samples: one colour for each, in as many as can be read quickly.
    pub(crate) fn draw_roughly(&self, style: &Style, window: Window) -> Result<Picture> {
        style.check(self.info())?;
        let bands = style.bands();
        let patches = self.patches(window, MAX_DECODED / 8);
        let (columns, rows) = (patches.columns, patches.rows);
        let mut values = vec![Vec::with_capacity(columns * rows); bands.len()];
        let mut opacities = Vec::with_capacity(columns * rows);
        for patch in patches {
            let (width, height) = (patch.width, patch.height);
            let Shown {
                values: shown,
                opacity,
            } = self.read_shown(style, patch, width, height)?;
            let seen = |index: usize| opacity.as_ref().map_or(1.0, |opacity| opacity[index]);
            for ((&band, pixels), means) in bands.iter().zip(shown).zip(&mut values) {
                let info = &self.info().bands[band - 1];
                if style.has_codes() {
                    // Between two codes lies no meaning.
                    let middle = height / 2 * width + width / 2;
                    means.push(pixels[middle]);
                    continue;
                }
                let (mut sum, mut count) = (0.0, 0.0);
                for (index, value) in pixels.iter().enumerate() {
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
        Ok(self.paint(style, &values, Some(&opacities), window, columns, rows))
    }

    fn paint(
        &self,
        style: &Style,
        values: &[Vec<f64>],
        opacity: Option<&[f64]>,
        window: Window,
        width: usize,
        height: usize,
    ) -> Picture {
        Picture {
            width,
            height,
            rgba: Frame {
                window,
                width,
                height,
            }
            .paint(
                style,
                &self.inks(style),
                &slices(values),
                opacity,
                self.ground(),
            ),
        }
    }

    /// Whether to read all of `window`, in `width` by `height` pixels, rather than samples of it.
    pub(crate) fn is_worth_reading(&self, window: Window, width: usize, height: usize) -> bool {
        let block = (self.info().bands.iter())
            .map(|band| band.block_size.0.saturating_mul(band.block_size.1))
            .max();
        // At the actual size overviews are of no use.
        let is_for_good =
            (width, height) == (window.width, window.height) || !self.needs_overviews();
        // A block is decoded whole, in memory.
        let most = match is_for_good && block.is_none_or(|pixels| pixels <= MAX_DECODED) {
            true => MAX_DECODED_FOR_GOOD,
            false => MAX_DECODED,
        };
        self.decoded_pixels(window, width, height) <= most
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
    pub(crate) fn patches(&self, window: Window, decoded: usize) -> Patches {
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

/// A band as a style shows it.
#[derive(Clone, Copy)]
pub(crate) struct Ink<'a> {
    pub(crate) band: &'a BandInfo,
    /// Metres for each step in its values, when they are heights.
    pub(crate) unit: f64,
}

fn slices(values: &[Vec<f64>]) -> Vec<&[f64]> {
    values.iter().map(Vec::as_slice).collect()
}

/// Makes the pixels see-through that a style hides: those in which every band holds a value to hide.
pub(crate) fn hide(style: &Style, inks: &[Ink], values: &[&[f64]], opacity: &mut [f64]) {
    for (index, opacity) in opacity.iter_mut().enumerate() {
        let mut bands = iter::zip(inks, values);
        if bands.all(|(ink, values)| style.finish.hides(ink.band, values[index])) {
            *opacity = 0.0;
        }
    }
}

/// Part of a raster, read in `width` by `height` pixels.
pub(crate) struct Frame {
    pub(crate) window: Window,
    pub(crate) width: usize,
    pub(crate) height: usize,
}

impl Frame {
    /// Red, green, blue and opacity of each pixel. `values` has those of one band after the other.
    pub(crate) fn paint(
        &self,
        style: &Style,
        inks: &[Ink],
        values: &[&[f64]],
        opacity: Option<&[f64]>,
        ground: &Ground,
    ) -> Vec<u8> {
        let mut rgba = vec![255; self.width * self.height * 4];
        let pixels = rgba.as_chunks_mut::<4>().0;
        if let Some(opacity) = opacity {
            for (pixel, opacity) in iter::zip(&mut *pixels, opacity) {
                pixel[3] = (opacity * 255.0).round() as u8;
            }
        }
        for (index, (&Ink { band, unit }, &values)) in iter::zip(inks, values).enumerate() {
            let mut paint = |colour: &dyn Fn(&mut [u8; 4], f64)| {
                for (pixel, &value) in iter::zip(&mut *pixels, values) {
                    if band.is_missing(value) {
                        pixel[3] = 0;
                    } else {
                        colour(pixel, value);
                    }
                }
            };
            let range = style
                .channels()
                .get(index)
                .and_then(|channel| channel.range);
            let level = |value: f64| range.map_or(MIDDLE, |range| range.level(value));
            let brightness = |light: &Light| {
                let is_hidden = |index: usize| opacity.is_some_and(|opacity| opacity[index] == 0.0);
                let is_missing = |index: usize| is_hidden(index) || band.is_missing(values[index]);
                let heights = Heights {
                    values,
                    is_missing: &is_missing,
                    window: self.window,
                    width: self.width,
                    height: self.height,
                    unit,
                };
                heights.brightness(light, ground)
            };
            match &style.colours {
                Colours::Bands(_) => paint(&|pixel, value| pixel[index] = level(value)),
                Colours::Ramp {
                    ramp,
                    is_reversed,
                    light,
                    ..
                } => {
                    let colours = ramp.colours();
                    let turned = if *is_reversed { 255 } else { 0 };
                    paint(&|pixel, value| {
                        let colour = colours[usize::from(level(value) ^ turned)];
                        pixel[..3].copy_from_slice(&colour);
                    });
                    if let Some(light) = light {
                        for (pixel, brightness) in iter::zip(&mut *pixels, brightness(light)) {
                            light.shade(&mut pixel[..3], brightness);
                        }
                    }
                }
                Colours::Relief { light, .. } => {
                    paint(&|_, _| {});
                    for (pixel, brightness) in iter::zip(&mut *pixels, brightness(light)) {
                        pixel[..3].fill((brightness * 255.0).round() as u8);
                    }
                }
                Colours::Classes(classes) => {
                    paint(&|pixel, value| lay(pixel, classes.colour(value)));
                }
                Colours::Values(codes) => {
                    paint(&|pixel, value| lay(pixel, codes.colour(value)));
                }
                Colours::Palette { .. } => {
                    let palette = band.palette.as_deref().unwrap_or_default();
                    paint(&|pixel, value| match palette.get(value as usize) {
                        Some(&colour) if value >= 0.0 => lay(pixel, colour),
                        _ => pixel[3] = 0,
                    });
                }
            }
        }
        style.finish.adjust(pixels);
        rgba
    }
}

/// Gives a pixel a colour with an opacity, and keeps how far the file hides it.
fn lay(pixel: &mut [u8; 4], [red, green, blue, opacity]: [u8; 4]) {
    let seen = u16::from(pixel[3]) * u16::from(opacity);
    *pixel = [red, green, blue, (seen / 255) as u8];
}

/// Row by row, from the top left.
pub(crate) struct Patches {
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
