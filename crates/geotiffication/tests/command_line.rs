use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;
use test_files::Hiding;

fn geotiffication() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_geotiffication"));
    command.env_remove("PROJ_DATA").env_remove("PROJ_LIB");
    command
}

fn sample(name: &str) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    test_files::write(&path, "ZSTD");
    (folder, path)
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

/// Needs the coordinate database: without it there is no CRS name and no centre. The centre is as pyproj gives it.
fn assert_describes_the_sample(output: &Output) {
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!((output.status.code(), errors.as_ref()), (Some(0), ""));
    let text = stdout(output);
    for expected in [
        "300 x 200 pixels",
        "Compression ZSTD",
        "WGS 84 / UTM zone 31N (EPSG:32631)",
        "500000, 503000",
        "Float32, blocks of 128 x 128, nodata -9999",
        "longitude 3.019029, latitude 44.991443",
    ] {
        assert!(text.contains(expected), "no {expected:?} in\n{text}");
    }
}

#[test]
fn info_describes_a_file() {
    let (_folder, path) = sample("sample.tif");
    assert_describes_the_sample(&geotiffication().arg("info").arg(&path).output().unwrap());
}

#[test]
fn info_says_what_makes_pixels_see_through() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("hidden.tif");
    for (hiding, expected) in [
        (
            Hiding::Opacity,
            "Band 2      UInt16, blocks of 300 x 6, opacity",
        ),
        (Hiding::Mask, "Mask        marks pixels without data"),
    ] {
        test_files::write_half_hidden(&path, hiding);
        let output = geotiffication().arg("info").arg(&path).output().unwrap();
        let text = stdout(&output);
        assert!(text.lines().any(|line| line == expected), "{text}");
    }
}

#[test]
fn file_names_may_hold_spaces_and_any_alphabet() {
    let (_folder, path) = sample("Größe 高程 карта.tif");
    let output = geotiffication().arg("info").arg(&path).output().unwrap();
    assert_describes_the_sample(&output);
    assert!(stdout(&output).contains("Größe 高程 карта.tif"));
}

#[test]
fn a_broken_proj_database_named_by_the_environment_is_ignored() {
    let (_folder, path) = sample("sample.tif");
    let other_software = tempfile::tempdir().unwrap();
    fs::write(other_software.path().join("proj.db"), "not a database").unwrap();
    let output = geotiffication()
        .env("PROJ_DATA", other_software.path())
        .env("PROJ_LIB", other_software.path())
        .arg("info")
        .arg(&path)
        .output()
        .unwrap();
    assert_describes_the_sample(&output);
}

#[test]
fn a_broken_proj_database_in_the_current_folder_is_ignored() {
    let (folder, _path) = sample("sample.tif");
    fs::write(folder.path().join("proj.db"), "not a database").unwrap();
    let output = geotiffication()
        .current_dir(&folder)
        .args(["info", "sample.tif"])
        .output()
        .unwrap();
    assert_describes_the_sample(&output);
}

#[test]
fn a_file_that_cannot_be_read_gives_one_error_line_and_exit_code_1() {
    let folder = tempfile::tempdir().unwrap();
    let text_file = folder.path().join("notes.tif");
    fs::write(&text_file, "just some text").unwrap();
    for path in [text_file.as_path(), Path::new("does-not-exist.tif")] {
        let output = geotiffication().arg("info").arg(path).output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(stdout(&output), "");
        assert!(
            errors.starts_with("error: cannot open") && errors.lines().count() == 1,
            "{errors}"
        );
    }
}

#[test]
fn a_wrong_command_line_gives_exit_code_2() {
    for arguments in [
        &["info"][..],
        &["nonsense"],
        &["info", "a.tif", "--nonsense"],
    ] {
        assert_eq!(
            geotiffication()
                .args(arguments)
                .output()
                .unwrap()
                .status
                .code(),
            Some(2)
        );
    }
}
