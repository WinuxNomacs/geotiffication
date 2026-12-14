use std::error::Error;
use std::path::{Path, PathBuf};

use clap::Args;
use geotiffy_core::{PlacedRaster, Raster, Style};

#[derive(Args)]
pub struct Arguments {
    /// The file to draw. It is only read
    file: PathBuf,
    /// The PNG file to write
    result: PathBuf,
    /// A style saved by the window. Without it, the one kept beside the file is used, or else the first look
    #[arg(long)]
    style: Option<PathBuf>,
    /// The longer side of the picture in pixels. It is never finer than the file itself
    #[arg(long, default_value_t = 2000, value_parser = clap::value_parser!(u32).range(1..=10_000))]
    size: u32,
    /// Replace the result if it exists
    #[arg(long)]
    overwrite: bool,
}

pub fn run(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let raster = Raster::open(&arguments.file)?;
    let style = style_for(&raster, arguments.style.as_deref())?;
    let raster = PlacedRaster::new(raster, None)?;
    let drawing = raster.draw_whole(&style, arguments.size as usize)?;
    let sources: Vec<_> = [Some(&arguments.file), arguments.style.as_ref()]
        .into_iter()
        .flatten()
        .map(PathBuf::as_path)
        .collect();
    (drawing.picture).save_png(&arguments.result, &sources, arguments.overwrite)?;
    if drawing.is_rough {
        eprintln!(
            "note: drawn roughly, from samples, since the file is large and has no overviews. The window builds them"
        );
    }
    Ok(())
}

/// The style in a file, or else the one that is kept beside the raster, or the first look.
pub fn style_for(raster: &Raster, file: Option<&Path>) -> Result<Style, Box<dyn Error>> {
    let Some(file) = file else {
        // Another style than the one that was saved would go unnoticed in a script.
        return Ok(raster
            .saved_style()
            .unwrap_or_else(|| raster.first_style())?);
    };
    let style = raster.find_ranges(&Style::load(file)?).map_err(|error| {
        let (style, raster) = (file.display(), raster.info().path.display());
        format!("cannot use the style {style} for {raster}: {error}")
    })?;
    Ok(style)
}
