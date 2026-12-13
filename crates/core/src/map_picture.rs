//! A picture of a map, as a file.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use crate::error::{Error, Result};
use crate::new_file::NewFile;
use crate::picture::Picture;
use crate::placed::{Area, Drawing, PlacedRaster};
use crate::style::Style;

/// A raster that is part of the picture.
pub struct Drawn<'a> {
    pub raster: &'a PlacedRaster,
    pub style: &'a Style,
    /// From 0, which is see-through, to 1.
    pub opacity: f32,
}

/// The most pixels drawn at once.
const STRIP: usize = 4 * 1024 * 1024;

/// The most pixels in the whole picture: 400 MB of memory.
const MOST_PIXELS: usize = 100 * 1000 * 1000;

/// Draws rasters over each other, the first one at the bottom. Where there is no data the picture is see-through.
pub fn draw_map(layers: &[Drawn], area: Area, width: usize, height: usize) -> Result<Drawing> {
    let is_possible = width
        .checked_mul(height)
        .is_some_and(|pixels| pixels > 0 && pixels <= MOST_PIXELS);
    if !is_possible {
        return Err(Error::new(format!(
            "cannot make a picture of {width} x {height} pixels"
        )));
    }
    let mut rgba = vec![0; width * height * 4];
    let mut is_rough = false;
    let rows = (STRIP / width).max(1);
    for (index, strip) in rgba.chunks_mut(rows * width * 4).enumerate() {
        let top = index * rows;
        let bottom = top + strip.len() / (width * 4);
        let at = |row: usize| area.north - area.height() * row as f64 / height as f64;
        let part = Area {
            north: at(top),
            south: at(bottom),
            ..area
        };
        for layer in layers {
            let drawing = layer
                .raster
                .draw(layer.style, part, width, bottom - top)
                .map_err(|error| {
                    let file = &layer.raster.raster().info().path;
                    error.context(format_args!("cannot draw {}", file.display()))
                })?;
            is_rough |= drawing.is_rough;
            lay_over(strip, &drawing.picture.rgba, layer.opacity);
        }
    }
    Ok(Drawing {
        picture: Picture {
            width,
            height,
            rgba,
        },
        is_rough,
    })
}

fn lay_over(below: &mut [u8], above: &[u8], opacity: f32) {
    let opacity = opacity.clamp(0.0, 1.0);
    let (below, above) = (below.as_chunks_mut::<4>().0, above.as_chunks::<4>().0);
    for (below, above) in below.iter_mut().zip(above) {
        let over = f32::from(above[3]) / 255.0 * opacity;
        if over >= 1.0 || below[3] == 0 {
            *below = *above;
            below[3] = (over * 255.0).round() as u8;
            continue;
        }
        let under = f32::from(below[3]) / 255.0 * (1.0 - over);
        let whole = over + under;
        for channel in 0..3 {
            let mixed = f32::from(above[channel]) * over + f32::from(below[channel]) * under;
            below[channel] = (mixed / whole).round() as u8;
        }
        below[3] = (whole * 255.0).round() as u8;
    }
}

/// What the system said, without the words of the library around it.
fn system_error(error: png::EncodingError) -> io::Error {
    match error {
        png::EncodingError::IoError(error) => error,
        error => error.into(),
    }
}

impl Picture {
    /// Writes the picture as a PNG file. `sources` are the files it shows: it never replaces one of them.
    pub fn save_png(&self, file: &Path, sources: &[&Path], overwrite: bool) -> Result<()> {
        let save = || {
            let new = NewFile::create(file, sources, overwrite)?;
            let writer =
                File::create_new(new.path()).map_err(|error| Error::new(error.to_string()))?;
            self.write_png(writer)
                .map_err(|error| Error::new(error.to_string()))?;
            new.finish()
        };
        save()
            .map_err(|error: Error| error.context(format_args!("cannot write {}", file.display())))
    }

    fn write_png(&self, file: impl Write) -> io::Result<()> {
        let too_large = |_| io::Error::other("the picture is too large");
        let (width, height) = (
            u32::try_from(self.width).map_err(too_large)?,
            u32::try_from(self.height).map_err(too_large)?,
        );
        let mut file = BufWriter::new(file);
        let mut encoder = png::Encoder::new(&mut file, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(system_error)?;
        writer.write_image_data(&self.rgba).map_err(system_error)?;
        writer.finish().map_err(system_error)?;
        // Dropping it would hide that the last part could not be written.
        file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_are_mixed_by_their_opacity() {
        let mix = |below: [u8; 4], above: [u8; 4], opacity: f32| {
            let mut below = below;
            lay_over(&mut below, &above, opacity);
            below
        };
        let (black, white, nothing) = ([0, 0, 0, 255], [255; 4], [0; 4]);
        assert_eq!(mix(black, white, 1.0), white);
        assert_eq!(mix(black, white, 0.0), black);
        assert_eq!(mix(black, white, 0.5), [128, 128, 128, 255]);
        assert_eq!(mix(black, nothing, 1.0), black);
        assert_eq!(mix(nothing, white, 0.5), [255, 255, 255, 128]);
        // Half of what shows through half of it: a quarter is see-through.
        assert_eq!(mix([0, 0, 0, 128], white, 0.5), [170, 170, 170, 192]);
    }

    /// Takes only so many bytes, as a full disk does.
    struct Full(usize);

    impl Write for Full {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > self.0 {
                return Err(io::ErrorKind::StorageFull.into());
            }
            self.0 -= bytes.len();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_disk_that_is_full_at_any_point_is_an_error() {
        let mut state = 1_u32;
        let mut noise = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        };
        let picture = Picture {
            width: 64,
            height: 64,
            rgba: (0..64 * 64 * 4).map(|_| noise()).collect(),
        };
        let mut whole = Vec::new();
        picture.write_png(&mut whole).unwrap();
        assert!(whole.len() > 12_000);
        for room in [0, 10, 5000, whole.len() - 1] {
            let error = picture.write_png(Full(room)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::StorageFull, "{room}");
        }
        picture.write_png(Full(whole.len())).unwrap();
    }
}
