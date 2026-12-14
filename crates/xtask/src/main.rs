use std::path::Path;
use std::process::{Command, ExitCode};
use std::{env, fs};

#[path = "../../gdal-src/downloads.rs"]
mod downloads;

use downloads::Download;

fn main() -> ExitCode {
    let result = match env::args().nth(1).as_deref() {
        Some("fetch") => fetch_all(),
        _ => Err("usage: cargo xtask fetch    download what is built into the program".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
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
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path);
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
