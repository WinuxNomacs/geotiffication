//! Makes the files of a release from the built program: a zip and an installer for Windows, a tarball for Linux and macOS.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use object::Object as _;

use crate::downloads::Download;
use crate::{fetch, root, run};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Accepted by the user on 2026-12-16: see upcoming-changes.md.
const WIX_TERMS: &str = "wix7";
const WIX_VERSION: &str = "7.0.1";
/// The tool itself and its pages for installers, as NuGet has them.
const WIX: [(&str, &str); 2] = [
    (
        "wix",
        "25209a1f73b20106621f11abe5e1a4e87c1d9f5c596795d246de7bb64446df17",
    ),
    (
        "wixtoolset.ui.wixext",
        "4bcb634063d9db9f085f80dae9766083b0f6251aa951c8084ea6b7c3e0399293",
    ),
];

/// What every supported Windows has. The program must need nothing else, such as the C++ runtime.
const OF_WINDOWS: &[&str] = &[
    "advapi32.dll",
    "bcryptprimitives.dll",
    "combase.dll",
    "crypt32.dll",
    "dwmapi.dll",
    "dwrite.dll",
    "dxgi.dll",
    "gdi32.dll",
    "imm32.dll",
    "kernel32.dll",
    "ntdll.dll",
    "ole32.dll",
    "oleaut32.dll",
    "opengl32.dll",
    "setupapi.dll",
    "shell32.dll",
    "shlwapi.dll",
    "uiautomationcore.dll",
    "user32.dll",
    "uxtheme.dll",
    "ws2_32.dll",
    "api-ms-win-core-synch-l1-2-0.dll",
    "api-ms-win-core-winrt-error-l1-1-0.dll",
];
/// The same for Linux. Libraries of the desktop are loaded when the window opens.
const OF_LINUX: &[&str] = &[
    "ld-linux-x86-64.so.2",
    "libc.so.6",
    "libgcc_s.so.1",
    "libm.so.6",
];
/// The glibc of the oldest supported systems (`docker/build-el9`).
const OLDEST_GLIBC: (u32, u32) = (2, 34);

/// The accounts of GitHub's build machines. Any other name in the program is that of a person.
const NOBODY: &[&str] = &["runner", "runneradmin"];

pub struct Options {
    /// The built program.
    pub program: PathBuf,
    /// Made to try things out, on a machine whose names get into the program. The files say so in their names.
    pub is_trial: bool,
}

pub fn run_package(options: &Options) -> Result<(), String> {
    let program = fs::read(&options.program)
        .map_err(|error| format!("cannot read {}: {error}", options.program.display()))?;
    let system = check_needs(&program)?;
    let people = names_of_people(&program);
    if !people.is_empty() && !options.is_trial {
        // Not which: the message may end up in a public log.
        return Err(format!(
            "the program holds the names of {} user folder(s) of the machine it was built on, which a release must not. Build it on \
             GitHub, or give --trial to make files that are not given away",
            people.len()
        ));
    }

    let dist = root().join("dist");
    let trial = if options.is_trial { "trial-" } else { "" };
    let name = format!("{trial}geotiffy-{VERSION}-{system}");
    let stage = root().join("target/package").join(&name);
    if stage.exists() {
        fs::remove_dir_all(&stage).map_err(|error| cannot("empty", &stage, &error))?;
    }
    make_folder(&stage)?;
    make_folder(&dist)?;

    if system == "windows-x64" {
        copy(&options.program, &stage.join("geotiffy.exe"))?;
        put_texts(&stage, "\r\n")?;
        let zip = dist.join(format!("{name}.zip"));
        // The tar of Windows writes zip files too. Another one may come first in PATH.
        let tar = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        run(Command::new(Path::new(&tar).join("System32/tar.exe"))
            .args(["-a", "-c", "-f"])
            .arg(&zip)
            .arg("-C")
            .arg(target_of(&stage))
            .arg(&name))?;
        println!("made {}", zip.display());
        make_installer(&stage, &dist.join(format!("{name}.msi")))
    } else {
        if system == "linux-x64" {
            put_for_linux(&options.program, &stage)?;
        } else {
            copy(&options.program, &stage.join("geotiffy"))?;
            put_texts(&stage, "\n")?;
        }
        let tarball = dist.join(format!("{name}.tar.gz"));
        // Without the name of who made it, which tar would keep.
        let nobody: &[&str] = match system {
            "linux-x64" => &["--owner=0", "--group=0", "--numeric-owner"],
            _ => &[
                "--uid",
                "0",
                "--gid",
                "0",
                "--uname",
                "",
                "--gname",
                "",
                "--no-mac-metadata",
            ],
        };
        run(Command::new("tar")
            .args(nobody)
            .arg("-czf")
            .arg(&tarball)
            .arg("-C")
            .arg(target_of(&stage))
            .arg(&name))?;
        println!("made {}", tarball.display());
        Ok(())
    }
}

