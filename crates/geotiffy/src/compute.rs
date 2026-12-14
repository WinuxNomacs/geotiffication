//! The commands that work new values out from those of files.

use std::error::Error;
use std::path::{Path, PathBuf};

use clap::{Args, ValueEnum};
use geotiffy_core::{
    Formula, Named, Patches, Raster, Reclassification, Row, Task, compute, preview_computed,
};

use crate::convert::{Changes, warn_about};
use crate::progress::Progress;

#[derive(Args)]
pub struct Calculation {
    /// What to compute, in quotes, such as "A - B": A is the first file, B the second, and A@2 the second band of the first. A
    /// file also goes by its name without the ending
    #[arg(allow_hyphen_values = true)]
    formula: String,
    /// The files. They are only read
    #[arg(required = true)]
    sources: Vec<PathBuf>,
    /// The file to write, ending in .tif or .tiff
    result: PathBuf,
    #[command(flatten)]
    changes: Changes,
}

#[derive(Args)]
pub struct Reclassifying {
    /// The file with the old values. It is only read
    source: PathBuf,
    /// The file to write, ending in .tif or .tiff
    result: PathBuf,
    /// Values from the first number up to the second one become the third. Leave a limit empty for none, and write nodata to
    /// remove values. Can be given many times
    #[arg(
        long,
        value_name = "FROM,TO,NEW",
        allow_hyphen_values = true,
        value_parser = row,
        required_unless_present = "table",
        conflicts_with = "table"
    )]
    row: Vec<Row>,
    /// A CSV file with such rows
    #[arg(long, value_name = "FILE")]
    table: Option<PathBuf>,
    /// What to do with values that no row is about
    #[arg(long, value_enum, default_value_t = Others::Keep)]
    others: Others,
    /// The band to take, counted from 1
    #[arg(long, default_value_t = 1)]
    band: usize,
    #[command(flatten)]
    changes: Changes,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Others {
    /// They stay as they are
    Keep,
    /// Their pixels hold no data
    Nodata,
}

#[derive(Args)]
pub struct Sieving {
    /// The file with small patches. It is only read
    source: PathBuf,
    /// The file to write, ending in .tif or .tiff
    result: PathBuf,
    /// Patches with fewer pixels than this get the value of the largest one beside them
    #[arg(long, value_name = "PIXELS")]
    smallest: usize,
    /// Pixels that only touch at a corner belong to one patch too
    #[arg(long)]
    corners: bool,
    /// The band to take, counted from 1
    #[arg(long, default_value_t = 1)]
    band: usize,
    #[command(flatten)]
    changes: Changes,
}

fn row(text: &str) -> Result<Row, String> {
    let rows = Reclassification::read(text).map_err(|error| error.to_string())?;
    match rows[..] {
        [row] => Ok(row),
        _ => Err("it takes the lower limit, the upper limit and the new value".to_owned()),
    }
}

pub fn calculate(arguments: &Calculation) -> Result<(), Box<dyn Error>> {
    let formula = Formula::parse(&arguments.formula).map_err(geotiffy_core::Error::from)?;
    let Calculation {
        sources,
        result,
        changes,
        ..
    } = arguments;
    run(
        &Task::Calculate(formula),
        sources,
        result,
        changes,
        "Calculating",
    )
}

pub fn reclassify(arguments: &Reclassifying) -> Result<(), Box<dyn Error>> {
    let rows = match &arguments.table {
        Some(file) => Reclassification::load(file)?,
        None => arguments.row.clone(),
    };
    let task = Task::Reclassify {
        band: arguments.band,
        table: Reclassification::new(rows, arguments.others == Others::Keep)?,
    };
    let sources = std::slice::from_ref(&arguments.source);
    let (result, changes) = (&arguments.result, &arguments.changes);
    run(&task, sources, result, changes, "Reclassifying")
}

pub fn sieve(arguments: &Sieving) -> Result<(), Box<dyn Error>> {
    let task = Task::RemovePatches {
        band: arguments.band,
        patches: Patches {
            smallest: arguments.smallest,
            with_corners: arguments.corners,
        },
    };
    let sources = std::slice::from_ref(&arguments.source);
    let (result, changes) = (&arguments.result, &arguments.changes);
    run(&task, sources, result, changes, "Removing patches")
}

pub fn run(
    task: &Task,
    sources: &[PathBuf],
    result: &Path,
    changes: &Changes,
    doing: &'static str,
) -> Result<(), Box<dyn Error>> {
    let options = changes.options()?;
    let files = (sources.iter())
        .map(|file| {
            let name = file.file_stem().unwrap_or_default().to_string_lossy();
            Ok((name.into_owned(), Raster::open(file)?))
        })
        .collect::<geotiffy_core::Result<Vec<_>>>()?;
    let named: Vec<Named> = (files.iter())
        .map(|(name, raster)| Named { name, raster })
        .collect();
    let mut progress = Progress::new(doing);
    compute(task, &named, result, &options, &mut |done| {
        progress.update(done)
    })?;
    drop(progress);
    warn_about(preview_computed(task, &named, &options));
    Ok(())
}
