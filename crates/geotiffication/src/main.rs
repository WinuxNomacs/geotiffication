mod info;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// View, edit and analyse GeoTIFF files.
#[derive(Parser)]
#[command(version = version(), arg_required_else_help = true)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show what a GeoTIFF file contains and where it lies
    Info { file: PathBuf },
}

/// Exit codes: 0 for success, 1 when the work failed, 2 (from clap) when the command line is wrong.
fn main() -> ExitCode {
    let outcome = match Arguments::parse().command {
        Command::Info { file } => info::run(&file),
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
