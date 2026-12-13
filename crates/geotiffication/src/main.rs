mod app;
mod console;
mod info;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// View, edit and analyse GeoTIFF files.
///
/// Without a command, opens the window.
#[derive(Parser)]
#[command(version = version())]
struct Arguments {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Show what a GeoTIFF file contains and where it lies
    Info { file: PathBuf },
    /// Open a GeoTIFF file in the window
    View { file: PathBuf },
}

/// Exit codes: 0 for success, 1 when the work failed, 2 (from clap) when the command line is wrong.
fn main() -> ExitCode {
    let outcome = match Arguments::parse().command {
        Some(Command::Info { file }) => info::run(&file),
        Some(Command::View { file }) => app::run(Some(file)),
        None => app::run(None),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn version() -> String {
    format!(
        "{} (GDAL {})",
        env!("CARGO_PKG_VERSION"),
        geotiffication_core::engine_version()
    )
}
