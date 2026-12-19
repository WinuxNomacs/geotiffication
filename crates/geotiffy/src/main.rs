mod app;
mod compare;
mod compute;
mod console;
mod convert;
mod edit;
mod info;
mod interrupt;
mod open_files;
mod output;
mod overviews;
mod picture;
mod profile;
mod progress;
mod stats;
mod terrain;
mod validate;
mod zones;

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use geotiffy_core::{Joining, Raster};

/// View, edit and analyse GeoTIFF files. Also reads PNG, JPEG, ERDAS Imagine and ASCII grid files, and shows the
/// points, lines and polygons of GeoJSON, Shapefile and DXF files.
///
/// With only a file, or nothing, opens the window.
#[derive(Parser)]
#[command(version = version(), args_conflicts_with_subcommands = true)]
struct Arguments {
    /// A file or a project to open in the window
    file: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Show what a raster, or a file with points, lines and polygons, contains and where it lies
    Info {
        file: PathBuf,
        /// Print JSON, for scripts
        #[arg(long)]
        json: bool,
    },
    /// Show the lowest, highest and mean value of each band, and how much they vary
    Stats(stats::Arguments),
    /// Show the values along a line, for a section through a landscape
    Profile(profile::Arguments),
    /// Sum up the values in zones: the polygons of a file, or the pixels with the same value in another raster
    Zones(zones::Zoning),
    /// Measure how much lies above and below a base, as for stockpiles and pits
    Volume(zones::Measuring),
    /// Say whether two files hold the same, and by how much their values differ
    Compare(compare::Arguments),
    /// Read a whole file and say which parts are damaged
    Validate {
        file: PathBuf,
        /// Print JSON, for scripts
        #[arg(long)]
        json: bool,
    },
    /// Make a new GeoTIFF file from another: stored in another way, or with another area, grid, bands or numbers
    Convert(convert::Arguments),
    /// Change pixels, or what a file says about itself, in a new GeoTIFF file or in the file itself
    Edit(edit::Arguments),
    /// Merge files into one GeoTIFF file. Later ones lie over earlier ones
    Merge(convert::Joined),
    /// Make the bands of several files the bands of one GeoTIFF file
    Stack(convert::Joined),
    /// Make a new GeoTIFF file in which pixels without data get a value from those around them
    Fill(convert::Filled),
    /// Work out a new GeoTIFF file from the values of others, with a formula such as "A - B"
    Calculate(compute::Calculation),
    /// Make a new GeoTIFF file in which ranges of values have become other values, such as classes
    Reclassify(compute::Reclassifying),
    /// Make a new GeoTIFF file in which small patches of one value have taken the value around them
    Sieve(compute::Sieving),
    /// Make a new GeoTIFF file that shows the shape of the ground, such as its slope
    Terrain(terrain::Surveying),
    /// Make a new GeoTIFF file in colour, as a style shows another file
    Colours(terrain::Colouring),
    /// Draw lines of equal height into a GeoJSON file, a Shapefile or a DXF drawing
    Contours(terrain::Contouring),
    /// Build smaller copies of a file beside it, so that large files show quickly
    Overviews {
        file: PathBuf,
        /// Replace those that are beside the file already
        #[arg(long)]
        overwrite: bool,
    },
    /// Draw a file as a PNG picture
    Picture(picture::Arguments),
    /// Open a file or a project in the window
    View { file: PathBuf },
    /// Print the licences of Geotiffy and of everything built into it
    Licences,
}

