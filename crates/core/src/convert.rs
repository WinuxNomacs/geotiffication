//! Making a new file from others: stored in another way, or with other pixels, bands or numbers.

use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::{fmt, ptr};

use gdal::raster::RasterBand;
use gdal::{Dataset, Metadata};

use crate::accuracy::{Accuracy, accuracy};
use crate::compute::{Computed, Marking};
use crate::crs::{Conversion, Crs};
use crate::cut::{Cut, Fill, Polygon, Shape};
use crate::description::{control_points, same_nodata};
use crate::engine::Setting;
use crate::error::{Error, Result};
use crate::gaps::{FARTHEST, FillGaps, Gaps};
use crate::job::{OnProgress, report};
use crate::new_file::NewFile;
use crate::numbers::Numbers;
use crate::parts::Parts;
use crate::placed::{Affine, Area};
use crate::raster::{BandInfo, Raster, Window, check_block_size, read_raw, value_bytes};
use crate::sheets::{Grid, Joining, Sheet, Target, arrange, cover};
use crate::smooth::check_smoothing;
use crate::style::Range;
use crate::translate::translate;

/// How to store the pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Compression {
    None,
    Lzw,
    #[default]
    Deflate,
    Zstd,
    /// For photographs, with one or three bands of 8 bits. Loses detail: the more, the lower the quality, from 1 to 100.
    Jpeg {
        quality: u8,
    },
    /// For heights and other fractions. No value changes by more than `tolerance`.
    Rounded {
        tolerance: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    /// Squares of pixels: quick to read any part of.
    #[default]
    Tiles,
    /// Rows of pixels, for programs that cannot read tiles.
    Strips,
    /// Tiles with overviews, in an order that suits reading over a network.
    CloudOptimized,
}

/// How a pixel of the result follows from those of the source, when they do not lie on each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resampling {
    /// The nearest one alone, which makes up no new values.
    Nearest,
    Bilinear,
    Cubic,
    /// The mean of all that it covers.
    Average,
    /// The value that most of those have that it covers.
    MostCommon,
}

impl Resampling {
    pub const ALL: [Resampling; 5] = [
        Resampling::Nearest,
        Resampling::Bilinear,
        Resampling::Cubic,
        Resampling::Average,
        Resampling::MostCommon,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Resampling::Nearest => "near",
            Resampling::Bilinear => "bilinear",
            Resampling::Cubic => "cubic",
            Resampling::Average => "average",
            Resampling::MostCommon => "mode",
        }
    }

    /// Whether it gives values that no pixel of the source has.
    fn mixes(self) -> bool {
        !matches!(self, Resampling::Nearest | Resampling::MostCommon)
    }
}

/// What to do with values that the new kind of number cannot hold.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Fit {
    /// Fail, and say how many there are.
    #[default]
    Refuse,
    /// Store the nearest value that fits.
    CutOff,
    /// Spread a range of values over all that the new kind can hold, from 0 on. Values outside it are cut off. Without a
    /// range, it goes from the lowest to the highest value. The file says how to get the old values back.
    Stretch(Option<Range>),
}

/// What the result is to be. What is not set stays as it is in the source.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ConvertOptions {
    /// The part to keep.
    pub cut: Option<Cut>,
    pub crs: Option<Crs>,
    /// The side of a pixel, in the units of the coordinate system of the result.
    pub pixel_size: Option<f64>,
    /// Without one: the nearest pixel for classes and palettes, the average when pixels become much larger, and bilinear
    /// otherwise.
    pub resampling: Option<Resampling>,
    /// Counted from 1, in the order they are to have. Empty for all. What an opacity band hides stays hidden without it.
    pub bands: Vec<usize>,
    /// Gives pixels without data a value from those around them, in the pixels of the result.
    pub fill_gaps: Option<FillGaps>,
    pub numbers: Option<Numbers>,
    pub fit: Fit,
    pub compression: Compression,
    pub layout: Layout,
    /// Whether an existing result may be replaced.
    pub overwrite: bool,
    /// Files that the options come from, such as the one with the polygons of `cut`. The result never replaces them.
    pub made_from: Vec<PathBuf>,
}

/// What a conversion will make, known before it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct Outlook {
    pub width: usize,
    pub height: usize,
    pub bands: usize,
    pub pixel_width: f64,
    pub pixel_height: f64,
    /// The size of the pixels before they are compressed.
    pub bytes: u64,
    /// How new pixels are found. `None` when they are those of the source.
    pub resampling: Option<Resampling>,
    /// How accurate the change of coordinate system is in the middle of the result. `None` without such a change.
    pub accuracy: Option<Accuracy>,
}

/// Makes GDAL report every fault that it finds in a JPEG file. Without it, some only show as wrong colours.
pub(crate) const STRICT_JPEG: &CStr = c"GDAL_ERROR_ON_LIBJPEG_WARNING";

/// The part of the work that is writing. The rest is checking the result.
const WRITING: f64 = 0.7;

/// From this many times the old size on, new pixels are averages.
const MUCH_LARGER: f64 = 1.5;

/// Pixels of real data hardly ever become this many times smaller.
const MOST_COMPRESSED: u64 = 100;

/// What [`convert`] would make with these options. Reads none or few of the pixels.
pub fn preview(source: &Raster, options: &ConvertOptions) -> Result<Outlook> {
    foretell(&[source], None, options)
}

/// What [`join`] would make with these options.
pub fn preview_joined(
    sources: &[Raster],
    joining: Joining,
    options: &ConvertOptions,
) -> Result<Outlook> {
    foretell(&several(sources)?, Some(joining), options)
}

fn foretell(
    sources: &[&Raster],
    joining: Option<Joining>,
    options: &ConvertOptions,
) -> Result<Outlook> {
    let plan = Plan::new(sources, joining, options)?;
    let new = (options.crs.as_ref()).or(match joining {
        Some(_) => sources[0].info().crs.as_ref(),
        None => None,
    });
    Ok(plan.foretell(sources, new))
}

