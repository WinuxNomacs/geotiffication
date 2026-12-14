use std::error::Error;
use std::path::PathBuf;
use std::str::FromStr;

use clap::error::ErrorKind;
use clap::{Args, CommandFactory as _, ValueEnum};
use geotiffication_core::{
    Area, Compression, ConvertOptions, Crs, Cut, Fit, Layout, Numbers, Range, Raster, Resampling,
    Shape, convert, preview,
};

use crate::progress::Progress;

#[derive(Args)]
pub struct Arguments {
    /// The GeoTIFF file to convert. It is only read
    source: PathBuf,
    /// The file to write, ending in .tif or .tiff
    result: PathBuf,
    /// Keep only this area: west, south, east and north, in the coordinate system of the file
    #[arg(
        long,
        value_name = "W,S,E,N",
        allow_hyphen_values = true,
        conflicts_with = "polygons"
    )]
    area: Option<Numeric<4>>,
    /// The EPSG code of the coordinate system that the area is given in, if it is another than that of the file
    #[arg(long, value_name = "EPSG", value_parser = epsg, requires = "area")]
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
    /// The bands to keep, counted from 1, in their new order
    #[arg(long, value_name = "3,2,1", value_delimiter = ',')]
    bands: Vec<usize>,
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
struct Numeric<const COUNT: usize>([f64; COUNT]);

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

fn epsg(text: &str) -> Result<u32, String> {
    let code = text.strip_prefix("EPSG:").unwrap_or(text);
    code.parse()
        .map_err(|_| "a code is a number, such as 25832".to_owned())
}

/// Options that make no sense together. Ends the program as `clap` does.
fn wrong(message: &str) -> ! {
    crate::Arguments::command()
        .error(ErrorKind::ArgumentConflict, message)
        .exit()
}

impl Arguments {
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

    fn cut(&self) -> geotiffication_core::Result<Option<Cut>> {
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
}

pub fn run(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let (compression, fit) = (arguments.compression(), arguments.fit());
    let source = Raster::open(&arguments.source)?;
    let options = ConvertOptions {
        cut: arguments.cut()?,
        crs: arguments.crs.map(Crs::from_epsg).transpose()?,
        pixel_size: arguments.pixel_size,
        resampling: arguments.resampling.map(|resampling| match resampling {
            Resample::Nearest => Resampling::Nearest,
            Resample::Bilinear => Resampling::Bilinear,
            Resample::Cubic => Resampling::Cubic,
            Resample::Average => Resampling::Average,
            Resample::MostCommon => Resampling::MostCommon,
        }),
        bands: arguments.bands.clone(),
        numbers: arguments.numbers.map(|numbers| match numbers {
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
        layout: match arguments.layout {
            Arrange::Tiles => Layout::Tiles,
            Arrange::Strips => Layout::Strips,
            Arrange::Cog => Layout::CloudOptimized,
        },
        overwrite: arguments.overwrite,
    };
    let mut progress = Progress::new("Converting");
    convert(&source, &arguments.result, &options, &mut |done| {
        progress.update(done)
    })?;
    let accuracy = (options.crs.is_some())
        .then(|| preview(&source, &options).ok()?.accuracy)
        .flatten();
    if let Some(accuracy) = accuracy.filter(|accuracy| !accuracy.is_exact()) {
        eprintln!("note: {accuracy}");
    }
    Ok(())
}
