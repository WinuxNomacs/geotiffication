use std::path::Path;
use std::process::{Command, ExitCode};
use std::{env, fs};

mod archive {
    include!("../../gdal-src/archive.rs");
}

fn main() -> ExitCode {
    let result = match env::args().nth(1).as_deref() {
        Some("fetch") => fetch(),
        _ => Err("usage: cargo xtask fetch    download the GDAL source archive".into()),
    };
    match result {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// Downloads the GDAL archive unless a good copy is already there. A failed or wrong download leaves nothing behind.
fn fetch() -> Result<String, String> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(archive::path());
    if fs::read(&target).is_ok_and(|bytes| archive::is_genuine(&bytes)) {
        return Ok(format!("{} is already here", archive::path()));
    }
    let folder = target.parent().expect("a file has a folder");
    fs::create_dir_all(folder)
        .map_err(|error| format!("cannot create {}: {error}", folder.display()))?;

    let version = archive::VERSION;
    let url =
        format!("https://github.com/OSGeo/gdal/releases/download/v{version}/gdal-{version}.tar.gz");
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
        .arg(&url)
        .status()
        .map_err(|error| format!("cannot run curl: {error}"))?;
    let outcome = if !status.success() {
        Err(format!("cannot download {url}"))
    } else if !fs::read(&partial).is_ok_and(|bytes| archive::is_genuine(&bytes)) {
        Err(format!("{url} does not have the expected checksum"))
    } else {
        fs::rename(&partial, &target)
            .map_err(|error| format!("cannot save {}: {error}", target.display()))
    };
    if outcome.is_err() {
        let _ = fs::remove_file(&partial);
    }
    outcome.map(|()| format!("downloaded {}", archive::path()))
}
