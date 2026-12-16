//! Writes `THIRD-PARTY.txt`: the notices of everything that is built into the program. It is kept in the repository, so that
//! building the program needs no further tools, and has to be written again when a library changes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::downloads::{self, Download};
use crate::root;

const FILE: &str = "THIRD-PARTY.txt";
/// Another version may word or sort its output in another way.
const CARGO_ABOUT: &str = "0.9.3";

/// Where the notice of a library that is not written in Rust is found.
enum Text {
    /// A file in the archive of GDAL, PROJ or libpng.
    File(&'static str),
    /// The first comment of such a file.
    Comment(&'static str),
    /// Part of such a file, between two headings.
    Section(&'static str, &'static str, &'static str),
    /// A file in the source of a Rust library that brings the other.
    Crate(&'static str, &'static str),
    /// A file in this repository.
    Ours(&'static str),
    Words(&'static str),
}

use Text::*;

const NATIVE: &[(&str, &[Text])] = &[
    ("GDAL", &[File("gdal/LICENSE.TXT")]),
    ("PROJ", &[File("proj/COPYING")]),
    (
        "The coordinate systems in PROJ's database",
        &[Words(
            "They come from the EPSG Dataset of the International Association of Oil & Gas Producers (https://epsg.org, terms of use at\n\
             https://epsg.org/terms-of-use.html), from Esri (https://github.com/Esri/projection-engine-db-doc, Apache License 2.0) and from\n\
             IGN France (https://geodesie.ign.fr).",
        )],
    ),
    ("Correction grids", &[Ours("NOTICES.md")]),
    (
        "libjpeg, in versions for 8 and 12 bits",
        &[
            Words("This software is based in part on the work of the Independent JPEG Group."),
            Section(
                "gdal/frmts/jpeg/libjpeg/README",
                "LEGAL ISSUES\n============",
                "REFERENCES\n==========",
            ),
        ],
    ),
    ("libtiff", &[Comment("gdal/frmts/gtiff/libtiff/tiffio.h")]),
    (
        "libgeotiff",
        &[Comment("gdal/frmts/gtiff/libgeotiff/geotiff.h")],
    ),
    ("libpng", &[File("libpng/LICENSE")]),
    ("zlib and infback9", &[Comment("gdal/frmts/zlib/zlib.h")]),
    ("minizip", &[File("gdal/port/LICENCE_minizip")]),
    (
        "json-c",
        &[File("gdal/ogr/ogrsf_frmts/geojson/libjson/COPYING")],
    ),
    (
        "JSON for Modern C++",
        &[Comment(
            "proj/include/proj/internal/vendor/nlohmann/json.hpp",
        )],
    ),
    (
        "LERC",
        &[
            File("gdal/third_party/LercLib/NOTICE"),
            File("gdal/third_party/LercLib/LICENSE"),
        ],
    ),
    ("Qhull", &[File("gdal/alg/internal_libqhull/COPYING.txt")]),
    (
        "fast_float",
        &[File("gdal/third_party/fast_float/LICENSE-MIT")],
    ),
    (
        "libdivide",
        &[File("gdal/third_party/libdivide/LICENSE.txt")],
    ),
    ("Zstandard", &[Crate("zstd-sys", "zstd/LICENSE")]),
    (
        "libdeflate",
        &[Crate("libdeflate-sys", "libdeflate/COPYING")],
    ),
    (
        "SQLite",
        &[Words(
            "In the public domain (https://sqlite.org/copyright.html).",
        )],
    ),
    (
        "The standard library of Rust",
        &[Words(
            "Copyright (c) The Rust Project Contributors, under the MIT licence or the Apache License 2.0, both printed below. Parts of it\n\
             have other authors: https://github.com/rust-lang/rust/blob/master/COPYRIGHT",
        )],
    ),
    (
        "The C++ standard library of GCC, in the program for Linux",
        &[Words(
            "Under the GNU General Public License 3 with the GCC Runtime Library Exception 3.1, which allows programs under any licence to\n\
             contain it: https://www.gnu.org/licenses/gcc-exception-3.1.html",
        )],
    ),
    (
        "Fonts of the window: Ubuntu Light, Hack, Noto Emoji and icons from emoji-icon-font",
        &[
            Crate("epaint_default_fonts", "fonts/UFL.txt"),
            Crate("epaint_default_fonts", "fonts/Hack-Regular.txt"),
            Crate("epaint_default_fonts", "fonts/OFL.txt"),
            Crate(
                "epaint_default_fonts",
                "fonts/emoji-icon-font-mit-license.txt",
            ),
        ],
    ),
    (
        "Colour ramps",
        &[Section(
            "crates/core/src/ramps.txt",
            "# Colour ramps",
            "viridis 4",
        )],
    ),
];

/// Licences in the archives of parts that are not in the program.
const NOT_BUILT: &[&str] = &[
    // Formats that are switched off in `crates/gdal-src/build.rs`.
    "gdal/frmts/gif/giflib/COPYING",
    "gdal/frmts/grib/degrib/LICENSE.TXT",
    "gdal/frmts/mrf/LERCV1/LICENSE.TXT",
    "gdal/frmts/mrf/LERCV1/NOTICE",
    "gdal/frmts/pcraster/libcsf/COPYING",
    "gdal/ogr/ogrsf_frmts/flatgeobuf/LICENSE",
    "gdal/ogr/ogrsf_frmts/flatgeobuf/flatbuffers/LICENSE",
    "gdal/ogr/ogrsf_frmts/pmtiles/pmtiles/LICENSE",
    // Scripts for the build.
    "gdal/cmake/modules/Copyright.txt",
    "gdal/scripts/update_copyright.py",
    // The older libpng that `renew_png` replaces.
    "gdal/frmts/png/libpng/LICENSE",
    // Examples and tests.
    "libpng/contrib/gregbook/COPYING",
    "libpng/contrib/gregbook/LICENSE",
    "libpng/contrib/pngexif/LICENSE_MIT.txt",
    "libpng/contrib/pngminus/LICENSE.txt",
];

/// Writes the file, or only looks whether the one there is still right.
pub fn run(only_check: bool) -> Result<(), String> {
    let text = collect()?;
    let file = root().join(FILE);
    let is_current = fs::read_to_string(&file).is_ok_and(|old| old == text);
    match (is_current, only_check) {
        (true, _) => println!("{FILE} is up to date"),
        (false, true) => {
            return Err(format!(
                "{FILE} is out of date: run `cargo xtask notices` and look at what changed"
            ));
        }
        (false, false) => {
            fs::write(&file, text).map_err(|error| format!("cannot write {FILE}: {error}"))?;
            println!("wrote {FILE}");
        }
    }
    Ok(())
}

fn collect() -> Result<String, String> {
    let archives = Archives::open()?;
    archives.check_that_all_are_known()?;
    let crates = run_json(
        Command::new("cargo").args(["metadata", "--locked", "--format-version", "1"]),
        "cargo metadata",
    )?;

    let mut text = String::from(
        "Geotiffy contains the work of many others. These are their names and the terms they give it under.\n\
         Geotiffy itself is under the MIT licence or the Apache License 2.0: see https://github.com/WinuxNomacs/geotiffy\n",
    );
    for (name, notices) in NATIVE {
        heading(&mut text, name);
        for notice in *notices {
            add(&mut text, &read(notice, &archives, &crates)?);
        }
    }
    for licence in rust_licences()? {
        heading(&mut text, &licence.used_by.join(", "));
        add(&mut text, &format!("{}\n\n{}", licence.name, licence.text));
    }
    Ok(text)
}

fn heading(text: &mut String, name: &str) {
    let line = "=".repeat(80);
    let _ = write!(text, "\n{line}\n");
    let mut width = 0;
    for word in name.split(' ') {
        if width > 0 && width + word.len() > 110 {
            text.push('\n');
            width = 0;
        } else if width > 0 {
            text.push(' ');
        }
        text.push_str(word);
        width += word.len() + 1;
    }
    let _ = write!(text, "\n{line}\n");
}

/// Adds a notice with the same line ends everywhere, and no spaces at the end of lines.
fn add(text: &mut String, notice: &str) {
    text.push('\n');
    let notice = notice.replace("\r\n", "\n").replace('\u{c}', "");
    for line in notice.trim_matches('\n').trim_end().lines() {
        text.push_str(line.trim_end());
        text.push('\n');
    }
}

fn read(notice: &Text, archives: &Archives, crates: &Value) -> Result<String, String> {
    let in_repository = |name: &str| {
        fs::read_to_string(root().join(name))
            .map_err(|error| format!("cannot read {name}: {error}"))
    };
    Ok(match notice {
        File(name) => archives.read(name)?,
        Comment(name) => first_comment(&archives.read(name)?)
            .ok_or_else(|| format!("{name} does not begin with a comment"))?,
        Section(name, from, to) => {
            let all = match name.starts_with("crates/") {
                true => in_repository(name)?,
                false => archives.read(name)?,
            };
            section(&all, from, to).ok_or_else(|| format!("{name} has no part {from:?}"))?
        }
        Crate(name, file) => {
            let file = crate_folder(crates, name)?.join(file);
            fs::read_to_string(&file)
                .map_err(|error| format!("cannot read {}: {error}", file.display()))?
        }
        Ours(name) => in_repository(name)?,
        Words(words) => (*words).to_owned(),
    })
}

fn first_comment(code: &str) -> Option<String> {
    // json.hpp has its notice in lines that begin with "//".
    let lines = code.trim_start();
    if lines.starts_with("//") {
        let comment = lines.lines().take_while(|line| line.starts_with("//"));
        return Some(
            comment
                .map(|line| format!("{}\n", line.trim_start_matches('/').trim()))
                .collect(),
        );
    }
    let (comment, _) = lines.strip_prefix("/*")?.split_once("*/")?;
    let lines = comment.lines().map(|line| {
        let line = line.trim_start().trim_start_matches('*');
        format!("{}\n", line.strip_prefix(' ').unwrap_or(line))
    });
    Some(lines.collect())
}

fn section(text: &str, from: &str, to: &str) -> Option<String> {
    let text = text.replace("\r\n", "\n");
    let start = text.find(from)?;
    let length = text[start..].find(to)?;
    Some(text[start..start + length].to_owned())
}

fn crate_folder(metadata: &Value, name: &str) -> Result<PathBuf, String> {
    let packages = metadata["packages"].as_array().into_iter().flatten();
    let mut manifests = packages
        .filter(|package| package["name"] == name)
        .filter_map(|package| package["manifest_path"].as_str());
    match (manifests.next(), manifests.next()) {
        (Some(manifest), None) => Ok(Path::new(manifest).with_file_name("")),
        (None, _) => Err(format!("{name} is no longer used")),
        _ => Err(format!("there are several versions of {name}")),
    }
}

struct Licence {
    name: String,
    text: String,
    used_by: Vec<String>,
}

fn rust_licences() -> Result<Vec<Licence>, String> {
    let installed = root().join("ignored/tools/bin/cargo-about");
    let program = match installed.with_extension(std::env::consts::EXE_EXTENSION) {
        file if file.is_file() => file,
        _ => "cargo-about".into(),
    };
    let version = Command::new(&program).arg("--version").output();
    let version = version.map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    if !version.is_ok_and(|version| version.trim().ends_with(CARGO_ABOUT)) {
        return Err(format!(
            "this needs cargo-about {CARGO_ABOUT}:\n\
             cargo install --locked --features cli --version {CARGO_ABOUT} --root ignored/tools cargo-about"
        ));
    }
    // What is given away. What only the commands for development use is not in it.
    let mut users: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for product in ["crates/geotiffy/Cargo.toml", "crates/python/Cargo.toml"] {
        let found = run_json(
            Command::new(&program)
                .args(["generate", "--locked", "--offline", "--fail"])
                .args(["--manifest-path", product])
                .args(["--format", "json", "--config", "crates/xtask/about.toml"]),
            "cargo-about",
        )?;
        for licence in found["licenses"].as_array().into_iter().flatten() {
            let text = |key: &str| licence[key].as_str().unwrap_or_default().to_owned();
            let used_by = licence["used_by"].as_array().into_iter().flatten();
            let names = used_by.filter_map(|user| {
                let name = user["crate"]["name"].as_str()?;
                Some(format!("{name} {}", user["crate"]["version"].as_str()?))
            });
            let key = (text("name"), text("text"));
            users.entry(key).or_default().extend(names);
        }
    }
    let mut licences: Vec<Licence> = (users.into_iter())
        .map(|((name, text), used_by)| Licence {
            name,
            text,
            used_by: used_by.into_iter().collect(),
        })
        .collect();
    if licences.is_empty() || licences.iter().any(|licence| licence.text.is_empty()) {
        return Err("cargo-about gave a licence without a text".into());
    }
    licences.sort_by(|one, other| (&one.used_by, &one.text).cmp(&(&other.used_by, &other.text)));
    Ok(licences)
}

fn run_json(command: &mut Command, name: &str) -> Result<Value, String> {
    let output = command
        .current_dir(root())
        .output()
        .map_err(|error| format!("cannot run {name}: {error}"))?;
    if !output.status.success() {
        let errors = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{name} failed:\n{errors}"));
    }
    serde_json::from_slice(&output.stdout).map_err(|error| format!("{name}: {error}"))
}

/// The archives of GDAL, PROJ and libpng. `gdal/LICENSE.TXT` is a file in the first, whatever its version.
struct Archives(Vec<(&'static str, Download, Vec<String>)>);

impl Archives {
    fn open() -> Result<Self, String> {
        let archives = [
            ("gdal", downloads::gdal()),
            ("proj", downloads::proj()),
            ("libpng", downloads::png()),
        ];
        let archives = archives.into_iter().map(|(name, archive)| {
            let names = tar(&["-tzf", &archive.path])
                .map_err(|error| format!("{error}\nRun `cargo xtask fetch` first."))?;
            let names = String::from_utf8_lossy(&names);
            let names = names.lines().map(|line| line.trim_end().to_owned());
            Ok((name, archive, names.collect()))
        });
        Ok(Archives(archives.collect::<Result<_, String>>()?))
    }

    fn read(&self, name: &str) -> Result<String, String> {
        let (archive, file) = name.split_once('/').unwrap_or_default();
        let found = self.0.iter().find(|(name, ..)| *name == archive);
        let (_, archive, names) = found.ok_or_else(|| format!("no archive for {name}"))?;
        let inside = names
            .iter()
            .find(|name| name.split_once('/').is_some_and(|(_, name)| name == file))
            .ok_or_else(|| format!("{} has no {file}", archive.path))?;
        let bytes = tar(&["-xzOf", &archive.path, inside])?;
        // Some names of people are in Latin-1.
        Ok(String::from_utf8(bytes)
            .unwrap_or_else(|error| error.as_bytes().iter().map(|&byte| byte as char).collect()))
    }

    /// Fails when a new version brings a licence that nobody has looked at, or one that is listed has gone.
    fn check_that_all_are_known(&self) -> Result<(), String> {
        let looks_like_one = |path: &str| {
            let name = path.rsplit('/').next().unwrap_or_default().to_uppercase();
            let words = ["LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE"];
            words.iter().any(|word| name.contains(word))
        };
        let found: BTreeSet<String> = (self.0.iter())
            .flat_map(|(archive, _, names)| {
                let inside = names
                    .iter()
                    .filter_map(|name| Some(name.split_once('/')?.1));
                inside
                    .filter(|name| looks_like_one(name))
                    .map(move |name| format!("{archive}/{name}"))
            })
            .collect();
        let printed = NATIVE.iter().flat_map(|(_, notices)| *notices);
        let known: BTreeSet<String> = printed
            .filter_map(|notice| match notice {
                File(name) => Some(*name),
                _ => None,
            })
            .chain(NOT_BUILT.iter().copied())
            .map(str::to_owned)
            .collect();
        let new: Vec<&String> = found.difference(&known).collect();
        let gone: Vec<&String> = known.difference(&found).collect();
        match new.is_empty() && gone.is_empty() {
            true => Ok(()),
            false => Err(format!(
                "the licences in the archives have changed: new {new:?}, gone {gone:?}. Correct the lists in notices.rs"
            )),
        }
    }
}

fn tar(arguments: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("tar")
        .args(arguments)
        .current_dir(root())
        .output()
        .map_err(|error| format!("cannot run tar: {error}"))?;
    match output.status.success() {
        true => Ok(output.stdout),
        false => Err(format!(
            "tar {}: {}",
            arguments.join(" "),
            String::from_utf8_lossy(&output.stderr)
        )),
    }
}