/// Exit codes: 0 for success, 1 when the work failed, 2 (from clap) when the command line is wrong, 3 when compared files
/// differ, 130 when Ctrl+C stopped it.
fn main() -> ExitCode {
    let arguments = Arguments::parse();
    open_files::allow_many();
    let outcome = match arguments.command {
        Some(Command::Info { file, json }) => info::run(&file, json),
        Some(Command::Stats(arguments)) => stats::run(&arguments),
        Some(Command::Profile(arguments)) => profile::run(&arguments),
        Some(Command::Zones(arguments)) => zones::zones(&arguments),
        Some(Command::Volume(arguments)) => zones::volume(&arguments),
        Some(Command::Compare(arguments)) => compare::run(&arguments),
        Some(Command::Validate { file, json }) => validate::run(&file, json),
        Some(Command::Convert(arguments)) => convert::run(&arguments),
        Some(Command::Edit(arguments)) => edit::run(&arguments),
        Some(Command::Merge(arguments)) => convert::join_files(&arguments, Joining::OnTop),
        Some(Command::Stack(arguments)) => convert::join_files(&arguments, Joining::AsBands),
        Some(Command::Fill(arguments)) => convert::fill(&arguments),
        Some(Command::Calculate(arguments)) => compute::calculate(&arguments),
        Some(Command::Reclassify(arguments)) => compute::reclassify(&arguments),
        Some(Command::Sieve(arguments)) => compute::sieve(&arguments),
        Some(Command::Terrain(arguments)) => terrain::survey(&arguments),
        Some(Command::Colours(arguments)) => terrain::colour(&arguments),
        Some(Command::Contours(arguments)) => terrain::contour(&arguments),
        Some(Command::Overviews { file, overwrite }) => overviews::run(&file, overwrite),
        Some(Command::Picture(arguments)) => picture::run(&arguments),
        Some(Command::View { file }) => view(file),
        Some(Command::Licences) => output::print(geotiffy_core::LICENCES),
        None => match arguments.file {
            // As a double-click does. The window itself says when the file cannot be opened.
            Some(file) if console::is_hidden() => app::run(Some(file)),
            Some(file) => view(file),
            None => app::run(None),
        },
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        // What was printed says it already.
        Err(error) if error.is::<compare::FilesDiffer>() => {
            ExitCode::from(compare::FilesDiffer::EXIT_CODE)
        }
        Err(error)
            if error
                .downcast_ref::<geotiffy_core::Error>()
                .is_some_and(|error| error.is_cancelled()) =>
        {
            output::say("stopped");
            ExitCode::from(interrupt::EXIT_CODE)
        }
        Err(error) => {
            output::say(format_args!("error: {error}"));
            ExitCode::FAILURE
        }
    }
}

/// Opens the window, unless the file is no good: that is reported in the terminal.
fn view(file: PathBuf) -> Result<(), Box<dyn Error>> {
    if geotiffy_core::Project::is_project(&file) {
        geotiffy_core::Project::load(&file)?;
    } else if geotiffy_core::Features::is_named_so(&file) {
        // Its features are read whole, which the window does once and can be stopped at. Here only: is there such a file.
        let found = std::fs::File::open(&file);
        found.map_err(|error| format!("cannot open {}: {error}", file.display()))?;
    } else {
        Raster::open(&file)?;
    }
    app::run(Some(file))
}

fn version() -> String {
    format!(
        "{} (GDAL {}, PROJ {})",
        env!("CARGO_PKG_VERSION"),
        geotiffy_core::engine_version(),
        geotiffy_core::proj_version()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<Arguments, clap::Error> {
        Arguments::try_parse_from(["geotiffy"].iter().chain(arguments))
    }

    #[test]
    fn a_file_alone_is_accepted_as_the_desktop_passes_it() {
        let arguments = parse(&["C:/maps/my map.tif"]).unwrap();
        assert_eq!(arguments.file, Some("C:/maps/my map.tif".into()));
        assert!(arguments.command.is_none());
    }

    #[test]
    fn commands_still_work_and_a_mistyped_one_is_refused() {
        assert!(parse(&["info", "a.tif"]).unwrap().file.is_none());
        assert!(parse(&["inof", "a.tif"]).is_err());
        assert!(parse(&["a.tif", "info", "b.tif"]).is_err());
    }
}