/// Writes `SHA256SUMS` for all files in `dist`, in the form that `sha256sum --check` reads.
pub fn write_checksums() -> Result<(), String> {
    use sha2::{Digest as _, Sha256};

    let dist = root().join("dist");
    let entries = fs::read_dir(&dist).map_err(|error| cannot("read", &dist, &error))?;
    let mut lines = BTreeSet::new();
    for entry in entries {
        let file = entry.map_err(|error| cannot("read", &dist, &error))?.path();
        let name = file.file_name().and_then(OsStr::to_str).unwrap_or_default();
        if !file.is_file() || name == "SHA256SUMS" {
            continue;
        }
        let bytes = fs::read(&file).map_err(|error| cannot("read", &file, &error))?;
        let digest = Sha256::digest(bytes);
        let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        lines.insert(format!("{digest}  {name}\n"));
    }
    if lines.is_empty() {
        return Err("there is nothing in dist".into());
    }
    let sums = dist.join("SHA256SUMS");
    fs::write(&sums, lines.into_iter().collect::<String>())
        .map_err(|error| cannot("write", &sums, &error))?;
    println!("made {}", sums.display());
    Ok(())
}

/// Says what the program is built for, unless it needs something that a user may not have.
fn check_needs(program: &[u8]) -> Result<&'static str, String> {
    let object = object::File::parse(program).map_err(|error| format!("not a program: {error}"))?;
    let wrong = |error: object::Error| format!("cannot read what the program needs: {error}");
    let libraries = (object.import_libraries().map_err(wrong)?)
        .map(|library| Ok(String::from_utf8_lossy(library.map_err(wrong)?.name()).into_owned()))
        .collect::<Result<BTreeSet<String>, String>>()?;
    let strange = |known: &[&str]| -> Vec<&String> {
        (libraries.iter())
            .filter(|name| !known.iter().any(|known| known.eq_ignore_ascii_case(name)))
            .collect()
    };
    let (system, strange) = match (&object, object.architecture()) {
        (object::File::Pe64(_), object::Architecture::X86_64) => {
            ("windows-x64", strange(OF_WINDOWS))
        }
        (object::File::Elf64(file), object::Architecture::X86_64) => {
            let newest = newest_glibc(file, program).map_err(wrong)?;
            if newest > OLDEST_GLIBC {
                return Err(format!(
                    "the program needs glibc {}.{}: build it in the container of docker/build-el9",
                    newest.0, newest.1
                ));
            }
            ("linux-x64", strange(OF_LINUX))
        }
        (object::File::MachO64(_), object::Architecture::Aarch64) => {
            let parts_of_macos = ["/usr/lib/", "/System/Library/"];
            let strange = libraries
                .iter()
                .filter(|name| !parts_of_macos.iter().any(|folder| name.starts_with(folder)));
            ("macos-arm64", strange.collect())
        }
        (_, other) => return Err(format!("a program for {other:?}, which is not supported")),
    };
    match libraries.is_empty() || !strange.is_empty() {
        true => Err(format!(
            "the program needs {strange:?}, which users may not have. If every supported system brings it, add it to the list in \
             package.rs"
        )),
        false => Ok(system),
    }
}

