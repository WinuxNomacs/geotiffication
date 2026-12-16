//! Removing small patches: pixels that lie beside each other and have the same value, such as specks in a land cover map.

use std::path::Path;
use std::ptr;

use gdal::raster::RasterBand;
use gdal::{Dataset, DatasetOptions, GdalOpenFlags};

use crate::compute::check_rows;
use crate::engine;
use crate::error::{Error, Result};
use crate::job::{OnProgress, Watcher, report, watch};
use crate::raster::{Raster, Window};

/// Every patch takes memory, and so do the pieces that one is put together from: with this many, 3 GB.
const MOST_PIECES: u64 = 80_000_000;

/// Which patches to remove. Each gets the value of the largest one beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Patches {
    /// The size in pixels from which on they stay.
    pub smallest: usize,
    /// Whether pixels that only share a corner lie beside each other.
    pub with_corners: bool,
}

impl Patches {
    pub(crate) fn check(&self) -> Result<()> {
        match i32::try_from(self.smallest) {
            Ok(2..) => Ok(()),
            Ok(_) => Err(Error::new(
                "the smallest patch to keep has 2 pixels or more: with 1, all would stay",
            )),
            Err(_) => Err(Error::new("the smallest patch to keep has too many pixels")),
        }
    }

    /// Changes the pixels in the only band of this file.
    pub(crate) fn remove(&self, file: &Path, on_progress: OnProgress) -> Result<()> {
        self.check()?;
        let counting = &mut |done| on_progress(done * 0.3);
        self.check_pieces(&Raster::open(file)?, MOST_PIECES, counting)?;
        let dataset = Dataset::open_ex(
            file,
            DatasetOptions {
                open_flags: GdalOpenFlags::GDAL_OF_UPDATE | GdalOpenFlags::GDAL_OF_RASTER,
                ..Default::default()
            },
        )?;
        self.run(&dataset.rasterband(1)?, &mut |done| {
            on_progress(0.3 + done * 0.7)
        })?;
        engine::forget_error();
        dataset.close()?;
        engine::system_error().map_or(Ok(()), Err)
    }

    fn run(&self, band: &RasterBand, on_progress: OnProgress) -> Result<()> {
        let mask = band.open_mask_band()?;
        let mut watcher = Watcher::new(on_progress);
        engine::forget_error();
        // SAFETY: the handles belong to the two bands, and the watcher is used by nothing else. All outlive the call. The band
        // may be the source and the result at once.
        let outcome = unsafe {
            let band = band.c_rasterband();
            gdal_sys::GDALSieveFilter(
                band,
                mask.c_rasterband(),
                band,
                self.smallest as i32,
                if self.with_corners { 8 } else { 4 },
                ptr::null_mut(),
                Some(watch),
                watcher.pointer(),
            )
        };
        watcher.outcome(outcome == gdal_sys::CPLErr::CE_None)
    }

    /// Fails when there are too many for GDAL, which otherwise takes all memory there is.
    fn check_pieces(&self, raster: &Raster, most: u64, on_progress: OnProgress) -> Result<()> {
        let (width, height) = (raster.info().width, raster.info().height);
        check_rows(width)?;
        let mut pieces = Pieces {
            with_corners: self.with_corners,
            above: Vec::new(),
            count: 0,
        };
        // Whole rows, since a patch can go on in the next one.
        let rows = (1024 * 1024 / width).clamp(1, 256);
        for y in (0..height).step_by(rows) {
            report(on_progress, y, height)?;
            let window = Window {
                x: 0,
                y,
                width,
                height: rows.min(height - y),
            };
            let values = raster.read(1, window, width, window.height)?;
            for row in values.chunks_exact(width) {
                pieces.add(row);
            }
            if pieces.count > most {
                return Err(Error::new(format!(
                    "it has more than {} million patches, which need too much memory: take a part of it, larger pixels or fewer classes",
                    most / 1_000_000
                )));
            }
        }
        Ok(())
    }
}

/// Counts where a patch begins, row by row.
struct Pieces {
    with_corners: bool,
    above: Vec<f64>,
    count: u64,
}

impl Pieces {
    fn add(&mut self, row: &[f64]) {
        let above = |x: usize| self.above.get(x).copied().unwrap_or(f64::NAN);
        let begins = |x: usize| {
            let value = row[x];
            let has_left = x > 0 && row[x - 1] == value;
            let has_corner =
                self.with_corners && (x > 0 && above(x - 1) == value || above(x + 1) == value);
            !(has_left || above(x) == value || has_corner)
        };
        self.count += (0..row.len()).filter(|&x| begins(x)).count() as u64;
        self.above.clear();
        self.above.extend_from_slice(row);
    }
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use super::*;

    fn pieces(rows: &[&str], with_corners: bool) -> u64 {
        let mut pieces = Pieces {
            with_corners,
            above: Vec::new(),
            count: 0,
        };
        for row in rows {
            let row: Vec<f64> = row.bytes().map(f64::from).collect();
            pieces.add(&row);
        }
        pieces.count
    }

    #[test]
    fn pieces_are_counted_where_they_begin() {
        assert_eq!(pieces(&["aaa", "aaa"], false), 1);
        assert_eq!(pieces(&["aba", "bab"], false), 6);
        assert_eq!(pieces(&["aba", "bab"], true), 3);
        assert_eq!(pieces(&["abb", "bba"], true), 3);
        // Two pieces that turn out to be one patch.
        assert_eq!(pieces(&["aba", "aaa"], false), 3);
    }

    #[test]
    fn a_file_with_too_many_patches_is_refused_before_they_take_memory() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("board.tif");
        let board = |x: usize, y: usize, _| ((x + y) % 2) as u8;
        test_files::write_bytes(&path, (3000, 1500, 1), (0.0, 0.0), 1.0, board);
        let raster = Raster::open(&path).unwrap();
        let check = |with_corners, most| {
            let patches = Patches {
                smallest: 5,
                with_corners,
            };
            patches.check_pieces(&raster, most, &mut |_| ControlFlow::Continue(()))
        };
        let error = check(false, 4_000_000).unwrap_err().to_string();
        assert!(error.contains("more than 4 million patches"), "{error}");
        check(false, 4_500_000).unwrap();
        // Over corners, only the first row begins any.
        check(true, 3000).unwrap();
    }
}