impl Plan<'_> {
    /// The files that the result is made from.
    pub(crate) fn sources(&self) -> Vec<&Raster> {
        let Some(computed) = &self.computed else {
            return vec![self.source];
        };
        computed.sheets.iter().map(|sheet| sheet.source).collect()
    }

    /// Keeps only these pixels of its window.
    pub(crate) fn narrow(&mut self, part: Window) {
        self.window = Window {
            x: self.window.x + part.x,
            y: self.window.y + part.y,
            ..part
        };
        self.transform = self.transform.map(|grid| moved(grid, part));
        if let Some(computed) = &mut self.computed {
            (computed.window, computed.transform) = (self.window, self.transform);
        }
    }

    /// `crs` is that of the result, if a file could have another.
    pub(crate) fn foretell(&self, sources: &[&Raster], crs: Option<&Crs>) -> Outlook {
        let mut outlook = self.outlook();
        if let (Some(new), Some(transform)) = (crs, self.transform) {
            let middle = (outlook.width as f64 / 2.0, outlook.height as f64 / 2.0);
            let place = Affine(transform).apply(middle);
            outlook.accuracy = (sources.iter())
                .filter_map(|source| source.info().crs.as_ref())
                // Nothing is converted when they are the same.
                .filter(|own| !matches!(Conversion::between(own, new), Ok(None)))
                .filter_map(|own| accuracy(new, own, place).ok())
                // The least accurate of them. Not knowing is worse than any number.
                .max_by(|one, other| {
                    let metres = |it: &Accuracy| it.metres.unwrap_or(f64::INFINITY);
                    metres(one).total_cmp(&metres(other))
                });
        }
        outlook
    }
}

fn several(sources: &[Raster]) -> Result<Vec<&Raster>> {
    match sources.len() {
        0 | 1 => Err(Error::new("it takes two files or more")),
        _ => Ok(sources.iter().collect()),
    }
}

/// Writes a new file made from `source`, and checks it before it takes its name. Where the pixels are only stored in
/// another way, every one is compared with the source.
pub fn convert(
    source: &Raster,
    result: &Path,
    options: &ConvertOptions,
    on_progress: OnProgress,
) -> Result<()> {
    make(&[source], None, result, options, on_progress).map_err(|error| {
        let source = source.info().path.display();
        about_making(
            error,
            format_args!("cannot convert {source} to {}", result.display()),
        )
    })
}

/// Writes one new file made from several, and checks it before it takes its name. It has the coordinate system of the first
/// file and the pixels of the one with the finest ones, unless the options say otherwise.
pub fn join(
    sources: &[Raster],
    joining: Joining,
    result: &Path,
    options: &ConvertOptions,
    on_progress: OnProgress,
) -> Result<()> {
    (several(sources))
        .and_then(|sources| make(&sources, Some(joining), result, options, on_progress))
        .map_err(|error| {
            let doing = match joining {
                Joining::OnTop => "merge",
                Joining::AsBands => "stack",
            };
            about_making(
                error,
                format_args!("cannot {doing} the files into {}", result.display()),
            )
        })
}

pub(crate) fn about_making(error: Error, doing: fmt::Arguments) -> Error {
    if error.is_cancelled() {
        error
    } else {
        error.context(doing)
    }
}

fn make(
    sources: &[&Raster],
    joining: Option<Joining>,
    result: &Path,
    options: &ConvertOptions,
    on_progress: OnProgress,
) -> Result<()> {
    let files: Vec<&Path> = (sources.iter())
        .map(|source| source.info().path.as_path())
        .chain(options.made_from.iter().map(PathBuf::as_path))
        .collect();
    write_new(&files, result, options.overwrite, |new| {
        let mut plan = Plan::new(sources, joining, options)?;
        plan.check_room(new, options.compression)?;
        plan.write(new, options, on_progress)
    })
}

/// Makes a GeoTIFF file that takes its name only when `write` has succeeded. `sources` are never replaced.
pub(crate) fn write_new(
    sources: &[&Path],
    result: &Path,
    overwrite: bool,
    write: impl FnOnce(&NewFile) -> Result<()>,
) -> Result<()> {
    let new = begin_new(sources, result, overwrite)?;
    // Damage that a picture viewer passes over must not get into the result.
    let _damage = Setting::set(STRICT_JPEG, "YES");
    write(&new)?;
    new.finish()
}

/// A GeoTIFF file that has no name yet.
pub(crate) fn begin_new(sources: &[&Path], result: &Path, overwrite: bool) -> Result<NewFile> {
    let is_tiff = result.extension().is_some_and(|extension| {
        ["tif", "tiff"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    });
    if !is_tiff {
        return Err(Error::new("its name must end in .tif or .tiff"));
    }
    NewFile::create(result, sources, overwrite)
}

/// Fails when pixels that take this many bytes will not fit on the disk, however well they are compressed.
pub(crate) fn check_room(
    new: &NewFile,
    (width, height): (usize, usize),
    bytes: u64,
    compression: Compression,
) -> Result<()> {
    let least = match compression {
        Compression::None => bytes,
        _ => bytes / MOST_COMPRESSED,
    };
    match new.free_space() {
        Some(free) if least > free => Err(Error::new(format!(
            "the result would have {width} x {height} pixels, which is more than fits on the disk"
        ))),
        _ => Ok(()),
    }
}

pub(crate) fn check_pixel_size(size: Option<f64>) -> Result<()> {
    match size {
        Some(size) if !(size.is_finite() && size > 0.0) => {
            Err(Error::new("the size of a pixel must be more than 0"))
        }
        _ => Ok(()),
    }
}

/// Only the first image of a file is read, so the others would be lost without a word.
pub(crate) fn check_is_one_image(source: &Raster) -> Result<()> {
    let names = source
        .dataset()
        .metadata_domain("SUBDATASETS")
        .unwrap_or_default();
    let images = names
        .iter()
        .filter(|entry| entry.contains("_NAME="))
        .count();
    if images > 1 {
        return Err(Error::new(format!(
            "it holds {images} images, and only files with one can be converted"
        )));
    }
    Ok(())
}

/// How to get from the source to the result.
pub(crate) struct Plan<'a> {
    pub(crate) source: &'a Raster,
    /// Bands of the source, in the order of the result.
    pub(crate) picked: Vec<usize>,
    /// The pixels of the new grid that are kept, or of the source when it keeps its own.
    pub(crate) window: Window,
    /// Where the top left pixel of the window lies. `None` when the source has no position.
    pub(crate) transform: Option<[f64; 6]>,
    /// Of all bands together.
    pub(crate) pixel_bytes: usize,
    /// `None` when the pixels are only stored in another way.
    pub(crate) computed: Option<Computed<'a>>,
    pub(crate) resampling: Option<Resampling>,
    /// Between two values lies no meaning.
    pub(crate) has_classes: bool,
}

