use std::error::Error;
use std::path::PathBuf;

use clap::{Args, ValueEnum};
use geotiffication_core::{Compression, ConvertOptions, Layout, Raster, convert};

use crate::progress::Progress;

#[derive(Args)]
pub struct Arguments {
    /// The GeoTIFF file to copy. It is only read
    source: PathBuf,
    /// The file to write, ending in .tif or .tiff
    result: PathBuf,
    /// How to store the pixels. Every choice keeps them exactly as they are
    #[arg(long, value_enum, default_value_t = Compress::Deflate)]
    compression: Compress,
    #[arg(long, value_enum, default_value_t = Arrange::Tiles)]
    layout: Arrange,
    /// Replace the result if it exists
    #[arg(long)]
    overwrite: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum Compress {
    None,
    Lzw,
    /// Small files that every program reads
    Deflate,
    /// Like deflate but quicker. Older programs cannot read it
    Zstd,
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

pub fn run(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let source = Raster::open(&arguments.source)?;
    let options = ConvertOptions {
        compression: match arguments.compression {
            Compress::None => Compression::None,
            Compress::Lzw => Compression::Lzw,
            Compress::Deflate => Compression::Deflate,
            Compress::Zstd => Compression::Zstd,
        },
        layout: match arguments.layout {
            Arrange::Tiles => Layout::Tiles,
            Arrange::Strips => Layout::Strips,
            Arrange::Cog => Layout::CloudOptimized,
        },
        overwrite: arguments.overwrite,
    };
    let mut progress = Progress::new("Converting");
    convert(&source, &arguments.result, options, &mut |done| {
        progress.update(done)
    })?;
    Ok(())
}
