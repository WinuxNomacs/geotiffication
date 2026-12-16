use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

#[path = "../../gdal-src/downloads.rs"]
mod downloads;

mod notices;
mod package;

use downloads::Download;

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments[..] {
        ["fetch"] => fetch_all(),
        ["notices"] => notices::run(false),
        ["notices", "--check"] => notices::run(true),
        ["package", ref options @ ..] => package(options),
        ["checksums"] => package::write_checksums(),
        _ => Err("\
usage: cargo xtask fetch              download what is built into the program
       cargo xtask notices [--check]  write THIRD-PARTY.txt, or only see whether it is up to date
       cargo xtask package [--trial] [--program FILE] [--as-version VERSION]
                                      put the built program into the files of a release, in dist
       cargo xtask checksums          write dist/SHA256SUMS"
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

fn package(options: &[&str]) -> Result<(), String> {
    let mut program = None;
    let mut is_trial = false;
    let mut version = package::Options::VERSION;
    let mut options = options.iter();
    while let Some(option) = options.next() {
        match *option {
            "--trial" => is_trial = true,
            "--program" => {
                let file = options.next().ok_or("--program needs a file")?;
                program = Some(PathBuf::from(file));
            }
            "--as-version" => version = options.next().ok_or("--as-version needs a version")?,
            other => return Err(format!("package has no option {other}")),
        }
    }
    let built = format!("release/geotiffy{}", env::consts::EXE_SUFFIX);
    package::run_package(&package::Options {
        program: program.unwrap_or_else(|| target().join(built)),
        is_trial,
        version: version.to_owned(),
    })
}

/// Runs a program to its end, and shows what it says.
fn run(command: &mut Command) -> Result<(), String> {
    let name = command.get_program().to_string_lossy().into_owned();
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{name} failed: {status}")),
        Err(error) => Err(format!("cannot run {name}: {error}")),
    }
}

/// The folder of the repository.
fn root() -> PathBuf {
    let mut folders = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors();
    folders.nth(2).expect("crates/xtask is in it").to_owned()
}

/// Where cargo puts what it builds.
fn target() -> PathBuf {
    env::var_os("CARGO_TARGET_DIR").map_or_else(|| root().join("target"), PathBuf::from)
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
