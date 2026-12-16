use std::error::Error;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use clap::error::ErrorKind;
use clap::{Args, CommandFactory as _, ValueEnum};
use geotiffy_core::{
    Area, Compression, ConvertOptions, Crs, Cut, FillGaps, Fit, Joining, Layout, Numbers, Outlook,
    Range, Raster, Resampling, Shape, convert, join, preview, preview_joined,
};

use crate::output::note;
use crate::progress::Progress;

#[derive(Args)]
pub struct Arguments {
    /// The file to convert. It is only read
    source: PathBuf,
    /// The file to write, ending in .tif or .tiff
    result: PathBuf,
    #[command(flatten)]
    bands: Bands,
    #[command(flatten)]
    changes: Changes,
}

/// Several files that become one.
#[derive(Args)]
pub struct Joined {
    /// The files, two or more. They are only read
    #[arg(required = true, num_args = 2..)]
    sources: Vec<PathBuf>,
    /// The file to write, ending in .tif or .tiff
    result: PathBuf,
    #[command(flatten)]
    bands: Bands,
    #[command(flatten)]
    changes: Changes,
}

#[derive(Args)]
pub struct Filled {
    /// The file with gaps. It is only read
    source: PathBuf,
    /// The file to write, ending in .tif or .tiff
    result: PathBuf,
    /// How far data may lie from a gap, in pixels of the result
    #[arg(long, value_name = "PIXELS", default_value_t = geotiffy_core::USUAL_REACH)]
    distance: usize,
    /// Smooth what is filled, and nothing else: each filled pixel gets the mean of those at most this many pixels away, from 1 to
    /// 50, the nearer counting more. It evens out the seams in large gaps
    #[arg(long, value_name = "PIXELS")]
    smooth: Option<usize>,
    #[command(flatten)]
    bands: Bands,
    #[command(flatten)]
    changes: Changes,
}

#[derive(Args)]
struct Bands {
    /// The bands to keep, counted from 1, in their new order
    #[arg(long, value_name = "3,2,1", value_delimiter = ',')]
    bands: Vec<usize>,
}

/// Where the pixels of the result lie.
#[derive(Args)]
pub struct Place {
    /// Keep only this area: west, south, east and north, in the coordinate system of the file
    #[arg(
        long,
        value_name = "W,S,E,N",
        allow_hyphen_values = true,
        conflicts_with = "polygons"
    )]
    area: Option<Numeric<4>>,
    /// The EPSG code of the coordinate system that the area is given in, if it is another than that of the file
    #[arg(
        long,
        value_name = "EPSG",
        value_parser = epsg,
        requires = "area",
        conflicts_with = "polygons"
    )]
    area_crs: Option<u32>,
    /// Keep only what lies inside the polygons of this GeoJSON file or Shapefile
    #[arg(long, value_name = "FILE")]
    polygons: Option<PathBuf>,
    /// The EPSG code of the coordinate system to convert to
    #[arg(long, value_name = "EPSG", value_parser = epsg)]
    crs: Option<u32>,
    /// The side of a pixel, in units of the coordinate system of the result
    #[arg(long, value_name = "SIZE")]
    pixel_size: Option<f64>,
    /// How to find new pixels. By default nearest for classes and palettes, average when pixels become much larger, and
    /// bilinear otherwise
    #[arg(long, value_enum)]
    resampling: Option<Resample>,
}

/// What the result is to be, for all commands that make a raster.
#[derive(Args)]
pub struct Changes {
    #[command(flatten)]
    place: Place,
    /// The kind of number to store
    #[arg(long, value_enum)]
    numbers: Option<Kind>,
    /// What to do with values that the kind of number cannot hold
    #[arg(long, value_enum, default_value_t = Fitting::Refuse)]
    fit: Fitting,
    /// The values to stretch. By default from the lowest to the highest
    #[arg(long, value_name = "LOW,HIGH", allow_hyphen_values = true)]
    range: Option<Numeric<2>>,
    /// How to store the pixels. Only jpeg and lerc change them
    #[arg(long, value_enum, default_value_t = Compress::Deflate)]
    compression: Compress,
    /// For jpeg, from 1 to 100: the lower, the smaller the file and the more detail is lost. 90 by default
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..=100))]
    quality: Option<u8>,
    /// For lerc: no value changes by more than this
    #[arg(long, value_name = "CHANGE")]
    tolerance: Option<f64>,
    #[arg(long, value_enum, default_value_t = Arrange::Tiles)]
    layout: Arrange,
    /// Replace the result if it exists
    #[arg(long)]
    overwrite: bool,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Compress {
    None,
    Lzw,
    /// Small files that every program reads
    Deflate,
    /// Like deflate but quicker. Older programs cannot read it
    Zstd,
    /// For photographs: much smaller, but loses detail
    Jpeg,
    /// For heights and other fractions: rounds them, within --tolerance
    Lerc,
}