/// The newest version of glibc that a function of the program comes from.
fn newest_glibc(
    file: &object::read::elf::ElfFile64<'_>,
    program: &[u8],
) -> object::Result<(u32, u32)> {
    let endian = file.endian();
    let sections = file.elf_section_table();
    let mut newest = (0, 0);
    let Some((libraries, link)) = sections.gnu_verneed(endian, program)? else {
        return Ok(newest);
    };
    let strings = sections.strings(endian, program, link)?;
    for library in libraries {
        for version in library?.1 {
            let name = String::from_utf8_lossy(version?.name(endian, strings)?).into_owned();
            newest = newest.max(glibc_version(&name).unwrap_or_default());
        }
    }
    Ok(newest)
}

/// Reads such as "GLIBC_2.34" and "GLIBC_2.2.5".
fn glibc_version(name: &str) -> Option<(u32, u32)> {
    let mut parts = name.strip_prefix("GLIBC_")?.split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

/// The names in folders such as `C:\Users\name` or `/home/name`, which compilers leave in messages about errors.
fn names_of_people(program: &[u8]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for place in [&b"\\Users\\"[..], b"/Users/", b"/home/"] {
        for start in places_of(program, place) {
            let rest = &program[start + place.len()..];
            // Text in messages may have its backslashes doubled.
            let rest = rest.strip_prefix(b"\\").unwrap_or(rest);
            let is_of_name = |byte: &&u8| {
                byte.is_ascii_alphanumeric() || **byte >= 0x80 || b"._- ".contains(byte)
            };
            let length = rest.iter().take(100).take_while(is_of_name).count();
            let name = String::from_utf8_lossy(&rest[..length]).into_owned();
            // A folder follows the name. Otherwise it is a part of some text.
            let is_folder = (rest.get(length)).is_some_and(|byte| b"\\/".contains(byte));
            if is_folder && !name.is_empty() && !NOBODY.contains(&name.as_str()) {
                names.insert(name);
            }
        }
    }
    names
}

fn places_of(text: &[u8], part: &[u8]) -> Vec<usize> {
    let places = text.windows(part.len()).enumerate();
    (places.filter(|(_, window)| *window == part))
        .map(|(place, _)| place)
        .collect()
}

/// The licences and a short text that explains what the rest is.
fn put_texts(folder: &Path, line_end: &str) -> Result<(), String> {
    for (from, to) in [
        ("installer/portable.txt", "README.txt"),
        ("LICENSE-MIT", "LICENSE-MIT.txt"),
        ("LICENSE-APACHE", "LICENSE-APACHE.txt"),
        ("THIRD-PARTY.txt", "THIRD-PARTY.txt"),
    ] {
        let from = root().join(from);
        let text = fs::read_to_string(&from).map_err(|error| cannot("read", &from, &error))?;
        let mut text = text.replace("\r\n", "\n");
        if to == "README.txt" {
            text = text.replace("VERSION", VERSION);
        }
        let to = folder.join(to);
        fs::write(&to, text.replace('\n', line_end))
            .map_err(|error| cannot("write", &to, &error))?;
    }
    Ok(())
}

/// Laid out as `~/.local` and `/usr/local` are, so that it can be unpacked there.
fn put_for_linux(program: &Path, stage: &Path) -> Result<(), String> {
    let icons = "share/icons/hicolor";
    let doc = stage.join("share/doc/geotiffy");
    make_folder(&doc)?;
    put_texts(&doc, "\n")?;
    for (from, to) in [
        (program.to_owned(), "bin/geotiffy".to_owned()),
        (
            root().join("installer/linux/geotiffy.desktop"),
            "share/applications/geotiffy.desktop".to_owned(),
        ),
        (
            root().join("installer/linux/geotiffy.xml"),
            "share/mime/packages/geotiffy.xml".to_owned(),
        ),
        (
            root().join("assets/icon.png"),
            format!("{icons}/256x256/apps/geotiffy.png"),
        ),
        (
            root().join("assets/icon.svg"),
            format!("{icons}/scalable/apps/geotiffy.svg"),
        ),
    ] {
        let to = stage.join(to);
        make_folder(to.parent().expect("a file has a folder"))?;
        copy(&from, &to)?;
        let is_program = to.ends_with("bin/geotiffy");
        set_mode(&to, if is_program { 0o755 } else { 0o644 })?;
    }
    Ok(())
}

#[cfg(unix)]
fn set_mode(file: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(file, fs::Permissions::from_mode(mode))
        .map_err(|error| cannot("change", file, &error))
}

#[cfg(not(unix))]
fn set_mode(_: &Path, _: u32) -> Result<(), String> {
    Err("make the files for Linux on Linux: Windows cannot mark a file as a program".into())
}

fn make_installer(stage: &Path, result: &Path) -> Result<(), String> {
    let work = root().join("target/package/wix");
    make_folder(&work)?;
    let mut folders = Vec::new();
    for (name, sha256) in WIX {
        let path = format!("third_party/{name}.{WIX_VERSION}.nupkg");
        println!(
            "{}",
            fetch(&Download {
                url: format!(
                    "https://api.nuget.org/v3-flatcontainer/{name}/{WIX_VERSION}/{name}.{WIX_VERSION}.nupkg"
                ),
                path: path.clone(),
                sha256,
            })?
        );
        let folder = work.join(format!("{name}.{WIX_VERSION}"));
        if !folder.exists() {
            let unfinished = work.join(format!("{name}.part"));
            let _ = fs::remove_dir_all(&unfinished);
            make_folder(&unfinished)?;
            let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
            run(Command::new(Path::new(&windows).join("System32/tar.exe"))
                .arg("-xf")
                .arg(root().join(&path))
                .arg("-C")
                .arg(&unfinished))?;
            fs::rename(&unfinished, &folder)
                .map_err(|error| cannot("rename", &unfinished, &error))?;
        }
        folders.push(folder);
    }

    let licence = work.join("licence.rtf");
    let text = fs::read_to_string(root().join("LICENSE-MIT"))
        .map_err(|error| format!("cannot read LICENSE-MIT: {error}"))?;
    fs::write(&licence, rich_text(&text)).map_err(|error| cannot("write", &licence, &error))?;

    let given = |name: &str, value: &Path| format!("{name}={}", value.display());
    let portable = root().join("ignored/wix/dotnet/dotnet.exe");
    let dotnet = match portable.is_file() {
        true => portable,
        false => "dotnet".into(),
    };
    run(Command::new(dotnet)
        .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        .env("DOTNET_NOLOGO", "1")
        .arg(folders[0].join("tools/net8.0/any/wix.dll"))
        .args([
            "build",
            "-acceptEula",
            WIX_TERMS,
            "-arch",
            "x64",
            "-pdbtype",
            "none",
        ])
        .arg("-ext")
        .arg(folders[1].join("wixext7/WixToolset.UI.wixext.dll"))
        .args(["-d", &format!("Version={VERSION}")])
        .args(["-d", &given("Stage", stage)])
        .args(["-d", &given("Assets", &root().join("assets"))])
        .args(["-d", &given("Licence", &licence)])
        .arg("-intermediatefolder")
        .arg(work.join("between"))
        .arg("-out")
        .arg(result)
        .arg(root().join("installer/geotiffy.wxs")))?;
    println!("made {}", result.display());
    Ok(())
}

/// The licence as the page of the installer wants it.
fn rich_text(text: &str) -> String {
    let mut rich = String::from("{\\rtf1\\ansi\\deff0{\\fonttbl{\\f0 Segoe UI;}}\\f0\\fs18\n");
    let text = text.replace("\r\n", "\n");
    for paragraph in text.trim().split("\n\n") {
        for character in paragraph.replace('\n', " ").chars() {
            match character {
                '\\' | '{' | '}' => rich.extend(['\\', character]),
                character if character.is_ascii() => rich.push(character),
                // As a signed number of 16 bits, with a question mark for old programs.
                character => {
                    let mut units = [0; 2];
                    for unit in character.encode_utf16(&mut units) {
                        rich.push_str(&format!("\\u{}?", *unit as i16));
                    }
                }
            }
        }
        rich.push_str("\\par\\par\n");
    }
    rich.push('}');
    rich
}

fn target_of(stage: &Path) -> &Path {
    stage.parent().expect("a file has a folder")
}

fn make_folder(folder: &Path) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|error| cannot("create", folder, &error))
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    match fs::copy(from, to) {
        Ok(_) => Ok(()),
        Err(error) => Err(cannot("copy", from, &error)),
    }
}

fn cannot(what: &str, file: &Path, error: &std::io::Error) -> String {
    format!("cannot {what} {}: {error}", file.display())
}