impl<'a> Plan<'a> {
    /// Without `joining` there is one source.
    pub(crate) fn new(
        sources: &[&'a Raster],
        joining: Option<Joining>,
        options: &ConvertOptions,
    ) -> Result<Self> {
        Plan::of(sources, joining, options, true)
    }

    /// `can_copy` says whether the file may be stored in another way without computing its pixels, where that is enough.
    pub(crate) fn of(
        sources: &[&'a Raster],
        joining: Option<Joining>,
        options: &ConvertOptions,
        can_copy: bool,
    ) -> Result<Self> {
        let source = sources[0];
        let info = source.info();
        for source in sources {
            let checked = check_is_one_image(source).and_then(|()| {
                let mut bands = source.info().bands.iter();
                bands.try_for_each(|band| check_block_size(band.block_size))
            });
            checked.map_err(|error| naming(error, source, joining))?;
        }
        let Choice {
            bands,
            names,
            opacity,
        } = Choice::of(sources, joining, options.numbers)?;
        let mut picked = picked(bands.len(), &options.bands)?;
        // A band that says how opaque pixels are belongs to the others, unless it is all that is asked for.
        let opacity = opacity.filter(|band| picked != [*band]);
        let colours: Vec<usize> = (picked.iter().copied())
            .filter(|band| Some(*band) != opacity)
            .collect();
        let band_info = |number: usize| {
            let (source, number) = bands[number - 1];
            &source.info().bands[number - 1]
        };
        let first = band_info(colours[0]);
        let has_classes =
            first.palette.is_some() || sources.iter().all(|source| source.seems_classified());

        // Where the pixels lie.
        let new_crs = match (&info.crs, &options.crs) {
            (Some(own), Some(new)) => Conversion::between(own, new)?.map(|_| new),
            (None, Some(_)) => {
                return Err(Error::new(
                    "the file has no coordinate system, so it cannot be converted to another",
                ));
            }
            _ => None,
        };
        let own_transform = source.transform();
        if new_crs.is_some() && own_transform.is_none() {
            return Err(Error::new(
                "the file does not say where it lies, so it cannot be converted to another coordinate system",
            ));
        }
        let transform = own_transform.unwrap_or(Affine::UNPLACED.0);
        let own_size = pixel_size(transform);
        check_pixel_size(options.pixel_size)?;
        let new_size = options.pixel_size.filter(|size| {
            let differs = |own: f64| (size - own).abs() > own * 1e-9;
            new_crs.is_some() || differs(own_size.0) || differs(own_size.1)
        });
        let is_resampled = new_crs.is_some() || new_size.is_some();
        let has_polygons =
            (options.cut.as_ref()).is_some_and(|cut| matches!(cut.shape, Shape::Polygons(_)));
        if let Some(FillGaps {
            distance,
            smoothing,
        }) = options.fill_gaps
        {
            if !(1..=FARTHEST).contains(&distance) {
                return Err(Error::new(format!(
                    "gaps can be filled from data that lies 1 to {FARTHEST} pixels away"
                )));
            }
            if let Some(radius) = smoothing {
                check_smoothing(radius, has_classes)?;
            }
        }

        // What they hold.
        let old_numbers = Numbers::named(&first.data_type);
        let new_numbers = (options.numbers).filter(|numbers| numbers.name() != first.data_type);
        let numbers = new_numbers.or(old_numbers);
        let has_palette = first.palette.is_some();
        check_storing(options, numbers, colours.len(), has_palette)?;
        let is_stretched = matches!(options.fit, Fit::Stretch(_));
        let is_jpeg = matches!(options.compression, Compression::Jpeg { .. });
        let keeps_opacity =
            opacity.is_some_and(|band| picked.contains(&band)) && new_numbers.is_none() && !is_jpeg;
        if !keeps_opacity {
            picked.clone_from(&colours);
        }
        let nodata = match joining {
            None => first.nodata,
            Some(_) => (sources.iter().flat_map(|source| &source.info().bands))
                .find_map(|band| band.nodata),
        };
        let is_copy = can_copy
            && joining.is_none()
            && !is_resampled
            && !has_polygons
            && options.fill_gaps.is_none()
            && new_numbers.is_none()
            && !is_stretched
            && (opacity.is_none() || keeps_opacity)
            && match options.compression {
                Compression::Jpeg { .. } => nodata.is_none(),
                // Rounding could turn the nodata value into another.
                Compression::Rounded { .. } => nodata.is_none_or(f64::is_nan),
                _ => true,
            };
        let pixel_bytes = match new_numbers {
            Some(numbers) => numbers.bytes() * picked.len(),
            None => (picked.iter())
                .map(|&number| {
                    let (source, number) = bands[number - 1];
                    Ok(value_bytes(&source.band(number)?))
                })
                .sum::<Result<usize>>()?,
        };

        if is_copy {
            let mut window = Window {
                x: 0,
                y: 0,
                width: info.width,
                height: info.height,
            };
            if let Some(cut) = &options.cut {
                let outlines =
                    cut.outlines(info.crs.as_ref(), own_size.0.min(own_size.1) / 10.0)?;
                window = touched(&outlines, transform, (info.width, info.height))?;
            }
            return Ok(Plan {
                source,
                picked,
                window,
                transform: own_transform.map(|transform| moved(transform, window)),
                pixel_bytes,
                computed: None,
                resampling: None,
                has_classes,
            });
        }

        for source in sources {
            check_can_be_computed(source).map_err(|error| naming(error, source, joining))?;
        }
        let Some(numbers) = numbers else {
            return Err(Error::new(format!(
                "its numbers are of the kind {}: choose another kind for the result",
                first.data_type
            )));
        };

        let mut sheets: Vec<Sheet> = (sources.iter().enumerate())
            .filter_map(|(index, &source)| {
                let own = match joining {
                    // The same colours of each, by their order.
                    None | Some(Joining::OnTop) => {
                        let all = source.colours();
                        let first: Vec<usize> = sources[0].colours();
                        let of_first = |number| first.iter().position(|&band| band == number);
                        (colours.iter())
                            .map(|&number| of_first(number).map_or(number, |index| all[index]))
                            .collect()
                    }
                    Some(Joining::AsBands) => (colours.iter())
                        .filter(|&&number| ptr::eq(bands[number - 1].0, source))
                        .map(|&number| bands[number - 1].1)
                        .collect::<Vec<_>>(),
                };
                let slots = match joining {
                    Some(Joining::AsBands) => (0..colours.len())
                        .filter(|&slot| ptr::eq(bands[colours[slot] - 1].0, source))
                        .collect(),
                    _ => (0..colours.len()).collect(),
                };
                let opacity = match index {
                    0 if joining != Some(Joining::AsBands) => opacity,
                    _ => source.hiding_band(),
                };
                (!own.is_empty()).then(|| Sheet {
                    has_classes,
                    ..Sheet::new(source, own, slots, opacity)
                })
            })
            .collect();
        let (mut grid, mut resampling) = (
            Grid {
                transform,
                size: (info.width, info.height),
            },
            None,
        );
        if joining.is_some() {
            let crs = new_crs.or(info.crs.as_ref());
            (grid, resampling) = arrange(
                &mut sheets,
                joining,
                crs,
                options.pixel_size,
                options.resampling,
                false,
            )?;
        } else if is_resampled {
            let sheet = &mut sheets[0];
            let warping = sheet.warping(new_crs);
            let method = choose_resampling(options.resampling, has_classes, first, || {
                warping.growth(new_size)
            })?;
            let target = new_size.map_or(Target::Natural, Target::Sized);
            let warped = warping.run(method, target)?;
            grid = warped.new_grid()?;
            sheet.place = grid.whole();
            sheet.warped = Some(warped);
            resampling = Some(method);
        }

        let hides = (sources.iter())
            .any(|source| source.info().has_mask || source.hiding_band().is_some())
            || opacity.is_some();
        let has_fractions = (sheets.iter()).any(Sheet::has_fractions);
        let places: Vec<Window> = sheets.iter().map(|sheet| sheet.place).collect();
        let is_covered = match joining {
            Some(Joining::AsBands) => places.iter().all(|place| *place == grid.whole()),
            _ => cover(&places, grid.size),
        };
        let can_have_gaps =
            hides || nodata.is_some() || has_fractions || resampling.is_some() || !is_covered;
        if options.fill_gaps.is_some() && !can_have_gaps {
            return Err(Error::new(
                "nothing says which of its pixels hold no data, so it has no gaps to fill",
            ));
        }
        let shows_parts = joining == Some(Joining::AsBands);
        let marking = if !can_have_gaps && !has_polygons {
            Marking::None
        } else if keeps_opacity {
            Marking::Opacity
        } else if is_jpeg || hides && !shows_parts {
            Marking::Mask
        } else if matches!(options.compression, Compression::Rounded { .. }) {
            Marking::Nodata(f64::NAN)
        } else if let Some(nodata) = nodata.filter(|&nodata| numbers.holds_nodata(nodata)) {
            Marking::Nodata(nodata)
        } else if !numbers.is_whole() {
            Marking::Nodata(f64::NAN)
        } else if shows_parts {
            // A mask hides a pixel of all bands, and here some can hold data where others do not.
            Marking::Nodata(numbers.spare())
        } else {
            Marking::Mask
        };
        // The value that says "no data" in one file can be a real one in another, such as a class with the number 0.
        let other_markings = nodata
            .filter(|&nodata| {
                joining.is_some() && !is_stretched && marking == Marking::Nodata(nodata)
            })
            .filter(|&nodata| {
                let mut bands = sheets.iter().flat_map(Sheet::bands);
                bands.any(|band| !same_nodata(band.nodata, Some(nodata)))
            })
            .map(|nodata| {
                if !numbers.is_whole() {
                    vec![Marking::Nodata(f64::NAN)]
                } else if colours.len() == 1 && !shows_parts {
                    vec![Marking::Mask]
                } else {
                    let (lowest, highest) = numbers.limits();
                    let spare = numbers.spare();
                    let other = if spare == lowest { highest } else { lowest };
                    let limits = [other, spare].into_iter().filter(|&it| it != nodata);
                    // In a photograph, every value is in use. A mask then shows a pixel that misses a value in one band only.
                    let mask = (!shows_parts).then_some(Marking::Mask);
                    mask.into_iter()
                        .chain(limits.map(Marking::Nodata))
                        .collect()
                }
            });

        let crs = new_crs.or(info.crs.as_ref());
        let (window, fill) = kept(options.cut.as_ref(), grid, crs)?;
        let transform = own_transform.map(|_| moved(grid.transform, window));
        let crs = match new_crs {
            Some(crs) => Some(crs.reference()?),
            None => source.dataset().spatial_ref().ok(),
        };
        Ok(Plan {
            source,
            window,
            transform,
            pixel_bytes,
            computed: Some(Computed {
                sheets,
                bands,
                names,
                crs,
                transform,
                grid: grid.size,
                window,
                picked: picked.clone(),
                colours,
                opacity,
                work: None,
                gaps: options.fill_gaps.map(|fill| Gaps {
                    reach: fill.distance,
                    mixes: !has_classes,
                    smoothing: fill.smoothing.unwrap_or(0),
                }),
                fill,
                numbers,
                fit: options.fit,
                marking,
                other_markings,
            }),
            picked,
            resampling,
            has_classes,
        })
    }

    fn outlook(&self) -> Outlook {
        let Window { width, height, .. } = self.window;
        let (pixel_width, pixel_height) = pixel_size(self.transform.unwrap_or(Affine::UNPLACED.0));
        Outlook {
            width,
            height,
            bands: self.picked.len(),
            pixel_width,
            pixel_height,
            bytes: (width as u64)
                .saturating_mul(height as u64)
                .saturating_mul(self.pixel_bytes as u64),
            resampling: self.resampling,
            accuracy: None,
        }
    }

    /// A tiny pixel size or a faraway coordinate system can ask for far more than a disk holds.
    pub(crate) fn check_room(&self, new: &NewFile, compression: Compression) -> Result<()> {
        // A copy does not grow.
        if self.computed.is_none() && compression != Compression::None {
            return Ok(());
        }
        let outlook = self.outlook();
        let size = (outlook.width, outlook.height);
        check_room(new, size, outlook.bytes, compression)
    }

    pub(crate) fn write(
        &mut self,
        new: &NewFile,
        options: &ConvertOptions,
        on_progress: OnProgress,
    ) -> Result<()> {
        // So that the result is one file.
        let _mask = Setting::set(c"GDAL_TIFF_INTERNAL_MASK", "YES");
        let store = Store {
            compression: options.compression,
            layout: options.layout,
            has_classes: self.has_classes,
        };
        let Some(computed) = &mut self.computed else {
            return self.copy(new.path(), store, on_progress);
        };
        // Rounded values are compared with those they come from, which only a copy can do: computed ones are only read.
        let is_rounded = matches!(options.compression, Compression::Rounded { .. });
        if options.layout != Layout::CloudOptimized && !is_rounded {
            let predictor = match computed.numbers.is_whole() {
                true => Predictor::Whole,
                false => Predictor::Real,
            };
            let settings = store.settings(predictor, self.picked.len());
            computed.write(new.path(), &settings, &mut |done| {
                on_progress(done * WRITING)
            })?;
            return computed.check(new.path(), &mut |done| {
                on_progress(WRITING + done * (1.0 - WRITING))
            });
        }

        // The order of a cloud-optimized file is known only when all pixels are, and rounded ones are compared with these.
        let path = self.write_aside(new, &mut |done| on_progress(done * 0.5))?;
        let pixels = Raster::open(&path)?;
        let half = &mut |done| on_progress(0.5 + done * 0.5);
        store_again(&pixels, new, options, self.has_classes, half)
    }

    /// Writes the pixels to a file that lies beside the new one only as long as that is being written.
    pub(crate) fn write_aside(
        &mut self,
        new: &NewFile,
        on_progress: OnProgress,
    ) -> Result<PathBuf> {
        let _mask = Setting::set(c"GDAL_TIFF_INTERNAL_MASK", "YES");
        let computed = (self.computed.as_mut()).expect("a file that is only copied needs none");
        let path = new.path().with_file_name("geotiffy-pixels");
        let quick = Store {
            compression: Compression::Zstd,
            layout: Layout::Tiles,
            has_classes: self.has_classes,
        };
        let predictor = match computed.numbers.is_whole() {
            true => Predictor::Whole,
            false => Predictor::Real,
        };
        let mut settings = quick.settings(predictor, self.picked.len());
        settings.push("ZSTD_LEVEL=1".into());
        computed.write(&path, &settings, on_progress)?;
        Ok(path)
    }

    /// Stores the pixels in another way, without changing them.
    fn copy(&self, result: &Path, store: Store, on_progress: OnProgress) -> Result<()> {
        let info = self.source.info();
        let mut arguments = store.arguments(predictor(self.source), self.picked.len());
        let Window {
            x,
            y,
            width,
            height,
        } = self.window;
        let is_whole = (width, height) == (info.width, info.height);
        let has_all = self.picked.iter().copied().eq(1..=info.bands.len());
        if !is_whole {
            arguments.push("-srcwin".into());
            arguments.extend([x, y, width, height].map(|number| number.to_string()));
        }
        if !has_all {
            for band in &self.picked {
                arguments.extend(["-b".to_owned(), band.to_string()]);
            }
        }
        if is_whole
            && has_all
            && store.layout != Layout::CloudOptimized
            && info.bands.iter().any(|band| band.overviews > 0)
        {
            arguments.extend(["-co", "COPY_SRC_OVERVIEWS=YES"].map(String::from));
        }
        translate(self.source.dataset(), result, &arguments, &mut |done| {
            on_progress(done * WRITING)
        })?;
        let copy =
            Raster::open(result).map_err(|error| error.context("the copy cannot be read back"))?;
        self.compare(&copy, store.compression, &mut |done| {
            on_progress(WRITING + done * (1.0 - WRITING))
        })
    }

    /// Fails unless the copy means the same as the source and holds the same pixels.
    fn compare(
        &self,
        copy: &Raster,
        compression: Compression,
        on_progress: OnProgress,
    ) -> Result<()> {
        let source = self.source;
        let (old, new) = (source.info(), copy.info());
        let differs = |what: &str| Err(Error::new(format!("the copy differs in its {what}")));
        let Window { width, height, .. } = self.window;
        if (width, height, self.picked.len()) != (new.width, new.height, new.bands.len()) {
            return differs("size");
        }
        if source.dataset().spatial_ref().ok() != copy.dataset().spatial_ref().ok() {
            return differs("coordinate system");
        }
        if !same_place(self.transform, copy.dataset()) {
            return differs("position");
        }
        let opacity = (old.opacity_band)
            .and_then(|band| self.picked.iter().position(|&picked| picked == band))
            .map(|index| index + 1);
        // On its own, a band of opacity is like any other.
        let is_alone = opacity.is_some() && self.picked.len() == 1;
        if opacity != new.opacity_band && !is_alone || old.has_mask != new.has_mask {
            return differs("transparency");
        }
        for (&number, new) in self.picked.iter().zip(&new.bands) {
            let old = &old.bands[number - 1];
            if old.data_type != new.data_type {
                return differs("type of numbers");
            }
            if old.nodata.map(f64::to_bits) != new.nodata.map(f64::to_bits) {
                return differs("nodata value");
            }
        }

        if matches!(compression, Compression::Jpeg { .. }) {
            return check_blocks(copy, on_progress);
        }
        let tolerance = match compression {
            Compression::Rounded { tolerance } => Some(tolerance),
            _ => None,
        };
        let parts = |number: usize| {
            let block = new.bands[number - 1].block_size;
            Parts::of(new.width, new.height, block)
        };
        let layers = new.bands.len() + usize::from(new.has_mask);
        let all: usize = (1..=layers)
            .map(|layer| parts(layer.min(new.bands.len())).count())
            .sum();
        let mut done = 0;
        for layer in 1..=layers {
            let is_mask = layer > new.bands.len();
            let number = if is_mask { 1 } else { layer };
            let old_band = source.band(self.picked[number - 1])?;
            let new_band = copy.band(number)?;
            let (old_mask, new_mask);
            let (old_band, new_band) = if is_mask {
                (old_mask, new_mask) = (old_band.open_mask_band()?, new_band.open_mask_band()?);
                (&old_mask, &new_mask)
            } else {
                (&old_band, &new_band)
            };
            let comparison = Comparison {
                source: old_band,
                copy: new_band,
                from: (self.window.x, self.window.y),
                tolerance: tolerance.filter(|_| !is_mask),
            };
            comparison.run(&parts(number), &mut || {
                report(on_progress, done, all)?;
                done += 1;
                Ok(())
            })?;
        }
        report(on_progress, 1, 1)
    }
}

/// Gives pixels that are complete to the new file, stored as the options say.
pub(crate) fn store_again(
    pixels: &Raster,
    new: &NewFile,
    options: &ConvertOptions,
    has_classes: bool,
    on_progress: OnProgress,
) -> Result<()> {
    let _mask = Setting::set(c"GDAL_TIFF_INTERNAL_MASK", "YES");
    let as_they_are = ConvertOptions {
        compression: options.compression,
        layout: options.layout,
        ..Default::default()
    };
    let store = Store {
        compression: options.compression,
        layout: options.layout,
        has_classes,
    };
    Plan::new(&[pixels], None, &as_they_are)?.copy(new.path(), store, on_progress)
}

/// Reads every block of a new file, for when nothing says what its pixels should be.
pub(crate) fn check_blocks(new: &Raster, on_progress: OnProgress) -> Result<()> {
    match new.check(on_progress)?.damage.first() {
        Some(damage) => Err(Error::new(format!(
            "the new file cannot be read back: {}",
            damage.message
        ))),
        None => Ok(()),
    }
}

/// The bands that are asked for, or all.
fn picked(bands: usize, asked: &[usize]) -> Result<Vec<usize>> {
    if bands == 0 {
        return Err(Error::new("it holds no bands"));
    }
    if asked.is_empty() {
        return Ok((1..=bands).collect());
    }
    for (index, &band) in asked.iter().enumerate() {
        if band == 0 || band > bands {
            return Err(Error::new(format!("there is no band {band}")));
        }
        if asked[..index].contains(&band) {
            return Err(Error::new(format!("band {band} is named twice")));
        }
    }
    Ok(asked.to_vec())
}

/// Whether values of this kind can be stored as the options say.
pub(crate) fn check_storing(
    options: &ConvertOptions,
    numbers: Option<Numbers>,
    colours: usize,
    has_palette: bool,
) -> Result<()> {
    if matches!(options.fit, Fit::Stretch(_)) && numbers.is_some_and(|numbers| !numbers.is_whole())
    {
        return Err(Error::new(
            "values can only be stretched over a kind of whole number",
        ));
    }
    let problem = match options.compression {
        Compression::Jpeg { quality } => {
            if !(1..=100).contains(&quality) {
                "the quality of JPEG goes from 1 to 100"
            } else if numbers != Some(Numbers::UInt8) {
                "JPEG holds whole numbers of 8 bits: choose that kind of number too, or another compression"
            } else if ![1, 3].contains(&colours) {
                "JPEG holds one or three bands: choose some of them, or another compression"
            } else if has_palette {
                "JPEG would mix the values of the palette: choose another compression"
            } else {
                return Ok(());
            }
        }
        Compression::Rounded { tolerance } => {
            if !(tolerance.is_finite() && tolerance > 0.0) {
                "the largest change by rounding must be more than 0"
            } else if !matches!(numbers, Some(Numbers::Float32 | Numbers::Float64)) {
                "only fractions can be rounded: choose the numbers Float32 or Float64 too, or another compression"
            } else {
                return Ok(());
            }
        }
        _ => return Ok(()),
    };
    Err(Error::new(problem))
}

/// The bands that a result can have.
struct Choice<'a> {
    /// Each with the file it is from.
    bands: Vec<(&'a Raster, usize)>,
    /// What to call them, when several files become bands.
    names: Vec<String>,
    /// The one that says how opaque pixels are, counted from 1.
    opacity: Option<usize>,
}

impl<'a> Choice<'a> {
    /// Fails when the files do not fit together.
    fn of(
        sources: &[&'a Raster],
        joining: Option<Joining>,
        numbers: Option<Numbers>,
    ) -> Result<Self> {
        let source = sources[0];
        let first = &source.info().bands;
        if joining != Some(Joining::AsBands) {
            for other in &sources[1..] {
                check_is_alike(source, other)
                    .map_err(|error| error.context(other.info().path.display()))?;
            }
        }
        let mut choice = Choice {
            bands: (1..=first.len()).map(|number| (source, number)).collect(),
            names: Vec::new(),
            opacity: source.info().opacity_band,
        };
        if joining == Some(Joining::AsBands) {
            choice.bands.clear();
            choice.opacity = None;
            for &source in sources {
                let colours = source.colours();
                let file = source.info().path.file_stem().unwrap_or_default();
                for &number in &colours {
                    let file = file.to_string_lossy();
                    choice.names.push(match colours.len() {
                        1 => file.into_owned(),
                        _ => format!("{file} {number}"),
                    });
                    choice.bands.push((source, number));
                }
            }
        }
        if let (Some(_), None, Some(first)) = (joining, numbers, first.first()) {
            for source in &sources[1..] {
                let mut bands = source.info().bands.iter();
                if let Some(band) = bands.find(|band| band.data_type != first.data_type) {
                    return Err(Error::new(format!(
                        "{}: its numbers are {}, and those of the first file {}. Choose the kind of number of the result",
                        source.info().path.display(),
                        band.data_type,
                        first.data_type
                    )));
                }
            }
        }
        Ok(choice)
    }
}

/// Whether the values of one file can lie over those of another.
fn check_is_alike(first: &Raster, other: &Raster) -> Result<()> {
    let (own, others) = (first.colours(), other.colours());
    if own.len() != others.len() {
        return Err(Error::new(format!(
            "it has {} bands, and the first file {}",
            others.len(),
            own.len()
        )));
    }
    for (&own, &others) in own.iter().zip(&others) {
        let bands = (
            &first.info().bands[own - 1],
            &other.info().bands[others - 1],
        );
        if bands.0.palette != bands.1.palette {
            return Err(Error::new(
                "it has other colours for its values than the first file",
            ));
        }
        if meaning(&first.band(own)?) != meaning(&other.band(others)?) {
            return Err(Error::new(
                "the meaning of its values differs from the first file: it has another scale, offset or unit",
            ));
        }
    }
    Ok(())
}

/// What a band says about its values: the factor, what to add, and the unit.
fn meaning(band: &RasterBand) -> (f64, f64, String) {
    (
        band.scale().unwrap_or(1.0),
        band.offset().unwrap_or(0.0),
        band.unit(),
    )
}

/// Only a copy keeps everything that these files hold.
pub(crate) fn check_can_be_computed(source: &Raster) -> Result<()> {
    if source.info().bands.iter().any(BandInfo::is_complex) {
        return Err(Error::new(
            "it holds complex numbers, which can only be copied as they are",
        ));
    }
    if control_points(source) > 0 {
        return Err(Error::new(
            "control points say where it lies, and only a copy with the same pixels keeps them",
        ));
    }
    Ok(())
}

/// Says which of several files an error is about.
fn naming(error: Error, source: &Raster, joining: Option<Joining>) -> Error {
    match joining {
        Some(_) => error.context(source.info().path.display()),
        None => error,
    }
}

/// `growth` is how many times as large as before the sides of pixels become.
pub(crate) fn choose_resampling(
    wanted: Option<Resampling>,
    has_classes: bool,
    band: &BandInfo,
    growth: impl FnOnce() -> Result<f64>,
) -> Result<Resampling> {
    match wanted {
        Some(method) if method.mixes() && band.palette.is_some() => Err(Error::new(
            "the values of a palette cannot be mixed: take the nearest or the most common one",
        )),
        Some(method) => Ok(method),
        None if has_classes => Ok(Resampling::Nearest),
        None if growth()? >= MUCH_LARGER => Ok(Resampling::Average),
        None => Ok(Resampling::Bilinear),
    }
}

/// The pixels of a grid that are kept, and what is kept in them if that is not all. `crs` is that of the grid.
pub(crate) fn kept(
    cut: Option<&Cut>,
    grid: Grid,
    crs: Option<&Crs>,
) -> Result<(Window, Option<Fill>)> {
    let Some(cut) = cut else {
        return Ok((grid.whole(), None));
    };
    let (width, height) = pixel_size(grid.transform);
    let outlines = cut.outlines(crs, width.min(height) / 10.0)?;
    let window = touched(&outlines, grid.transform, grid.size)?;
    let fill = matches!(cut.shape, Shape::Polygons(_)).then(|| {
        let to_pixels = Affine(grid.transform)
            .inverse()
            .expect("the grid has pixels");
        Fill::new(&outlines, |corner| to_pixels.apply(corner))
    });
    Ok((window, fill))
}

/// The pixels of a grid that the outlines touch.
pub(crate) fn touched(
    outlines: &[Polygon],
    grid: [f64; 6],
    (width, height): (usize, usize),
) -> Result<Window> {
    /// An edge between two pixels is rarely exact.
    const NEARLY: f64 = 1e-4;
    let outside = || Error::new("the area to keep lies outside the file");
    let to_pixels = Affine(grid).inverse().ok_or_else(outside)?;
    let corners = outlines.iter().flatten().flatten();
    let seen = Area::around(corners.map(|&corner| to_pixels.apply(corner))).ok_or_else(outside)?;
    let along = |from: f64, to: f64, whole: usize| {
        let start = (from + NEARLY).floor().clamp(0.0, whole as f64) as usize;
        let end = (to - NEARLY).ceil().clamp(0.0, whole as f64) as usize;
        (end > start).then(|| (start, end - start))
    };
    let (x, width) = along(seen.west, seen.east, width).ok_or_else(outside)?;
    let (y, height) = along(seen.south, seen.north, height).ok_or_else(outside)?;
    Ok(Window {
        x,
        y,
        width,
        height,
    })
}

/// The grid with its top left corner at that of the window.
pub(crate) fn moved(grid: [f64; 6], window: Window) -> [f64; 6] {
    let corner = Affine(grid).apply((window.x as f64, window.y as f64));
    [corner.0, grid[1], grid[2], corner.1, grid[4], grid[5]]
}

pub(crate) fn pixel_size(grid: [f64; 6]) -> (f64, f64) {
    (grid[1].hypot(grid[4]), grid[2].hypot(grid[5]))
}

/// How to write the file.
#[derive(Clone, Copy)]
struct Store {
    compression: Compression,
    layout: Layout,
    has_classes: bool,
}

impl Store {
    /// For `translate`.
    fn arguments(self, predictor: Predictor, bands: usize) -> Vec<String> {
        let format = match self.layout {
            Layout::CloudOptimized => "COG",
            _ => "GTiff",
        };
        let mut arguments = vec!["-of".to_owned(), format.to_owned()];
        for setting in self.settings(predictor, bands) {
            arguments.extend(["-co".to_owned(), setting]);
        }
        arguments
    }

    /// GDAL's creation options.
    fn settings(self, predictor: Predictor, bands: usize) -> Vec<String> {
        let cloud_optimized = self.layout == Layout::CloudOptimized;
        let compression = match self.compression {
            Compression::None => "NONE",
            Compression::Lzw => "LZW",
            Compression::Deflate => "DEFLATE",
            Compression::Zstd => "ZSTD",
            Compression::Jpeg { .. } => "JPEG",
            Compression::Rounded { .. } => "LERC_DEFLATE",
        };
        let mut settings = vec![
            format!("COMPRESS={compression}"),
            "NUM_THREADS=ALL_CPUS".into(),
            // More than 4 GB needs a newer kind of TIFF, and the compressed size is not known in advance.
            "BIGTIFF=IF_SAFER".into(),
        ];
        match self.compression {
            Compression::None => {}
            // Storing differences between neighbours makes the file much smaller.
            Compression::Lzw | Compression::Deflate | Compression::Zstd => {
                settings.push(format!(
                    "PREDICTOR={}",
                    match (predictor, cloud_optimized) {
                        (Predictor::None, false) => "1",
                        (Predictor::None, true) => "NO",
                        (Predictor::Whole, false) => "2",
                        (Predictor::Whole, true) => "STANDARD",
                        (Predictor::Real, false) => "3",
                        (Predictor::Real, true) => "FLOATING_POINT",
                    }
                ));
            }
            Compression::Jpeg { quality } if cloud_optimized => {
                settings.push(format!("QUALITY={quality}"));
            }
            Compression::Jpeg { quality } => {
                settings.push(format!("JPEG_QUALITY={quality}"));
                if bands == 3 {
                    settings.push("PHOTOMETRIC=YCBCR".into());
                }
            }
            Compression::Rounded { tolerance } => {
                settings.push(format!("MAX_Z_ERROR={tolerance}"));
            }
        }
        match self.layout {
            Layout::Tiles => settings.push("TILED=YES".into()),
            Layout::Strips => {}
            Layout::CloudOptimized => {
                let method = if self.has_classes {
                    "NEAREST"
                } else {
                    "AVERAGE"
                };
                settings.push(format!("OVERVIEW_RESAMPLING={method}"));
            }
        }
        settings
    }
}

/// How TIFF stores the difference between neighbours.
pub(crate) enum Predictor {
    None,
    Whole,
    Real,
}

/// None where TIFF does not allow the others: complex numbers, and whole numbers of an odd size.
pub(crate) fn predictor(source: &Raster) -> Predictor {
    let bands = 1..=source.info().bands.len();
    let odd_size = bands.clone().any(|number| {
        source
            .band(number)
            .is_ok_and(|band| band.metadata_item("NBITS", "IMAGE_STRUCTURE").is_some())
    });
    let types = || source.info().bands.iter();
    if odd_size || types().any(|band| band.is_complex()) {
        Predictor::None
    } else if types().any(|band| band.data_type.starts_with("Float")) {
        Predictor::Real
    } else {
        Predictor::Whole
    }
}

/// Two bands that should hold the same.
struct Comparison<'a> {
    source: &'a RasterBand<'a>,
    copy: &'a RasterBand<'a>,
    /// The pixel of the source that is the first one of the copy.
    from: (usize, usize),
    /// How far values may lie apart. Without one, they are the same bytes.
    tolerance: Option<f64>,
}

impl Comparison<'_> {
    fn run(&self, parts: &Parts, before_each: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        let (mut old, mut new) = (Vec::new(), Vec::new());
        let unreadable = |error: Error| error.context("the copy cannot be read back");
        for window in parts.windows() {
            before_each()?;
            let from = Window {
                x: window.x + self.from.0,
                y: window.y + self.from.1,
                ..window
            };
            let is_same = match self.tolerance {
                None => {
                    read_raw(self.source, from, &mut old)?;
                    read_raw(self.copy, window, &mut new).map_err(unreadable)?;
                    old == new
                }
                Some(tolerance) => {
                    let old = read_values(self.source, from)?;
                    let new = read_values(self.copy, window).map_err(unreadable)?;
                    old.iter().zip(&new).all(|(&old, &new)| {
                        // The last digit of a number of 32 bits is not exact either.
                        let most = tolerance * 1.0001 + old.abs() * f64::from(f32::EPSILON);
                        old == new || old.is_nan() && new.is_nan() || (old - new).abs() <= most
                    })
                }
            };
            if !is_same {
                return Err(Error::new(format!(
                    "the copy differs in its pixels, in the {} x {} from {}, {}",
                    window.width, window.height, window.x, window.y
                )));
            }
        }
        Ok(())
    }
}

fn read_values(band: &RasterBand, window: Window) -> Result<Vec<f64>> {
    let size = (window.width, window.height);
    let corner = (window.x as isize, window.y as isize);
    Ok(band
        .read_as::<f64>(corner, size, size, None)?
        .into_shape_and_vec()
        .1)
}

/// Within a millionth of a pixel: the file may hold the position in another form.
pub(crate) fn same_place(expected: Option<[f64; 6]>, copy: &Dataset) -> bool {
    match (expected, copy.geo_transform()) {
        (Some(old), Ok(new)) => {
            let pixel = old[1].abs() + old[2].abs() + old[4].abs() + old[5].abs();
            old.iter()
                .zip(&new)
                .all(|(old, new)| (old - new).abs() <= pixel * 1e-6)
        }
        (old, new) => old.is_none() && new.is_err(),
    }
}