#[derive(Clone, Copy, ValueEnum)]
enum Arrange {
    /// Squares of pixels: quick to show any part of
    Tiles,
    /// Rows of pixels, for programs that cannot read tiles
    Strips,
    /// A cloud-optimized GeoTIFF: tiles with overviews, for reading over a network
    Cog,
}

#[derive(Clone, Copy, ValueEnum)]
enum Resample {
    /// The nearest pixel alone, which makes up no new values
    Nearest,
    Bilinear,
    Cubic,
    /// The mean of all pixels that the new one covers
    Average,
    /// The most common value of those pixels
    MostCommon,
}

#[derive(Clone, Copy, ValueEnum)]
enum Kind {
    Uint8,
    Uint16,
    Int16,
    Uint32,
    Int32,
    Float32,
    Float64,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Fitting {
    /// Fail, and say how many there are
    Refuse,
    /// Store the nearest value that fits
    CutOff,
    /// Spread the values over all that the kind of number holds. The file says how to get the old ones back
    Stretch,
}

/// Numbers with commas between them.
#[derive(Clone, Copy)]
pub struct Numeric<const COUNT: usize>(pub [f64; COUNT]);

impl<const COUNT: usize> FromStr for Numeric<COUNT> {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let numbers: Result<Vec<f64>, _> =
            text.split(',').map(|part| part.trim().parse()).collect();
        (numbers.ok())
            .and_then(|numbers| numbers.try_into().ok())
            .filter(|numbers: &[f64; COUNT]| numbers.iter().all(|number| number.is_finite()))
            .map(Numeric)
            .ok_or_else(|| format!("it takes {COUNT} numbers with commas between them"))
    }
}

pub fn epsg(text: &str) -> Result<u32, String> {
    let code = text.strip_prefix("EPSG:").unwrap_or(text);
    code.parse()
        .map_err(|_| "a code is a number, such as 25832".to_owned())
}

/// Options that make no sense together. Ends the program as `clap` does.
pub fn wrong(message: &str) -> ! {
    crate::Arguments::command()
        .error(ErrorKind::ArgumentConflict, message)
        .exit()
}

impl Changes {
    fn compression(&self) -> Compression {
        if self.quality.is_some() && self.compression != Compress::Jpeg {
            wrong("--quality is for --compression jpeg");
        }
        if self.tolerance.is_some() && self.compression != Compress::Lerc {
            wrong("--tolerance is for --compression lerc");
        }
        match self.compression {
            Compress::None => Compression::None,
            Compress::Lzw => Compression::Lzw,
            Compress::Deflate => Compression::Deflate,
            Compress::Zstd => Compression::Zstd,
            Compress::Jpeg => Compression::Jpeg {
                quality: self.quality.unwrap_or(90),
            },
            Compress::Lerc => match self.tolerance {
                Some(tolerance) => Compression::Rounded { tolerance },
                None => wrong("--compression lerc needs --tolerance: how much a value may change"),
            },
        }
    }

    fn fit(&self) -> Fit {
        if self.range.is_some() && self.fit != Fitting::Stretch {
            wrong("--range is for --fit stretch");
        }
        match self.fit {
            Fitting::Refuse => Fit::Refuse,
            Fitting::CutOff => Fit::CutOff,
            Fitting::Stretch => Fit::Stretch(self.range.map(|Numeric([low, high])| {
                Range::new(low, high)
                    .unwrap_or_else(|| wrong("the first number of --range is the lower one"))
            })),
        }
    }

