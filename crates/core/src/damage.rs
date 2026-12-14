use std::fs::File;
use std::io::{self, BufReader, ErrorKind, Read as _, Seek as _, SeekFrom};

use flate2::bufread::ZlibDecoder;
use gdal::Metadata;
use gdal::raster::RasterBand;

use crate::convert::STRICT_JPEG;
use crate::engine::Setting;
use crate::error::{Error, Result};
use crate::job::{OnProgress, report};
use crate::new_file::with_suffix;
use crate::raster::{MAX_BLOCK_BYTES, Raster, Window, check_block_size, read_raw};

/// The most damaged places described. The rest are only counted.
const MOST_DESCRIBED: usize = 100;

/// What reading every block of a file showed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// The number of blocks read: of the bands, their overviews and the mask.
    pub blocks: usize,
    pub damaged: usize,
    /// The first damaged blocks, at most 100.
    pub damage: Vec<Damage>,
}

/// A block that cannot be read, or whose checksum is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Damage {
    /// Counted from 1. `None` when the block holds all bands together.
    pub band: Option<usize>,
    /// 0 for the band itself, 1 for its first overview, and so on.
    pub overview: usize,
    /// The damage is in the mask of the band, not in its values.
    pub mask: bool,
    /// The pixels the block holds, in the band or overview it belongs to.
    pub window: Window,
    pub message: String,
}

impl Raster {
    /// Reads every block of the file, and says which are damaged.
    ///
    /// Damage is sure to show when a block no longer decodes. With Deflate compression, its checksum also shows nearly
    /// all other changes. The other kinds of compression have none, so there a changed pixel can go unnoticed.
    pub fn check(&self, on_progress: OnProgress) -> Result<Check> {
        let info = self.info();
        let _damage = Setting::set(STRICT_JPEG, "YES");
        // Then a block holds all bands, and reading it again for each would tell nothing new.
        let together = info.bands.len() > 1
            && self
                .dataset()
                .metadata_item("INTERLEAVE", "IMAGE_STRUCTURE")
                .is_some_and(|order| order == "PIXEL");
        let mut groups = Vec::new();
        for overview in 0..=info.bands.first().map_or(0, |band| band.overviews) {
            if together {
                groups.push((None, overview, false));
            } else {
                groups.extend((1..=info.bands.len()).map(|band| (Some(band), overview, false)));
            }
        }
        if info.has_mask {
            groups.push((None, 0, true));
        }

        let mut check = Check {
            blocks: 0,
            damaged: 0,
            damage: Vec::new(),
        };
        for &group in &groups {
            self.with_band(group, &mut |band| {
                check_block_size(band.block_size())?;
                check.blocks += blocks(band);
                Ok(())
            })?;
        }
        let mut done = 0;
        let mut pixels = Vec::new();
        let mut checksums = Checksums::of(self);
        for &group in &groups {
            self.with_band(group, &mut |band| {
                let (width, height) = band.size();
                let (block_width, block_height) = band.block_size();
                for y in (0..height).step_by(block_height) {
                    for x in (0..width).step_by(block_width) {
                        if done % 16 == 0 {
                            report(on_progress, done, check.blocks)?;
                        }
                        done += 1;
                        let window = Window {
                            x,
                            y,
                            width: block_width.min(width - x),
                            height: block_height.min(height - y),
                        };
                        let outcome = read_raw(band, window, &mut pixels).and_then(|()| {
                            let (_, overview, mask) = group;
                            match &mut checksums {
                                Some(checksums) if checksums.covers(overview, mask) => {
                                    checksums.check(band, x / block_width, y / block_height)
                                }
                                _ => Ok(()),
                            }
                        });
                        if let Err(error) = outcome {
                            check.damaged += 1;
                            if check.damage.len() < MOST_DESCRIBED {
                                let (band, overview, mask) = group;
                                check.damage.push(Damage {
                                    band,
                                    overview,
                                    mask,
                                    window,
                                    message: error.to_string(),
                                });
                            }
                        }
                    }
                }
                Ok(())
            })?;
        }
        report(on_progress, 1, 1)?;
        Ok(check)
    }

    fn with_band(
        &self,
        (band, overview, mask): (Option<usize>, usize, bool),
        work: &mut dyn FnMut(&RasterBand) -> Result<()>,
    ) -> Result<()> {
        let band = self.band(band.unwrap_or(1))?;
        if mask {
            work(&band.open_mask_band()?)
        } else if overview > 0 {
            work(&band.overview(overview - 1)?)
        } else {
            work(&band)
        }
    }
}

/// Compares blocks with the checksum that Deflate stores in each. GDAL does not: it returned wrong pixels without an error
/// for 4 in 10 files with one changed bit.
struct Checksums {
    file: File,
    overviews_elsewhere: bool,
    mask_elsewhere: bool,
}

impl Checksums {
    /// `None` when the file has no checksums.
    fn of(raster: &Raster) -> Option<Self> {
        if raster.info().compression.as_deref() != Some("DEFLATE") {
            return None;
        }
        let path = &raster.info().path;
        Some(Checksums {
            file: File::open(path).ok()?,
            overviews_elsewhere: with_suffix(path, ".ovr").exists(),
            mask_elsewhere: with_suffix(path, ".msk").exists(),
        })
    }

    /// The positions GDAL gives are in the file that holds the block, which can be one beside this one.
    fn covers(&self, overview: usize, mask: bool) -> bool {
        !(overview > 0 && self.overviews_elsewhere || mask && self.mask_elsewhere)
    }

    fn check(&mut self, band: &RasterBand, column: usize, row: usize) -> Result<()> {
        let number = |what: &str| -> Option<u64> {
            band.metadata_item(&format!("BLOCK_{what}_{column}_{row}"), "TIFF")?
                .parse()
                .ok()
        };
        // A block without a position was left out of the file, because it is empty.
        let (Some(start), Some(size)) = (number("OFFSET"), number("SIZE")) else {
            return Ok(());
        };
        let cannot = |error: io::Error| Error::new(error.to_string());
        self.file.seek(SeekFrom::Start(start)).map_err(cannot)?;
        let stored = BufReader::new((&self.file).take(size));
        // The limit stops a small block that claims to hold endless pixels.
        let mut pixels = ZlibDecoder::new(stored).take(MAX_BLOCK_BYTES as u64);
        match io::copy(&mut pixels, &mut io::sink()) {
            // Some writers leave out the end of a block, with its checksum.
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(()),
            Err(_) => Err(Error::new("its checksum does not match")),
            Ok(_) => Ok(()),
        }
    }
}

fn blocks(band: &RasterBand) -> usize {
    let ((width, height), (block_width, block_height)) = (band.size(), band.block_size());
    width.div_ceil(block_width) * height.div_ceil(block_height)
}
