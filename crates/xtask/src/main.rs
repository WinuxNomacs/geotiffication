use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

#[path = "../../gdal-src/downloads.rs"]
mod downloads;

mod notices;

use downloads::Download;

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments[..] {
        ["fetch"] => fetch_all(),
        ["notices"] => notices::run(false),
        ["notices", "--check"] => notices::run(true),
        _ => Err("\
usage: cargo xtask fetch              download what is built into the program
       cargo xtask notices [--check]  write THIRD-PARTY.txt, or only see whether it is up to date"
            .into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// The folder of the repository.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fetch_all() -> Result<(), String> {
    for download in [downloads::gdal(), downloads::proj(), downloads::png()]
        .into_iter()
        .chain(downloads::grids())
    {
        println!("{}", fetch(&download)?);
    }
    Ok(())
}

/// Downloads a file unless a good copy is already there. A failed or wrong download leaves nothing behind.
fn fetch(download: &Download) -> Result<String, String> {
    let Download { path, url, .. } = download;
    let target = root().join(path);
    if fs::read(&target).is_ok_and(|bytes| download.is_genuine(&bytes)) {
        return Ok(format!("{path} is already here"));
    }
    let folder = target.parent().expect("a file has a folder");
    fs::create_dir_all(folder)
        .map_err(|error| format!("cannot create {}: {error}", folder.display()))?;

    let partial = target.with_extension("part");
    let status = Command::new("curl")
        .args([
            "--proto",
            "=https",
            "--fail",
            "--location",
            "--silent",
            "--show-error",
        ])
        .args([
            "--retry",
            "3",
            "--connect-timeout",
            "20",
            "--max-time",
            "600",
            "--output",
        ])
        .arg(&partial)
        .arg(url)
        .status()
        .map_err(|error| format!("cannot run curl: {error}"))?;
    let outcome = if !status.success() {
        Err(format!("cannot download {url}"))
    } else if !fs::read(&partial).is_ok_and(|bytes| download.is_genuine(&bytes)) {
        Err(format!("{url} does not have the expected checksum"))
    } else {
        fs::rename(&partial, &target)
            .map_err(|error| format!("cannot save {}: {error}", target.display()))
    };
    if outcome.is_err() {
        let _ = fs::remove_file(&partial);
    }
    outcome.map(|()| format!("downloaded {path}"))
}