    pub fn options(&self) -> Result<ConvertOptions, Box<dyn Error>> {
        let (compression, fit) = (self.compression(), self.fit());
        Ok(ConvertOptions {
            numbers: self.numbers.map(|numbers| match numbers {
                Kind::Uint8 => Numbers::UInt8,
                Kind::Uint16 => Numbers::UInt16,
                Kind::Int16 => Numbers::Int16,
                Kind::Uint32 => Numbers::UInt32,
                Kind::Int32 => Numbers::Int32,
                Kind::Float32 => Numbers::Float32,
                Kind::Float64 => Numbers::Float64,
            }),
            fit,
            compression,
            layout: match self.layout {
                Arrange::Tiles => Layout::Tiles,
                Arrange::Strips => Layout::Strips,
                Arrange::Cog => Layout::CloudOptimized,
            },
            overwrite: self.overwrite,
            ..self.place.options()?
        })
    }
}

impl Place {
    fn cut(&self) -> geotiffy_core::Result<Option<Cut>> {
        if let Some(file) = &self.polygons {
            return Cut::load(file).map(Some);
        }
        let Some(Numeric([west, south, east, north])) = self.area else {
            return Ok(None);
        };
        Ok(Some(Cut {
            shape: Shape::Area(Area {
                west,
                south,
                east,
                north,
            }),
            crs: self.area_crs.map(Crs::from_epsg).transpose()?,
        }))
    }

    /// Nothing in them is about how the result is stored.
    pub fn options(&self) -> Result<ConvertOptions, Box<dyn Error>> {
        Ok(ConvertOptions {
            cut: self.cut()?,
            crs: self.crs.map(Crs::from_epsg).transpose()?,
            made_from: self.polygons.iter().cloned().collect(),
            pixel_size: self.pixel_size,
            resampling: self.resampling.map(|resampling| match resampling {
                Resample::Nearest => Resampling::Nearest,
                Resample::Bilinear => Resampling::Bilinear,
                Resample::Cubic => Resampling::Cubic,
                Resample::Average => Resampling::Average,
                Resample::MostCommon => Resampling::MostCommon,
            }),
            ..Default::default()
        })
    }
}

pub fn run(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let options = ConvertOptions {
        bands: arguments.bands.bands.clone(),
        ..arguments.changes.options()?
    };
    make(&arguments.source, &arguments.result, &options, "Converting")
}

pub fn fill(arguments: &Filled) -> Result<(), Box<dyn Error>> {
    let options = ConvertOptions {
        fill_gaps: Some(FillGaps {
            distance: arguments.distance,
            smoothing: arguments.smooth,
        }),
        bands: arguments.bands.bands.clone(),
        ..arguments.changes.options()?
    };
    make(&arguments.source, &arguments.result, &options, "Filling")
}

fn make(
    source: &Path,
    result: &Path,
    options: &ConvertOptions,
    doing: &'static str,
) -> Result<(), Box<dyn Error>> {
    let source = Raster::open(source)?;
    let mut progress = Progress::new(doing);
    convert(&source, result, options, &mut |done| progress.update(done))?;
    drop(progress);
    if options.crs.is_some() {
        warn_about(preview(&source, options));
    }
    Ok(())
}

pub fn join_files(arguments: &Joined, joining: Joining) -> Result<(), Box<dyn Error>> {
    let options = ConvertOptions {
        bands: arguments.bands.bands.clone(),
        ..arguments.changes.options()?
    };
    let sources = (arguments.sources.iter())
        .map(Raster::open)
        .collect::<geotiffy_core::Result<Vec<_>>>()?;
    let mut progress = Progress::new(match joining {
        Joining::OnTop => "Merging",
        Joining::AsBands => "Stacking",
    });
    join(
        &sources,
        joining,
        &arguments.result,
        &options,
        &mut |done| progress.update(done),
    )?;
    drop(progress);
    warn_about(preview_joined(&sources, joining, &options));
    Ok(())
}

/// Says how far places can be off in a result that exists by now.
pub fn warn_about(outlook: geotiffy_core::Result<Outlook>) {
    let accuracy = outlook.ok().and_then(|outlook| outlook.accuracy);
    if let Some(accuracy) = accuracy.filter(|accuracy| !accuracy.is_exact()) {
        note(accuracy);
    }
}
