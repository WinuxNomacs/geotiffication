use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;
use test_files::Hiding;

fn geotiffy() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_geotiffy"));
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
        "Compression   ZSTD",
        "WGS 84 / UTM zone 31N (EPSG:32631)",
        "West, east    500000, 503000",
        "South, north  4981000, 4983000",
        "Float32, blocks of 128 x 128, nodata -9999",
        "longitude 3.019029, latitude 44.991443",
    ] {
        assert!(text.contains(expected), "no {expected:?} in\n{text}");
    }
}

#[test]
fn info_describes_a_file() {
    let (_folder, path) = sample("sample.tif");
    assert_describes_the_sample(&geotiffy().arg("info").arg(&path).output().unwrap());
}

#[test]
fn info_gives_scripts_the_same_facts_as_json() {
    let (_folder, path) = sample("sample.tif");
    let output = geotiffy()
        .args(["info", "--json"])
        .arg(&path)
        .output()
        .unwrap();
    let mut found: Value = serde_json::from_slice(&output.stdout).unwrap();
    let centre = found["placement"]["centre"].take();
    assert!((centre["longitude"].as_f64().unwrap() - 3.019_029).abs() < 1e-6);
    assert!((centre["latitude"].as_f64().unwrap() - 44.991_443).abs() < 1e-6);
    assert_eq!(
        (&centre["accuracy"], &centre["missing_grid"]),
        (&json!(0.0), &json!(null))
    );
    let expected = json!({
        "file": path.display().to_string(),
        "format": "GeoTIFF",
        "file_size": fs::metadata(&path).unwrap().len(),
        "width": 300,
        "height": 200,
        "compression": "ZSTD",
        "crs": { "name": "WGS 84 / UTM zone 31N", "epsg": 32631 },
        "placement": {
            "west": 500000.0,
            "south": 4981000.0,
            "east": 503000.0,
            "north": 4983000.0,
            "pixel_width": 10.0,
            "pixel_height": 10.0,
            "centre": null,
        },
        "bands": [{
            "type": "Float32",
            "name": null,
            "unit": null,
            "scale": 1.0,
            "offset": 0.0,
            "nodata": -9999.0,
            "block_width": 128,
            "block_height": 128,
            "overviews": 0,
            "opacity": false,
        }],
        "mask": false,
        "metadata": {},
    });
    assert_eq!(found, expected);
}

#[test]
fn info_describes_points_lines_and_polygons() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Points.GeoJSON");
    let text = r#"{"type": "FeatureCollection", "features": [
        {"type": "Feature", "properties": {"code": "GCP", "number": 1},
         "geometry": {"type": "Point", "coordinates": [3, 45, 12.5]}},
        {"type": "Feature", "properties": {"code": "GCP", "number": 2},
         "geometry": {"type": "Point", "coordinates": [4, 46, 10]}},
        {"type": "Feature", "properties": {"code": null, "number": 3}, "geometry": null}]}"#;
    fs::write(&path, text).unwrap();
    let run = |arguments: &[&str]| {
        let output = geotiffy().args(arguments).arg(&path).output().unwrap();
        assert!(output.status.success());
        stdout(&output)
    };
    let mut found: Value = serde_json::from_str(&run(&["info", "--json"])).unwrap();
    assert!(
        found["crs"].take()["name"]
            .as_str()
            .unwrap()
            .starts_with("WGS 84")
    );
    let expected = json!({
        "file": path.display().to_string(),
        "format": "GeoJSON",
        "file_size": text.len(),
        "crs": null,
        "extent": { "west": 3.0, "south": 45.0, "east": 4.0, "north": 46.0 },
        "features": 3,
        "points": 2,
        "lines": 0,
        "polygons": 0,
        "without_place": 1,
        "corners": 2,
        "heights": { "lowest": 10.0, "highest": 12.5 },
        "columns": [
            { "name": "code", "type": "text" },
            { "name": "number", "type": "whole number" },
        ],
    });
    assert_eq!(found, expected);
    let text = run(&["info"]);
    for line in [
        "Features      3",
        "  Points      2",
        "  Nowhere     1",
        "Heights       10 to 12.5",
        "Column 2      number, whole numbers",
    ] {
        assert!(text.lines().any(|it| it == line), "{text}");
    }
    assert!(!text.contains("Polygons"), "{text}");
}

#[test]
fn info_says_what_makes_pixels_see_through() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("hidden.tif");
    for (hiding, expected) in [
        (
            Hiding::Opacity,
            "Band 2        UInt16, blocks of 300 x 6, opacity",
        ),
        (Hiding::Mask, "Mask          marks pixels without data"),
    ] {
        test_files::write_half_hidden(&path, hiding);
        let output = geotiffy().arg("info").arg(&path).output().unwrap();
        let text = stdout(&output);
        assert!(text.lines().any(|line| line == expected), "{text}");
    }
}

#[test]
fn file_names_may_hold_spaces_and_any_alphabet() {
    let (_folder, path) = sample("Größe 高程 карта.tif");
    let output = geotiffy().arg("info").arg(&path).output().unwrap();
    assert_describes_the_sample(&output);
    assert!(stdout(&output).contains("Größe 高程 карта.tif"));
}

#[test]
fn a_broken_proj_database_named_by_the_environment_is_ignored() {
    let (_folder, path) = sample("sample.tif");
    let other_software = tempfile::tempdir().unwrap();
    fs::write(other_software.path().join("proj.db"), "not a database").unwrap();
    let output = geotiffy()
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
    let output = geotiffy()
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
        let output = geotiffy().arg("info").arg(path).output().unwrap();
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
        &["nonsense", "a.tif"],
        &["info", "a.tif", "--nonsense"],
    ] {
        assert_eq!(
            geotiffy().args(arguments).output().unwrap().status.code(),
            Some(2)
        );
    }
}

fn run(arguments: &[&str], file: &Path) -> Output {
    geotiffy().args(arguments).arg(file).output().unwrap()
}

#[test]
fn stats_describes_each_band_and_gives_the_same_as_json() {
    let (_folder, path) = sample("sample.tif");
    // Each pixel is (3x + 7y) / 4, so the last one is the highest and the mean lies halfway.
    let text = stdout(&run(&["stats"], &path));
    for expected in [
        "Band 1\n",
        "  Pixels with data    60000 of 60000 (100.00%)\n",
        "  Lowest              0\n",
        "  Highest             572.5\n",
    ] {
        assert!(text.contains(expected), "no {expected:?} in\n{text}");
    }
    let found: Value = serde_json::from_slice(&run(&["stats", "--json"], &path).stdout).unwrap();
    let band = &found["bands"][0];
    assert_eq!(band["pixels"], 60_000);
    assert_eq!(band["pixels_with_data"], 60_000);
    assert_eq!(band["highest"], 572.5);
    assert!((band["mean"].as_f64().unwrap() - 286.25).abs() < 1e-9);
    assert!(band["standard_deviation"].as_f64().unwrap() > 0.0);
}

#[test]
fn stats_counts_pixels_in_steps_and_by_value() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("codes.tif");
    test_files::write_codes(&path, 300, 200);
    let options = ["stats", "--histogram", "2", "--values"];
    let text = stdout(&run(&options, &path));
    for expected in [
        "  10                  59999\n",
        "  43.5                1\n",
        "  77                  1               100.080\n",
    ] {
        assert!(text.contains(expected), "no {expected:?} in\n{text}");
    }
    let output = run(&["stats", "--histogram=2", "--values", "--json"], &path);
    let found: Value = serde_json::from_slice(&output.stdout).unwrap();
    let band = &found["bands"][0];
    assert_eq!(band["histogram"]["edges"], json!([10.0, 43.5, 77.0]));
    assert_eq!(band["histogram"]["pixels"], json!([59_999, 1]));
    assert_eq!(band["values"][1]["value"], 30.0);
    assert_eq!(band["values"][1]["pixels"], 29_800);
    assert_eq!(band["area_in_square_metres"], true);
    let area = band["values"][1]["area"].as_f64().unwrap();
    assert!((area / 2_980_000.0 - 1.0).abs() < 1e-3, "{area}");

    test_files::write_nothing(&path);
    let output = run(&["stats", "--histogram=2", "--json"], &path);
    let found: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(found["bands"][0]["histogram"], Value::Null);
    let wrong = run(&["stats", "--histogram=0"], &path);
    assert_eq!(wrong.status.code(), Some(2));
}

#[test]
fn profile_gives_the_values_along_a_line() {
    let (_folder, path) = sample("sample.tif");
    // Along the first row, from a pixel to the left of it.
    let line = "--line=499995,4982995,500025,4982995";
    let text = stdout(&run(&["profile", line], &path));
    let expected = "Metres          Value\n\
                    0.000           no data\n\
                    10.004          0\n\
                    20.008          0.75\n\
                    30.012          1.5\n";
    assert_eq!(text, expected);
    let csv = stdout(&run(&["profile", line, "--csv"], &path));
    assert!(
        csv.starts_with("distance,x,y,value\n0,499995,4982995,\n"),
        "{csv}"
    );
    let output = run(&["profile", line, "--json"], &path);
    let found: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(found["distance_in_metres"], true);
    assert_eq!(found["points"][0]["value"], Value::Null);
    assert_eq!(found["points"][3]["value"], 1.5);
    assert_eq!(found["points"][3]["x"], 500_025.0);

    // 3 degrees east lies on the left edge.
    let degrees = [
        "profile",
        "--line",
        "3.0005,44.999,3.001,44.999",
        "--line-crs=4326",
    ];
    let csv = stdout(&run(&[&degrees[..], &["--csv"]].concat(), &path));
    assert!(
        csv.lines().count() > 3 && !csv.lines().any(|row| row.ends_with(',')),
        "{csv}"
    );

    assert_eq!(
        run(&["profile", "--line=1,2,3"], &path).status.code(),
        Some(2)
    );
    let wrong = run(&["profile", line, "--band=2"], &path);
    assert_eq!(wrong.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&wrong.stderr).trim_end(),
        "error: there is no band 2"
    );
}

#[test]
fn validate_tells_a_script_about_damage_by_its_exit_code() {
    let (_folder, path) = sample("sample.tif");
    let output = run(&["validate"], &path);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "No damage found in 6 blocks\n");

    test_files::damage_pixels(&path);
    let output = run(&["validate"], &path);
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout(&output).starts_with("Damaged: band 1, "));
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(errors.trim_end(), "error: 1 of 6 blocks are damaged");

    let output = run(&["validate", "--json"], &path);
    assert_eq!(output.status.code(), Some(1));
    let found: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        (&found["blocks"], &found["damaged"]),
        (&json!(6), &json!(1))
    );
    assert_eq!(found["damage"][0]["band"], 1);
}

#[test]
fn convert_writes_what_was_asked_for_and_replaces_nothing_unasked() {
    let (folder, path) = sample("sample.tif");
    let result = folder.path().join("result.tif");
    let convert = |extra: &[&str]| {
        let mut command = geotiffy();
        command.arg("convert").args([&path, &result]).args(extra);
        command.output().unwrap()
    };
    let output = convert(&["--compression", "lzw", "--layout", "cog"]);
    let errors = String::from_utf8_lossy(&output.stderr);
    // Nothing is printed: progress only appears in a terminal.
    assert_eq!((output.status.code(), errors.as_ref()), (Some(0), ""));
    assert_eq!(stdout(&output), "");
    assert!(stdout(&run(&["info"], &result)).contains("Compression   LZW"));

    assert_eq!(convert(&[]).status.code(), Some(1));
    assert!(stdout(&run(&["info"], &result)).contains("Compression   LZW"));
    assert_eq!(convert(&["--overwrite"]).status.code(), Some(0));
    assert!(stdout(&run(&["info"], &result)).contains("Compression   DEFLATE"));
}

#[test]
fn convert_changes_the_area_grid_bands_and_numbers() {
    let (folder, path) = sample("sample.tif");
    let result = folder.path().join("result.tif");
    let convert = |source: &Path, options: &str| {
        let mut command = geotiffy();
        command.arg("convert").args([source, &result]);
        command.arg("--overwrite").args(options.split_whitespace());
        command.output().unwrap()
    };
    let info = |source: &Path, options: &str| {
        let output = convert(source, options);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert_eq!((output.status.code(), errors.as_ref()), (Some(0), ""));
        let output = run(&["info", "--json"], &result);
        serde_json::from_str::<serde_json::Value>(&stdout(&output)).unwrap()
    };

    let about = info(
        &path,
        "--area 500200,4981000,501200,4982500 --numbers uint8 --fit stretch --range 0,400 --compression jpeg --quality 75",
    );
    assert_eq!(
        (&about["width"], &about["height"]),
        (&100.into(), &150.into())
    );
    assert_eq!(about["bands"][0]["type"], "Byte");
    assert!(about["compression"].as_str().unwrap().contains("JPEG"));

    let about = info(
        &path,
        "--area 3,44.99,3.01,45 --area-crs 4326 --crs EPSG:3857 --pixel-size 50 --resampling cubic --layout cog --compression lerc --tolerance 0.1",
    );
    assert_eq!(about["crs"]["epsg"], 3857);
    assert_eq!(about["placement"]["pixel_width"], 50.0);
    // A hundredth of a degree at the equator is 1113 m.
    assert_eq!(about["width"], 23);

    let bands = folder.path().join("bands.tif");
    test_files::write_satellite(&bands);
    let about = info(&bands, "--bands 4,2");
    assert_eq!(about["bands"].as_array().unwrap().len(), 2);
    // Band n holds 1000 n plus the column.
    let stats = run(&["stats", "--json"], &result);
    let stats: serde_json::Value = serde_json::from_str(&stdout(&stats)).unwrap();
    assert_eq!(
        (&stats["bands"][0]["lowest"], &stats["bands"][1]["lowest"]),
        (&4000.0.into(), &2000.0.into())
    );

    let square =
        r#"{"type": "Polygon", "coordinates": [[[3, 45], [3.01, 45], [3.01, 44.99], [3, 45]]]}"#;
    let file = folder.path().join("square.json");
    fs::write(&file, square).unwrap();
    let about = info(&path, &format!("--polygons {}", file.display()));
    // A hundredth of a degree of longitude at 45 degrees north is 787 m, in pixels of 10 m.
    let width = about["width"].as_u64().unwrap();
    assert!((75..=85).contains(&width), "{width}");

    for (options, code, reason) in [
        ("--quality 50", 2, "--compression jpeg"),
        ("--tolerance 1", 2, "--compression lerc"),
        ("--compression lerc", 2, "--tolerance"),
        ("--range 1,2", 2, "--fit stretch"),
        ("--fit stretch --numbers uint8 --range 2,1", 2, "lower one"),
        ("--area 1,2,3", 2, "4 numbers"),
        ("--crs wgs84", 2, "a code is a number"),
        ("--crs 999999", 1, "EPSG:999999"),
        ("--numbers uint8", 1, "do not fit"),
        ("--polygons missing.json", 1, "missing.json"),
    ] {
        let output = convert(&path, options);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(code), "{options}: {errors}");
        assert!(errors.contains(reason), "{options}: {errors}");
    }
}

#[test]
fn info_and_convert_say_how_accurate_a_change_of_datum_is() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("brazil.tif");
    // SAD69, whose grid is not built in. The figures are those of the EPSG register.
    test_files::write_hills(&path, 4618, (-50.0, -20.0), (0.0001, -0.0001));
    let about: Value = serde_json::from_str(&stdout(&run(&["info", "--json"], &path))).unwrap();
    let centre = &about["placement"]["centre"];
    let grid = json!({ "name": "br_ibge_SAD69_003.tif", "accuracy": 2.0 });
    assert_eq!(
        (&centre["accuracy"], &centre["missing_grid"]),
        (&json!(5.0), &grid)
    );
    let said = "Places can be off by about 5 m. With the correction grid br_ibge_SAD69_003.tif, which this program does not have, it would be about 2 m.";
    assert!(stdout(&run(&["info"], &path)).contains(said));

    let result = folder.path().join("result.tif");
    let convert = |crs: &str| {
        let mut command = geotiffy();
        command.arg("convert").args([&path, &result]);
        let output = command
            .args(["--overwrite", "--crs", crs])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0));
        String::from_utf8(output.stderr)
            .unwrap()
            .trim_end()
            .to_owned()
    };
    assert_eq!(convert("4326"), format!("note: {said}"));
    // Within the same datum.
    assert_eq!(convert("29192"), "");
}

fn unfinished(folder: &Path) -> Option<PathBuf> {
    let mut entries = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path());
    entries.find(|path| path.to_string_lossy().contains("geotiffy-unfinished-"))
}

/// Starts converting a large file over an old result, and returns once the writing has begun.
fn converting(folder: &Path, prepare: fn(&mut Command)) -> Child {
    let (source, result) = (folder.join("large.tif"), folder.join("result.tif"));
    test_files::write_large(&source);
    fs::write(&result, "old").unwrap();
    let mut command = geotiffy();
    command
        .arg("convert")
        .args([&source, &result])
        .arg("--overwrite");
    prepare(&mut command);
    let mut child = command.spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while unfinished(folder).is_none() {
        assert!(Instant::now() < deadline, "nothing was written");
        assert_eq!(child.try_wait().unwrap(), None, "ended before writing");
        std::thread::sleep(Duration::from_millis(1));
    }
    child
}

#[test]
fn a_killed_program_leaves_the_old_result_and_the_next_run_works() {
    let folder = tempfile::tempdir().unwrap();
    let mut child = converting(folder.path(), |_| ());
    child.kill().unwrap();
    child.wait().unwrap();
    let result = folder.path().join("result.tif");
    assert_eq!(fs::read(&result).unwrap(), b"old");
    assert!(unfinished(folder.path()).is_some(), "it ended by itself");
    let output = geotiffy()
        .arg("convert")
        .args([&folder.path().join("large.tif"), &result])
        .arg("--overwrite")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn ctrl_c_removes_the_unfinished_file_and_gives_exit_code_130() {
    let folder = tempfile::tempdir().unwrap();
    let child = converting(folder.path(), in_own_group);
    interrupt(&child);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(130));
    assert_eq!(unfinished(folder.path()), None);
    let result = folder.path().join("result.tif");
    assert_eq!(fs::read(result).unwrap(), b"old");
}

#[cfg(unix)]
fn in_own_group(_: &mut Command) {}

#[cfg(unix)]
fn interrupt(child: &Child) {
    // SAFETY: only sends a signal, to the child this test started and has not yet waited for.
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGINT) }, 0);
}

/// Windows sends console events to a group, which must not be the one the tests run in.
#[cfg(windows)]
fn in_own_group(command: &mut Command) {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
    command.creation_flags(CREATE_NEW_PROCESS_GROUP);
}

/// Ctrl+Break, which the program treats as Ctrl+C: Windows does not pass Ctrl+C to a single group.
#[cfg(windows)]
fn interrupt(child: &Child) {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent};
    // SAFETY: only sends an event, to the group of the child this test started and has not yet waited for.
    let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, child.id()) };
    assert_ne!(sent, 0, "{}", std::io::Error::last_os_error());
}

/// Stands in for a full disk: the system refuses to let any file grow beyond 1 MB.
#[cfg(unix)]
#[test]
fn a_full_disk_is_one_error_line_and_leaves_no_trace() {
    let folder = tempfile::tempdir().unwrap();
    let (source, result) = (
        folder.path().join("large.tif"),
        folder.path().join("result.tif"),
    );
    test_files::write_large(&source);
    fs::write(&result, "old").unwrap();
    let output = Command::new("bash")
        .args([
            "-c",
            "trap '' XFSZ; ulimit -f 1024; exec \"$0\" convert \"$1\" \"$2\" --overwrite",
        ])
        .arg(env!("CARGO_BIN_EXE_geotiffy"))
        .args([&source, &result])
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{errors}");
    assert!(
        errors.starts_with("error: ") && errors.lines().count() == 1,
        "{errors}"
    );
    assert!(errors.contains("File too large"), "{errors}");
    assert_eq!(unfinished(folder.path()), None);
    assert_eq!(fs::read(&result).unwrap(), b"old");
}

fn size_of_png(file: &Path) -> (u32, u32) {
    let bytes = fs::read(file).unwrap();
    assert_eq!(&bytes[1..4], b"PNG");
    let number = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    (number(16), number(20))
}

#[test]
fn picture_draws_a_file_in_the_style_it_is_given_or_that_is_kept_beside_it() {
    let (folder, path) = sample("sample.tif");
    let at = |name: &str| folder.path().join(name);
    let draw = |result: &str, more: &[&str]| {
        let mut command = geotiffy();
        command.arg("picture").arg(&path).arg(at(result)).args(more);
        let output = command.output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code(), errors)
    };
    assert_eq!(draw("first.png", &[]), (Some(0), String::new()));
    assert_eq!(size_of_png(&at("first.png")), (300, 200));
    assert_eq!(draw("small.png", &["--size", "30"]).0, Some(0));
    assert_eq!(size_of_png(&at("small.png")), (30, 20));

    let relief = r#"{"geotiffy_style": 1, "show": {"relief": {"band": 1, "light": {"direction": 315, "height": 45, "exaggeration": 1}}}}"#;
    let style = at("relief.style.json");
    fs::write(&style, relief).unwrap();
    let style = style.to_str().unwrap();
    assert_eq!(draw("given.png", &["--style", style]).0, Some(0));
    fs::write(at("sample.tif.style.json"), relief).unwrap();
    assert_eq!(draw("beside.png", &[]).0, Some(0));
    let read = |name: &str| fs::read(at(name)).unwrap();
    assert_ne!(read("given.png"), read("first.png"));
    assert_eq!(read("given.png"), read("beside.png"));

    let (code, errors) = draw("given.png", &[]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("exists already"), "{errors}");
    assert_eq!(draw("given.png", &["--overwrite"]).0, Some(0));
    assert_eq!(draw("no.png", &["--size", "0"]).0, Some(2));

    fs::write(at("sample.tif.style.json"), "{").unwrap();
    let (code, errors) = draw("no.png", &[]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("sample.tif.style.json"), "{errors}");
    let (code, errors) = draw("no.png", &["--style", "nowhere.json"]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("nowhere.json"), "{errors}");
    let other = relief.replace("\"band\": 1", "\"band\": 2");
    fs::write(style, other).unwrap();
    let (code, errors) = draw("no.png", &["--style", style]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("band 2"), "{errors}");
    assert!(!at("no.png").exists());
}

#[test]
fn picture_draws_a_vector_file_whole_in_its_own_coordinate_system() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let square = r#"{"type": "FeatureCollection", "features": [{"type": "Feature", "properties": {}, "geometry":
        {"type": "Polygon", "coordinates": [[[3.0, 45.0], [3.03, 45.0], [3.03, 45.02], [3.0, 45.02], [3.0, 45.0]]]}}]}"#;
    fs::write(at("square.geojson"), square).unwrap();
    let outline = [(500.0, 100.0), (700.0, 100.0), (700.0, 200.0)];
    test_files::write_shapefile(&at("nowhere.shp"), &[&outline], None);
    let draw = |arguments: &[&str]| {
        let mut command = geotiffy();
        command
            .arg("picture")
            .args(arguments)
            .current_dir(folder.path());
        let output = command.output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code(), errors)
    };
    assert_eq!(
        draw(&["square.geojson", "square.png", "--size", "300"]),
        (Some(0), String::new())
    );
    // Three to two, in a margin of 4 pixels that holds the outer half of the outline, and would hold that of points.
    assert_eq!(size_of_png(&at("square.png")), (300, 203));
    // A fill that lets what is below show through, inside an outline that hides more.
    let (width, _, rgba) = pixels(&at("square.png"));
    let opacity = |x: usize, y: usize| rgba[(y * width + x) * 4 + 3];
    let outline = (0..width).map(|x| opacity(x, 100)).max().unwrap();
    assert!(opacity(150, 100) > 0 && outline > opacity(150, 100));
    // The outline is whole: nothing of it lies on the edge of the picture, and it is as strong at the left as anywhere.
    assert_eq!((opacity(0, 100), opacity(299, 100)), (0, 0));
    assert_eq!((2..7).map(|x| opacity(x, 100)).max(), Some(outline));
    assert!(outline > 190, "{outline}");
    // A file that names no coordinate system is drawn by its numbers.
    assert_eq!(
        draw(&["nowhere.shp", "nowhere.png", "--size", "100"]).0,
        Some(0)
    );
    assert_eq!(size_of_png(&at("nowhere.png")), (100, 54));

    let (code, errors) = draw(&["square.geojson", "no.png", "--style", "look.json"]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("--style is for a raster only"), "{errors}");
    let (code, errors) = draw(&["square.geojson", "square.geojson", "--overwrite"]);
    assert_eq!(code, Some(1), "{errors}");
    assert!(fs::read_to_string(at("square.geojson")).unwrap() == square);
    let (code, errors) = draw(&["gone.geojson", "no.png"]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("gone.geojson"), "{errors}");
    let (code, errors) = draw(&["nowhere.shp", "no.png", "--basemap", "openstreetmap"]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("coordinate system"), "{errors}");
    assert!(!at("no.png").exists());
}

#[test]
fn picture_of_a_large_file_names_the_command_that_makes_it_sharp() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("survey.tif");
    test_files::write_survey(&path);
    let run = |arguments: &[&str]| {
        let mut command = geotiffy();
        command.args(arguments).current_dir(folder.path());
        let output = command.output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(0), "{errors}");
        errors
    };
    let errors = run(&["picture", "survey.tif", "rough.png"]);
    assert!(
        errors.contains("`geotiffy overviews` builds them"),
        "{errors}"
    );
    run(&["overviews", "survey.tif"]);
    assert_eq!(run(&["picture", "survey.tif", "sharp.png"]), "");
}

#[test]
fn picture_draws_a_project_with_the_styles_of_its_layers() {
    let (folder, path) = sample("sample.tif");
    let at = |name: &str| folder.path().join(name);
    let draw = |source: &Path, result: &str, more: &[&str]| {
        let mut command = geotiffy();
        command
            .arg("picture")
            .arg(source)
            .arg(at(result))
            .args(more);
        let output = command.output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code(), errors)
    };
    let relief = json!({"geotiffy_style": 1, "show": {"relief": {"band": 1, "light": {"direction": 315, "height": 45, "exaggeration": 1}}}});
    fs::write(at("relief.style.json"), relief.to_string()).unwrap();
    let style = at("relief.style.json");
    assert_eq!(
        draw(&path, "file.png", &["--style", style.to_str().unwrap()]).0,
        Some(0)
    );
    let project = json!({
        "geotiffy_project": 1,
        "crs": null,
        "view": null,
        "layers": [{"file": "sample.tif", "name": "Sample", "shown": true, "opacity": 1.0, "style": relief}],
    });
    let file = at("map.GEOTIFFY");
    fs::write(&file, project.to_string()).unwrap();
    assert_eq!(draw(&file, "project.png", &[]), (Some(0), String::new()));
    let read = |name: &str| fs::read(at(name)).unwrap();
    assert_eq!(read("project.png"), read("file.png"));
    let (code, errors) = draw(&file, "sample.tif", &["--overwrite"]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("sample.tif"), "{errors}");

    let (code, errors) = draw(&file, "no.png", &["--style", style.to_str().unwrap()]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("--style is for a file only"), "{errors}");
    fs::write(&file, "{").unwrap();
    let (code, errors) = draw(&file, "no.png", &[]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("cannot open the project"), "{errors}");
    fs::write(&file, project.to_string().replace("sample.tif", "gone.tif")).unwrap();
    let (code, errors) = draw(&file, "no.png", &[]);
    assert_eq!(code, Some(1));
    assert!(
        errors.contains("cannot draw") && errors.contains("gone.tif"),
        "{errors}"
    );
    assert!(!at("no.png").exists());
}

#[test]
fn merge_stack_fill_and_overviews_make_what_they_say() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    let run = |arguments: &[&str]| {
        let output = geotiffy().args(arguments).output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code(), errors)
    };
    let info = |name: &str| -> Value {
        let mut command = geotiffy();
        let output = command
            .args(["info", &at(name), "--json"])
            .output()
            .unwrap();
        serde_json::from_str(&stdout(&output)).unwrap()
    };
    let (left, right) = (at("left.tif"), at("right.tif"));
    test_files::write_hills(
        Path::new(&left),
        32631,
        (500_000.0, 4_983_000.0),
        (10.0, -10.0),
    );
    test_files::write_hills(
        Path::new(&right),
        32631,
        (503_050.0, 4_983_000.0),
        (10.0, -10.0),
    );

    let (merged, stacked, filled) = (at("merged.tif"), at("stacked.tif"), at("filled.tif"));
    assert_eq!(
        run(&["merge", &left, &right, &merged]),
        (Some(0), String::new())
    );
    assert_eq!(
        (&info("merged.tif")["width"], &info("merged.tif")["height"]),
        (&json!(605), &json!(200))
    );
    let stack = ["stack", &left, &right, &stacked, "--compression", "zstd"];
    assert_eq!(run(&stack), (Some(0), String::new()));
    assert_eq!(info("stacked.tif")["bands"].as_array().unwrap().len(), 2);
    assert_eq!(info("stacked.tif")["compression"], "ZSTD");

    // Between the two lies a gap of 5 pixels.
    let pixels_with_data = |name: &str| {
        let mut command = geotiffy();
        let output = command
            .args(["stats", &at(name), "--json"])
            .output()
            .unwrap();
        let stats: Value = serde_json::from_str(&stdout(&output)).unwrap();
        stats["bands"][0]["pixels_with_data"].as_u64().unwrap()
    };
    assert_eq!(pixels_with_data("merged.tif"), 600 * 200);
    assert_eq!(
        run(&["fill", &merged, &filled, "--distance", "1"]),
        (Some(0), String::new())
    );
    assert_eq!(pixels_with_data("filled.tif"), 602 * 200);
    assert_eq!(run(&["fill", &merged, &filled, "--overwrite"]).0, Some(0));
    assert_eq!(pixels_with_data("filled.tif"), 605 * 200);
    let plain = fs::read(&filled).unwrap();
    let smooth = run(&["fill", &merged, &filled, "--overwrite", "--smooth", "3"]);
    assert_eq!(smooth, (Some(0), String::new()));
    assert_eq!(pixels_with_data("filled.tif"), 605 * 200);
    assert!(fs::read(&filled).unwrap() != plain);
    let (code, errors) = run(&["fill", &merged, &filled, "--overwrite", "--smooth", "0"]);
    assert!(
        code == Some(1) && errors.contains("from 1 to 50"),
        "{errors}"
    );

    assert_eq!(run(&["overviews", &merged]), (Some(0), String::new()));
    assert_eq!(info("merged.tif")["bands"][0]["overviews"], 1);
    let (code, errors) = run(&["overviews", &merged]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("exists already"), "{errors}");
    assert_eq!(run(&["overviews", &merged, "--overwrite"]).0, Some(0));

    // Without a name for the result, the last source would be taken for it.
    let (code, errors) = run(&["merge", &left, &right, &merged]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("exists already"), "{errors}");
    assert_eq!(run(&["merge", &left, &at("new.tif")]).0, Some(2));
    let (code, errors) = run(&["stack", &left, &at("nowhere.tif"), &at("new.tif")]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("nowhere.tif"), "{errors}");
    assert!(!Path::new(&at("new.tif")).exists());
}

#[test]
fn calculate_reclassify_and_sieve_make_what_they_say() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    let run = |arguments: &[&str]| {
        let output = geotiffy().args(arguments).output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code(), errors)
    };
    let done = (Some(0), String::new());
    // The values of a file and how many pixels have them.
    let counted = |name: &str| {
        let mut command = geotiffy();
        let output = command
            .args(["stats", &at(name), "--values", "--json"])
            .output()
            .unwrap();
        let stats: Value = serde_json::from_slice(&output.stdout).unwrap();
        let values = stats["bands"][0]["values"].as_array().unwrap().clone();
        let pair = |it: &Value| {
            (
                it["value"].as_f64().unwrap(),
                it["pixels"].as_u64().unwrap(),
            )
        };
        values.iter().map(pair).collect::<Vec<_>>()
    };
    let (a, b) = (at("dsm.tif"), at("dtm.tif"));
    test_files::write_numbers(Path::new(&a), (4, 1), &[5.0_f32, 6.0, 7.0, 8.0]);
    test_files::write_numbers(Path::new(&b), (4, 1), &[1.0_f32, 1.0, 1.0, 9.0]);

    for (formula, expected) in [
        ("A - B", [(-1.0, 1), (4.0, 1), (5.0, 1), (6.0, 1)]),
        (
            "-dsm + \"dtm@1\"",
            [(-6.0, 1), (-5.0, 1), (-4.0, 1), (1.0, 1)],
        ),
    ] {
        let arguments = ["calculate", formula, &a, &b, &at("new.tif"), "--overwrite"];
        assert_eq!(run(&arguments), done);
        assert_eq!(counted("new.tif"), expected);
    }
    let arguments = ["calculate", "A > B", &a, &b, &at("mask.tif")];
    assert_eq!(run(&arguments), done);
    assert_eq!(counted("mask.tif"), [(0.0, 1), (1.0, 3)]);
    let (code, errors) = run(&["calculate", "A + ", &a, &at("no.tif")]);
    let expected =
        "error: the formula is wrong at character 5: a value is missing before the end\n";
    assert_eq!((code, errors.as_str()), (Some(1), expected));
    let (code, errors) = run(&["calculate", "A - B", &a, &at("no.tif")]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("no file is called B"), "{errors}");

    let new = at("classes.tif");
    let reclassify = ["reclassify", &a, &new, "--overwrite"];
    let with = |more: &[&str]| run(&[&reclassify[..], more].concat());
    assert_eq!(with(&["--row", ",6,-1", "--row", "6,7,2"]), done);
    assert_eq!(
        counted("classes.tif"),
        [(-1.0, 1), (2.0, 1), (7.0, 1), (8.0, 1)]
    );
    let rows = ["--row", "7,,nodata", "--row", "5,5,1", "--others", "nodata"];
    assert_eq!(with(&rows), done);
    assert_eq!(counted("classes.tif"), [(1.0, 1)]);
    let table = at("table.csv");
    fs::write(&table, "from,to,new\n0,7,1\n7,9,2\n").unwrap();
    assert_eq!(with(&["--table", &table]), done);
    assert_eq!(counted("classes.tif"), [(1.0, 2), (2.0, 2)]);
    // One way to say it, and only one.
    for wrong in [
        &[][..],
        &["--row", "1,2,3", "--table", &table],
        &["--row", "a,b,c"],
    ] {
        assert_eq!(with(wrong).0, Some(2), "{wrong:?}");
    }
    let (code, errors) = with(&["--row", "0,9,1", "--row", "5,6,2"]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("rows 1 and 2"), "{errors}");

    let codes = at("codes.tif");
    test_files::write_codes(Path::new(&codes), 60, 10);
    let sieved = at("sieved.tif");
    assert_eq!(run(&["sieve", &codes, &sieved, "--smallest", "5"]), done);
    assert_eq!(counted("codes.tif"), [(10.0, 309), (30.0, 290), (77.0, 1)]);
    assert_eq!(counted("sieved.tif"), [(10.0, 310), (30.0, 290)]);
    assert_eq!(run(&["sieve", &codes, &at("no.tif")]).0, Some(2));
    assert!(!Path::new(&at("no.tif")).exists());
}

#[test]
fn terrain_colours_and_contours_make_what_they_say() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    let run = |arguments: &[&str]| {
        let output = geotiffy().args(arguments).output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code(), errors)
    };
    let done = (Some(0), String::new());
    let stats = |name: &str| -> Value {
        let mut command = geotiffy();
        let output = command
            .args(["stats", &at(name), "--json"])
            .output()
            .unwrap();
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let highest = |name: &str| stats(name)["bands"][0]["highest"].as_f64().unwrap();
    let hills = at("hills.tif");
    let corner = (500_000.0, 4_983_000.0);
    test_files::write_hills(Path::new(&hills), 32631, corner, (10.0, -10.0));

    for what in [
        "slope",
        "aspect",
        "hillshade",
        "ruggedness",
        "roughness",
        "position",
    ] {
        let new = at(&format!("{what}.tif"));
        assert_eq!(run(&["terrain", what, &hills, &new]), done, "{what}");
    }
    let percent = ["terrain", "slope", &hills, &at("percent.tif"), "--percent"];
    assert_eq!(run(&percent), done);
    let steepest = highest("slope.tif").to_radians().tan() * 100.0;
    assert!((highest("percent.tif") - steepest).abs() < 0.001);
    let light = [
        "--direction",
        "-45",
        "--height",
        "90",
        "--exaggeration",
        "0",
    ];
    let shade = ["terrain", "hillshade", &hills, &at("level.tif")];
    assert_eq!(run(&[&shade[..], &light].concat()), done);
    assert_eq!(stats("level.tif")["bands"][0]["lowest"], 255.0);
    // What belongs to another tool is a mistake, and not passed over.
    let wrong = ["terrain", "aspect", &hills, &at("no.tif")];
    for option in [&["--percent"][..], &["--height", "20"]] {
        assert_eq!(run(&[&wrong[..], option].concat()).0, Some(2), "{option:?}");
    }

    assert_eq!(run(&["colours", &hills, &at("colours.tif")]), done);
    let bands = stats("colours.tif")["bands"].as_array().unwrap().len();
    // The last one holds the opacity, since the file can have pixels without data.
    assert_eq!(bands, 4);
    let style = ["--style", &at("nowhere.json")];
    let (code, errors) = run(&[&["colours", &hills, &at("no.tif")][..], &style].concat());
    assert_eq!(code, Some(1));
    assert!(errors.contains("nowhere.json"), "{errors}");

    let heights = |name: &str| {
        let (lines, epsg) = test_files::read_lines(Path::new(&at(name)));
        let mut heights: Vec<f64> = (lines.iter())
            .map(|line| line.height.unwrap_or(line.points[0].2))
            .collect();
        heights.sort_by(f64::total_cmp);
        heights.dedup();
        (heights, epsg)
    };
    let contours = |name: &str, more: &[&str]| {
        let new = at(name);
        run(&[&["contours", &hills, &new][..], more].concat())
    };
    let steps = ["--interval", "50", "--base", "-10"];
    assert_eq!(contours("lines.shp", &steps), done);
    assert_eq!(
        heights("lines.shp"),
        (vec![-60.0, -10.0, 40.0, 90.0, 140.0], Some(32631))
    );
    assert_eq!(contours("lines.dxf", &["--at", "-20,30.5"]), done);
    assert_eq!(heights("lines.dxf"), (vec![-20.0, 30.5], None));
    assert_eq!(contours("lines.geojson", &["--at", "20"]), done);
    assert_eq!(heights("lines.geojson").0, [20.0]);
    let (code, errors) = contours("degrees.dxf", &["--at", "20", "--crs", "4326"]);
    assert_eq!(code, Some(0));
    assert!(errors.contains("the drawing is in degrees"), "{errors}");
    let (code, errors) = contours("lines.shp", &steps);
    assert_eq!(code, Some(1));
    assert!(errors.contains("exists already"), "{errors}");
    assert_eq!(
        contours("lines.shp", &["--at", "20", "--overwrite"]).0,
        Some(0)
    );
    assert_eq!(heights("lines.shp").0, [20.0]);
    // One way to say it, and only one.
    for wrong in [&[][..], &["--interval", "5", "--at", "20"]] {
        assert_eq!(contours("no.dxf", wrong).0, Some(2), "{wrong:?}");
    }
    assert_eq!(contours("no.kml", &["--at", "20"]).0, Some(1));
    for name in ["no.tif", "no.dxf", "no.kml"] {
        assert!(!Path::new(&at(name)).exists());
    }
}

#[test]
fn zones_and_volumes_are_printed_in_three_ways() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    let run = |arguments: &[&str]| {
        let output = geotiffy().args(arguments).output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code(), stdout(&output), errors)
    };
    let (hills, codes, areas) = (at("hills.tif"), at("codes.tif"), at("areas.shp"));
    let (west, north) = (500_000.0, 4_983_000.0);
    test_files::write_hills(Path::new(&hills), 32631, (west, north), (10.0, -10.0));
    test_files::write_codes(Path::new(&codes), 300, 200);
    let square = |from: f64| {
        let (west, east) = (west + from, west + from + 400.0);
        [
            (west, north),
            (east, north),
            (east, north - 300.0),
            (west, north - 300.0),
        ]
    };
    let squares = [square(0.0), square(1000.0)];
    test_files::write_shapefile(
        Path::new(&areas),
        &[&squares[0][..], &squares[1][..]],
        Some(32631),
    );

    let by_file = ["zones", &hills, "--polygons", &areas];
    let (code, text, errors) = run(&by_file);
    assert_eq!((code, errors.as_str()), (Some(0), ""));
    let mut lines = text.lines();
    let titles: Vec<&str> = lines
        .next()
        .unwrap()
        .split("  ")
        .filter(|it| !it.is_empty())
        .collect();
    let titles: Vec<&str> = titles.iter().map(|it| it.trim()).collect();
    assert_eq!(
        titles,
        [
            "Zone",
            "Pixels",
            "Square metres",
            "Mean",
            "Lowest",
            "Highest"
        ]
    );
    assert_eq!(lines.count(), 2);
    let (_, text, _) = run(&[&by_file[..], &["--json"]].concat());
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        (&json["band"], &json["area_in_square_metres"]),
        (&json!(1), &json!(true))
    );
    let zone = &json["zones"][1];
    assert_eq!(
        (&zone["zone"], &zone["pixels"]),
        (&json!("2"), &json!(1200))
    );
    let mean = zone["sum"].as_f64().unwrap() / 1200.0;
    assert!((zone["mean"].as_f64().unwrap() - mean).abs() < 1e-9);
    let (_, text, _) = run(&["zones", &hills, "--zones", &codes, "--csv"]);
    let names: Vec<&str> = text
        .lines()
        .map(|line| line.split(',').next().unwrap())
        .collect();
    assert_eq!(names, ["zone", "10", "30", "77"]);
    let (code, _, errors) = run(&[&by_file[..], &["--name", "owner"]].concat());
    assert_eq!(code, Some(1));
    assert!(errors.contains("no column owner"), "{errors}");

    let corners = squares[0].map(|(x, y)| format!("{x},{y}")).join(",");
    let within = ["volume", &hills, "--outline", &corners];
    let volume = |more: &[&str]| -> Value {
        let (code, text, errors) = run(&[&within[..], more, &["--json"]].concat());
        assert_eq!((code, errors.as_str()), (Some(0), ""), "{more:?}");
        serde_json::from_str(&text).unwrap()
    };
    let found = volume(&["--level", "-1000"]);
    assert_eq!(found["in_metres"], true);
    let one = &found["volumes"][0];
    assert_eq!(
        (&one["below"], &one["base_lowest"]),
        (&json!(0.0), &json!(-1000.0))
    );
    assert_eq!(one["outline_with_data"], Value::Null);
    for base in ["plane", "lowest", "mean"] {
        assert_eq!(
            volume(&["--base", base])["volumes"][0]["outline_with_data"],
            1.0
        );
    }
    let found = volume(&["--against", &hills]);
    let one = &found["volumes"][0];
    assert_eq!((&one["above"], &one["net"]), (&json!(0.0), &json!(0.0)));
    // Each band of this one holds its own number, where the fifth one shows it.
    let bands = at("bands.tif");
    test_files::write_multispectral(Path::new(&bands));
    let (_, text, _) = run(&[
        "zones",
        &bands,
        "--zones",
        &bands,
        "--zones-band",
        "3",
        "--band",
        "2",
        "--csv",
    ]);
    assert!(
        text.lines()
            .nth(1)
            .unwrap()
            .starts_with("3,30000,30000,0,60000,2,"),
        "{text}"
    );
    let (_, text, _) = run(&[
        "volume",
        &bands,
        "--against",
        &bands,
        "--against-band",
        "3",
        "--csv",
    ]);
    assert!(
        text.lines()
            .nth(1)
            .unwrap()
            .starts_with(",0,60000,-60000,30000,30000,3,3"),
        "{text}"
    );
    let (code, text, _) = run(&["volume", &hills, "--level", "0", "--polygons", &areas]);
    assert_eq!(code, Some(0));
    assert_eq!(
        text.lines()
            .filter(|line| line.starts_with("Outline "))
            .count(),
        2
    );
    assert!(text.contains(" m³"), "{text}");
    let (code, text, _) = run(&["volume", &hills, "--level", "0", "--csv"]);
    assert_eq!((code, text.lines().count()), (Some(0), 2));

    for wrong in [
        &["zones", &hills][..],
        &["zones", &hills, "--polygons", &areas, "--zones", &codes],
        &["volume", &hills],
        &["volume", &hills, "--base", "plane"],
        &["volume", &hills, "--level", "0", "--base", "plane"],
        &["volume", &hills, "--level", "0", "--outline", "1,2,3,4"],
        &["volume", &hills, "--level", "0", "--name", "owner"],
    ] {
        assert_eq!(run(wrong).0, Some(2), "{wrong:?}");
    }
}

#[test]
fn edit_changes_pixels_and_what_a_file_says_about_itself() {
    let (folder, path) = sample("sample.tif");
    let original = fs::read(&path).unwrap();
    let new = folder.path().join("new.tif");
    let edit = |arguments: &[&str]| -> Output {
        (geotiffy().arg("edit").args(arguments).current_dir(&folder))
            .output()
            .unwrap()
    };
    let works = |arguments: &[&str]| -> String {
        let output = edit(arguments);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert_eq!((output.status.code(), errors.as_ref()), (Some(0), ""));
        stdout(&output)
    };
    let pixel = |file: &Path, x: usize, y: usize| test_files::overview(file, 1, 0)[y * 300 + x];

    // A new file, in which an area of 3 by 2 pixels has a value.
    let area = "--area=500100,4982900,500130,4982920";
    let printed = works(&["sample.tif", "new.tif", area, "--value", "-2.5"]);
    assert_eq!(printed, "6 pixels set to -2.5\n");
    assert!(fs::read(&path).unwrap() == original);
    assert_eq!(pixel(&new, 10, 8), -2.5);
    assert_eq!(pixel(&new, 13, 8), f64::from(test_files::value(13, 8)));
    let refused = edit(&["sample.tif", "new.tif", area, "--no-data"]);
    let errors = String::from_utf8_lossy(&refused.stderr).into_owned();
    assert_eq!(refused.status.code(), Some(1));
    assert!(errors.contains("exists already"), "{errors}");

    // The polygons of a file, over the new one.
    let west_half = [
        (500_000.0, 4_983_000.0),
        (501_500.0, 4_983_000.0),
        (501_500.0, 4_981_000.0),
        (500_000.0, 4_981_000.0),
    ];
    test_files::write_shapefile(&folder.path().join("zone.shp"), &[&west_half], Some(32631));
    let printed = works(&[
        "sample.tif",
        "new.tif",
        "--polygons",
        "zone.shp",
        "--no-data",
        "--overwrite",
    ]);
    assert_eq!(printed, "30000 pixels without data\n");
    let hidden = |file: &Path| {
        let visible = test_files::visible(file);
        visible.into_iter().filter(|seen| !seen).count()
    };
    assert_eq!(hidden(&new), 30_000);

    // The description comes first, so that the value has its new meaning.
    let printed = works(&[
        "new.tif",
        "--in-place",
        "--keep-old",
        "--nodata=-1",
        "--replace-nodata",
        "--scale",
        "0.5",
        "--offset=1=-10",
        "--unit",
        "ft",
        "--name",
        "ground",
        "--metadata",
        "pilot=Kim = K",
        "--assign-crs",
        "32632",
        "--pixel",
        "299,0",
        "--value",
        "20",
    ]);
    let old = folder.path().join("new.old.tif");
    assert!(printed.contains("new.old.tif") && printed.ends_with("1 pixel set to 20\n"));
    assert_eq!((hidden(&old), hidden(&new)), (30_000, 30_000));
    assert_eq!((pixel(&old, 0, 0), pixel(&new, 0, 0)), (-9999.0, -1.0));
    assert_eq!(pixel(&new, 299, 0), 60.0);
    assert_eq!(test_files::meaning(&new, 1), (0.5, -10.0));
    let about: Value = serde_json::from_slice(&run(&["info", "--json"], &new).stdout).unwrap();
    assert_eq!(about["metadata"]["pilot"], "Kim = K");
    let text = stdout(&run(&["info"], &new));
    let band =
        "Float32, blocks of 512 x 512, nodata -1, scale 0.5, offset -10, in ft, named ground";
    assert!(text.contains(band), "{text}");
    assert_eq!(about["crs"]["epsg"], 32632);
    assert_eq!(about["bands"][0]["unit"], "ft");
    assert_eq!(about["bands"][0]["name"], "ground");
    works(&["new.tif", "--in-place", "--metadata", "pilot="]);
    assert_eq!(test_files::description(&new, "pilot"), None);
    let before = fs::read(&new).unwrap();
    let printed = works(&["new.tif", "--in-place", "--nodata=-1"]);
    assert!(printed.contains("stays as it is"));
    assert!(fs::read(&new).unwrap() == before);

    // A file that cannot say which pixels have no data learns to, and is told of.
    test_files::write_bytes(&path, (64, 64, 1), (0.0, 0.0), 1.0, |x, y, _| (x + y) as u8);
    let printed = works(&["sample.tif", "--in-place", "--pixel", "3,4", "--no-data"]);
    assert_eq!(
        printed,
        "1 pixel without data\nthe nodata value is 255 from now on, which no pixel had\n"
    );
}

#[test]
fn edit_fills_raises_multiplies_and_smooths_and_says_what_did_not_fit() {
    let (folder, path) = sample("sample.tif");
    let edit = |arguments: &[&str]| -> (Option<i32>, String, String) {
        let output = (geotiffy().arg("edit").args(arguments).current_dir(&folder))
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code(), stdout(&output), errors)
    };
    let works = |arguments: &[&str]| -> String {
        let (code, printed, errors) = edit(arguments);
        assert_eq!((code, errors.as_str()), (Some(0), ""), "{arguments:?}");
        printed
    };
    let pixel = |file: &str, x: usize, y: usize| {
        test_files::overview(&folder.path().join(file), 1, 0)[y * 300 + x]
    };
    let before = |x, y| f64::from(test_files::value(x, y));

    // The west half without data, then filled where data is near enough.
    let west_half = [
        (500_000.0, 4_983_000.0),
        (501_500.0, 4_983_000.0),
        (501_500.0, 4_981_000.0),
        (500_000.0, 4_981_000.0),
    ];
    test_files::write_shapefile(&folder.path().join("zone.shp"), &[&west_half], Some(32631));
    works(&[
        "sample.tif",
        "holes.tif",
        "--polygons",
        "zone.shp",
        "--no-data",
    ]);
    let printed = works(&[
        "holes.tif",
        "--in-place",
        "--everywhere",
        "--fill",
        "--distance",
        "3",
    ]);
    let left = 200 * 147;
    assert_eq!(
        printed,
        format!("600 pixels filled\n{left} had no data near enough, and stay as they were\n")
    );
    assert_eq!(pixel("holes.tif", 146, 5), -9999.0);
    assert!((pixel("holes.tif", 147, 5) - before(150, 5)).abs() < 1.0);

    // An area of 3 by 2 pixels raised, multiplied and smoothed.
    let area = "--area=500100,4982900,500130,4982920";
    let printed = works(&["sample.tif", "raised.tif", area, "--add=-2.5"]);
    assert_eq!(printed, "6 pixels with -2.5 added\n");
    assert_eq!(pixel("raised.tif", 10, 8), before(10, 8) - 2.5);
    let printed = works(&["sample.tif", "doubled.tif", area, "--multiply", "2"]);
    assert_eq!(printed, "6 pixels multiplied by 2\n");
    assert_eq!(pixel("doubled.tif", 11, 9), before(11, 9) * 2.0);
    assert_eq!(pixel("doubled.tif", 13, 9), before(13, 9));
    let printed = works(&["sample.tif", "filled.tif", area, "--fill"]);
    assert_eq!(printed, "6 pixels filled\n");
    let printed = works(&["sample.tif", "even.tif", area, "--fill", "--smooth", "3"]);
    assert_eq!(printed, "6 pixels filled\n");
    assert_ne!(pixel("even.tif", 11, 9), pixel("filled.tif", 11, 9));
    assert_eq!(pixel("even.tif", 13, 9), before(13, 9));
    let (code, _, errors) = edit(&["sample.tif", "gaps.tif", area, "--fill", "--only-gaps"]);
    assert!(
        code == Some(1) && errors.contains("no gaps to fill"),
        "{errors}"
    );
    let printed = works(&[
        "sample.tif",
        "smooth.tif",
        "--pixel",
        "50,50",
        "--smooth",
        "2",
    ]);
    assert_eq!(printed, "1 pixel smoothed\n");
    // The values rise evenly, so their mean is that of the middle.
    assert!((pixel("smooth.tif", 50, 50) - before(50, 50)).abs() < 1e-3);

    // What 8 bits cannot hold.
    test_files::write_bytes(&path, (64, 64, 1), (0.0, 0.0), 1.0, |x, y, _| (x + y) as u8);
    let printed = works(&["sample.tif", "--in-place", "--everywhere", "--add", "200"]);
    // Those whose column and row add up to more than 55.
    assert_eq!(
        printed,
        "4096 pixels with 200 added\n2500 values did not fit in the file and were cut off at its limits\n"
    );

    for (arguments, part) in [
        (
            &["sample.tif", "new.tif", "--everywhere", "--distance", "3"][..],
            "--fill",
        ),
        (
            &[
                "sample.tif",
                "new.tif",
                "--everywhere",
                "--fill",
                "--add",
                "1",
            ],
            "cannot be used with",
        ),
        (
            &["sample.tif", "new.tif", "--everywhere", "--smooth", "51"],
            "from 1 to 50",
        ),
        (
            &[
                "sample.tif",
                "new.tif",
                "--pixel",
                "1,1",
                "--smooth",
                "2",
                "--value",
                "1",
            ],
            "cannot be used with",
        ),
    ] {
        let (code, _, errors) = edit(arguments);
        assert!(
            code.is_some_and(|code| code > 0) && errors.contains(part),
            "{arguments:?}: {errors}"
        );
    }
}

#[test]
fn edit_says_what_is_wrong_and_what_is_lost() {
    let (folder, path) = sample("sample.tif");
    let original = fs::read(&path).unwrap();
    let edit = |arguments: &[&str]| -> (Option<i32>, String) {
        let output = (geotiffy().arg("edit").args(arguments).current_dir(&folder))
            .output()
            .unwrap();
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    for (arguments, part) in [
        (&["sample.tif"][..], "required"),
        (&["sample.tif", "new.tif"], "say what to change"),
        (
            &["sample.tif", "new.tif", "--value", "1"],
            "say which pixels",
        ),
        (
            &["sample.tif", "new.tif", "--bands", "1"],
            "say which pixels",
        ),
        (
            &["sample.tif", "new.tif", "--everywhere"],
            "say what the pixels get",
        ),
        (
            &[
                "sample.tif",
                "new.tif",
                "--everywhere",
                "--value",
                "1",
                "--no-data",
            ],
            "cannot be used with",
        ),
        (
            &[
                "sample.tif",
                "new.tif",
                "--everywhere",
                "--pixel",
                "1,1",
                "--no-data",
            ],
            "cannot be used with",
        ),
        (
            &["sample.tif", "new.tif", "--in-place", "--nodata", "1"],
            "cannot be used with",
        ),
        (
            &["sample.tif", "new.tif", "--keep-old", "--nodata", "1"],
            "cannot be used with",
        ),
        (
            &["sample.tif", "new.tif", "--nodata", "some"],
            "a number, nan or none",
        ),
        (
            &["sample.tif", "new.tif", "--pixel", "1", "--no-data"],
            "a column and a row",
        ),
        (
            &["sample.tif", "new.tif", "--metadata", "pilot"],
            "a name and a text",
        ),
        (
            &[
                "sample.tif",
                "new.tif",
                "--nodata",
                "none",
                "--replace-nodata",
            ],
            "needs a new value",
        ),
    ] {
        let (code, errors) = edit(arguments);
        assert_eq!(code, Some(2), "{arguments:?}: {errors}");
        assert!(errors.contains(part), "{errors}");
    }
    for (arguments, part) in [
        (
            &["sample.tif", "sample.tif", "--nodata", "1"][..],
            "is the file being read",
        ),
        (
            &["sample.tif", "new.tif", "--name", "2=red"],
            "there is no band 2",
        ),
        (
            &["sample.tif", "new.tif", "--name", "0=red"],
            "there is no band 0",
        ),
        (
            &["sample.tif", "new.tif", "--metadata", "pilot="],
            "no entry pilot",
        ),
        (&["sample.tif", "new.tif", "--scale", "0"], "a scale is"),
        (
            &[
                "sample.tif",
                "--in-place",
                "--pixel",
                "300,0",
                "--value",
                "1",
            ],
            "outside the file",
        ),
    ] {
        let (code, errors) = edit(arguments);
        assert_eq!(code, Some(1), "{arguments:?}: {errors}");
        assert!(
            errors.starts_with("error: ") && errors.lines().count() == 1 && errors.contains(part),
            "{errors}"
        );
    }
    assert!(fs::read(&path).unwrap() == original);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

    let picture = folder.path().join("picture.png");
    let plain = folder.path().join("plain.tif");
    test_files::write_bytes(&plain, (600, 600, 3), (0.0, 0.0), 1.0, |x, _, _| {
        (x / 3) as u8
    });
    test_files::write_as(&plain, "PNG", &[], &picture);
    let change = ["--in-place", "--pixel", "3,3", "--value", "9"];
    let (code, errors) = edit(&[&["picture.png"], &change[..]].concat());
    assert!(
        code == Some(1) && errors.contains("not a GeoTIFF"),
        "{errors}"
    );
    let cloud = folder.path().join("cloud.tif");
    test_files::write_as(&plain, "COG", &["COMPRESS=JPEG"], &cloud);
    let (code, errors) = edit(&[&["cloud.tif"], &change[..]].concat());
    assert_eq!(code, Some(0), "{errors}");
    assert!(
        errors.contains("a little detail is lost")
            && errors.contains("not cloud-optimized any more"),
        "{errors}"
    );
    // A new file loses the same.
    test_files::write_as(&plain, "COG", &["COMPRESS=JPEG"], &cloud);
    let pixel = ["--pixel", "3,3", "--value", "9"];
    let (code, errors) = edit(&[&["cloud.tif", "new.tif"], &pixel[..]].concat());
    assert_eq!(code, Some(0), "{errors}");
    assert!(
        errors.contains("the new file is a JPEG inside")
            && errors.contains("the new file is not cloud-optimized any more"),
        "{errors}"
    );
    let (code, errors) = edit(&["cloud.tif", "again.tif", "--metadata", "pilot=Kim"]);
    assert_eq!(code, Some(0), "{errors}");
    assert!(!errors.contains("detail"), "{errors}");
}

#[test]
fn an_option_is_refused_when_what_it_belongs_to_is_missing() {
    let (folder, path) = sample("sample.tif");
    let original = fs::read(&path).unwrap();
    let outline = "500000,4983000,501000,4983000,501000,4982000";
    let edit = ["edit", "sample.tif", "--in-place", "--everywhere"];
    for (arguments, option) in [
        (
            &[&edit[..], &["--value", "1", "--only-gaps"]].concat()[..],
            "--only-gaps",
        ),
        (
            &[&edit[..], &["--add", "1", "--distance", "5"]].concat(),
            "--distance",
        ),
        (
            &[&edit[..], &["--smooth", "1", "--distance", "5"]].concat(),
            "--fill",
        ),
        (
            &[&edit[..], &["--value", "1", "--area-crs", "4326"]].concat(),
            "--area-crs",
        ),
        (
            &[
                "convert",
                "sample.tif",
                "new.tif",
                "--polygons",
                "areas.shp",
                "--area-crs",
                "4326",
            ],
            "--area-crs",
        ),
        (
            &[
                "zones",
                "sample.tif",
                "--polygons",
                "areas.shp",
                "--zones-band",
                "1",
            ],
            "--zones-band",
        ),
        (
            &[
                "zones",
                "sample.tif",
                "--zones",
                "sample.tif",
                "--name",
                "field",
            ],
            "--name",
        ),
        (
            &[
                "volume",
                "sample.tif",
                "--level",
                "1",
                "--against-band",
                "1",
            ],
            "--against-band",
        ),
        (
            &[
                "volume",
                "sample.tif",
                "--base",
                "mean",
                "--outline",
                outline,
                "--against-band",
                "1",
            ],
            "--against-band",
        ),
        (
            &[
                "volume",
                "sample.tif",
                "--level",
                "1",
                "--outline",
                outline,
                "--name",
                "field",
            ],
            "--name",
        ),
        (
            &[
                "volume",
                "sample.tif",
                "--level",
                "1",
                "--polygons",
                "areas.shp",
                "--outline-crs",
                "4326",
            ],
            "--outline-crs",
        ),
    ] {
        let output = (geotiffy().args(arguments).current_dir(&folder))
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}: {errors}");
        assert!(errors.contains(option), "{errors}");
    }
    assert!(fs::read(&path).unwrap() == original);
}

#[test]
fn notes_that_nobody_reads_are_no_failure() {
    let folder = tempfile::tempdir().unwrap();
    let plain = folder.path().join("plain.tif");
    test_files::write_bytes(&plain, (600, 600, 3), (0.0, 0.0), 1.0, |x, _, _| x as u8);
    let photo = folder.path().join("photo.tif");
    test_files::write_as(&plain, "COG", &["COMPRESS=JPEG"], &photo);
    let mut child = (geotiffy().arg("edit").arg(&photo))
        .args(["--in-place", "--pixel", "3,3", "--value", "9"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stderr.take());
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout(&output), "1 pixel set to 9\n");
}

#[test]
fn values_for_each_band_are_all_named_unless_they_are_the_same() {
    let folder = tempfile::tempdir().unwrap();
    let photo = folder.path().join("photo.tif");
    test_files::write_bytes(&photo, (20, 20, 3), (0.0, 0.0), 1.0, |x, _, _| x as u8);
    for (value, said) in [
        ("255,0,0", "255, 0, 0"),
        ("7,7,7", "7"),
        ("1,2,1", "1, 2, 1"),
        ("9", "9"),
    ] {
        let output = (geotiffy().arg("edit").arg(&photo))
            .args(["--in-place", "--pixel", "3,3", "--value", value])
            .output()
            .unwrap();
        assert_eq!(stdout(&output), format!("1 pixel set to {said}\n"));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_disk_that_fills_up_while_editing_leaves_the_file_as_it_was() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("large.tif");
    test_files::write_large(&path);
    let original = fs::read(&path).unwrap();
    // First the copy of the file is too large, then already what is kept of the changed pixels.
    for (place, value) in [
        (&["--pixel", "1,1"][..], "--value=1"),
        (&["--everywhere"], "--value=1"),
    ] {
        let output = Command::new("bash")
            .args(["-c", "trap '' XFSZ; ulimit -f 256; exec \"$0\" edit \"$@\""])
            .arg(env!("CARGO_BIN_EXE_geotiffy"))
            .arg(&path)
            .args(["--in-place", value])
            .args(place)
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{errors}");
        assert!(
            errors.starts_with("error: ") && errors.lines().count() == 1,
            "{errors}"
        );
        assert!(errors.contains("File too large"), "{errors}");
        assert_eq!(unfinished(folder.path()), None);
        assert!(fs::read(&path).unwrap() == original);
    }
}

/// Red, green, blue and opacity of a PNG.
fn pixels(file: &Path) -> (usize, usize, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::BufReader::new(fs::File::open(file).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgba).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    (info.width as usize, info.height as usize, rgba)
}

#[test]
fn a_folder_beside_the_program_keeps_what_it_downloads() {
    use test_files::tile_server::TileServer;

    let (folder, path) = sample("sample.tif");
    let program = Path::new(env!("CARGO_BIN_EXE_geotiffy"));
    let portable = folder.path().join("USB stick é");
    fs::create_dir_all(portable.join("geotiffy-settings")).unwrap();
    let copy = portable.join(program.file_name().unwrap());
    fs::copy(program, &copy).unwrap();

    let server = TileServer::of_tiles();
    let output = Command::new(&copy)
        .env_remove("GEOTIFFY_SETTINGS")
        // Where the tiles would go if the folder were overlooked: not among the user's own.
        .env("LOCALAPPDATA", folder.path())
        .env("XDG_CACHE_HOME", folder.path())
        .env("HOME", folder.path())
        .arg("picture")
        .arg(&path)
        .arg(folder.path().join("map.png"))
        .args(["--basemap", &server.url()])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let tiles = portable.join("geotiffy-settings/cache/tiles");
    assert!(fs::read_dir(tiles).unwrap().next().is_some());
}

#[test]
fn picture_draws_a_basemap_under_a_file_from_tiles_it_downloads_once() {
    use test_files::tile_server::TileServer;

    let (folder, path) = sample("sample.tif");
    let holes: Vec<(usize, usize)> = (10..20)
        .flat_map(|y| (30..40).map(move |x| (x, y)))
        .collect();
    test_files::make_holes(&path, &holes);
    let at = |name: &str| folder.path().join(name);
    let server = TileServer::of_tiles();
    let draw = |result: &str, more: &[&str]| {
        let output = geotiffy()
            .env("GEOTIFFY_SETTINGS", at("settings.ron"))
            .arg("picture")
            .arg(&path)
            .arg(at(result))
            .args(more)
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code(), errors)
    };
    assert_eq!(draw("plain.png", &[]), (Some(0), String::new()));
    let url = server.url();
    assert_eq!(
        draw("tiles.png", &["--basemap", &url]),
        (Some(0), String::new())
    );
    let (width, height, plain) = pixels(&at("plain.png"));
    let (_, _, tiles) = pixels(&at("tiles.png"));
    assert_eq!((width, height), (300, 200));
    for (at, (plain, tiles)) in plain.chunks(4).zip(tiles.chunks(4)).enumerate() {
        let (x, y) = (at % width, at / width);
        match holes.contains(&(x, y)) {
            true => assert_eq!((plain[3], tiles[3]), (0, 255), "{x}, {y}"),
            false => assert_eq!(plain, tiles, "{x}, {y}"),
        }
    }
    // The tiles are kept beside the settings, and a second picture takes them from there.
    let asked = server.requests().len();
    assert!(asked > 0);
    assert!(at("cache").join("tiles").is_dir());
    assert_eq!(
        draw("again.png", &["--basemap", &url]),
        (Some(0), String::new())
    );
    assert_eq!(server.requests().len(), asked);
    assert_eq!(
        fs::read(at("again.png")).unwrap(),
        fs::read(at("tiles.png")).unwrap()
    );

    let (code, errors) = draw("no.png", &["--basemap", "esri"]);
    assert_eq!(code, Some(1));
    assert!(
        errors.contains("there is no basemap esri: choose openstreetmap or sentinel-2-cloudless"),
        "{errors}"
    );
    let (code, errors) = draw(
        "no.png",
        &["--basemap", "ftp://example.org/{z}/{x}/{y}.png"],
    );
    assert_eq!(code, Some(1));
    assert!(
        errors.contains("starts with https:// or http://"),
        "{errors}"
    );
    let unplaced = at("unplaced.tif");
    test_files::write_half_hidden(&unplaced, Hiding::Mask);
    let output = geotiffy()
        .env("GEOTIFFY_SETTINGS", at("settings.ron"))
        .args([
            "picture",
            unplaced.to_str().unwrap(),
            at("no.png").to_str().unwrap(),
            "--basemap",
            &url,
        ])
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        errors.contains("unplaced.tif: it has no coordinate system"),
        "{errors}"
    );
    assert!(!at("no.png").exists());
}

/// `127.0.0.1` is this computer, under a name that Windows takes for another one: nothing leaves it.
#[cfg(windows)]
#[test]
fn picture_opens_files_of_a_project_on_other_computers_only_when_allowed() {
    let (folder, _path) = sample("sample.tif");
    let at = |name: &str| folder.path().join(name);
    let layer = |file: &str, is_shown: bool| {
        json!({"file": file, "name": "Sample", "shown": is_shown, "opacity": 1.0,
               "style": {"geotiffy_style": 1, "show": {"relief": {"band": 1, "light": {"direction": 315, "height": 45, "exaggeration": 1}}}}})
    };
    let file = at("map.geotiffy");
    let draw = |far: &str, is_shown: bool, more: &[&str]| {
        let layers = [layer("sample.tif", true), layer(far, is_shown)];
        let project = json!({"geotiffy_project": 1, "crs": null, "view": null, "layers": layers});
        fs::write(&file, project.to_string()).unwrap();
        let mut command = geotiffy();
        command.arg("picture").arg(&file).arg(at("map.png"));
        let output = command.args(more).output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code(), errors)
    };
    let far = r"\\127.0.0.1\no-such-share\far.tif";
    for (far, is_shown) in [
        (far, true),
        (far, false),
        ("//127.0.0.1/no-such-share/far.tif", true),
    ] {
        let (code, errors) = draw(far, is_shown, &[]);
        assert_eq!(code, Some(1), "{far}");
        assert!(
            errors.contains("other computers: 127.0.0.1. If you trust it, give --other-computers"),
            "{errors}"
        );
        assert!(!at("map.png").exists());
    }

    let (code, errors) = draw(far, true, &["--other-computers"]);
    assert_eq!(code, Some(1));
    assert!(
        errors.contains("cannot draw") && errors.contains("no-such-share"),
        "it was looked for: {errors}"
    );
    let allowed = draw(far, false, &["--other-computers"]);
    assert_eq!(allowed, (Some(0), String::new()));
    assert!(at("map.png").exists());
}

#[test]
fn picture_of_a_project_leaves_out_a_service_it_names_but_draws_one_it_is_given() {
    use test_files::tile_server::TileServer;

    let (folder, path) = sample("sample.tif");
    let at = |name: &str| folder.path().join(name);
    let server = TileServer::of_tiles();
    // The view is wider than the file, so that the basemap shows beside it.
    let project = json!({
        "geotiffy_project": 2,
        "crs": {"name": "WGS 84 / UTM zone 31N", "epsg": 32631},
        "view": {"west": 499_000.0, "south": 4_980_000.0, "east": 504_000.0, "north": 4_984_000.0},
        "layers": [
            {"file": path.file_name().unwrap().to_str().unwrap(), "name": "Sample", "shown": true, "opacity": 1.0,
             "style": {"geotiffy_style": 1, "show": {"relief": {"band": 1, "light": {"direction": 315, "height": 45, "exaggeration": 1}}}}},
            {"name": "Mine", "shown": true, "opacity": 1.0,
             "basemap": {"name": "Mine", "address": server.url(), "finest_level": 18, "credit": "© mine"}},
        ],
    });
    let file = at("map.geotiffy");
    fs::write(&file, project.to_string()).unwrap();
    let output = geotiffy()
        .env("GEOTIFFY_SETTINGS", at("settings.ron"))
        .args([
            "picture",
            file.to_str().unwrap(),
            at("map.png").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{errors}");
    assert!(
        errors.contains("note: the basemap Mine is left out: it is a service that a user added"),
        "{errors}"
    );
    assert!(
        server.requests().is_empty(),
        "a project alone never connects"
    );
    let (_, _, alone) = pixels(&at("map.png"));
    assert_eq!(alone[3], 0, "the top left corner lies beside the file");

    let output = geotiffy()
        .env("GEOTIFFY_SETTINGS", at("settings.ron"))
        .args([
            "picture",
            file.to_str().unwrap(),
            at("under.png").to_str().unwrap(),
            "--basemap",
            &server.url(),
        ])
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{errors}");
    assert!(!server.requests().is_empty());
    assert!(
        !errors.contains("credit"),
        "a service without a credit asks for none: {errors}"
    );
    let (_, _, under) = pixels(&at("under.png"));
    assert_eq!(under[3], 255, "the basemap given shows beside the file");
}

#[test]
fn licences_prints_the_terms_of_geotiffy_and_the_notices_of_what_is_inside() {
    let output = geotiffy().arg("licences").output().unwrap();
    assert!(output.status.success());
    let text = stdout(&output);
    for expected in [
        "MIT License\n",
        "Apache License\n",
        "GDAL/OGR Licensing\n",
        "Essentially all work was\ndone by Gerald Evenden",
        "This software is based in part on the work of the Independent JPEG Group.",
        "Sam Leffler",
        "Natural Resources Canada",
        "UBUNTU FONT LICENCE",
        "Fabio Crameri",
        "egui 0.",
    ] {
        assert!(text.contains(expected), "{expected:?} is missing");
    }
}

/// `cargo xtask notices` writes them, and is easily forgotten when a library changes.
#[test]
fn every_rust_library_in_the_program_has_a_notice_for_its_version() {
    let tree = Command::new(env!("CARGO"))
        .args(["tree", "--locked", "--offline", "--package", "geotiffy"])
        .args(["--edges", "normal", "--prefix", "none", "--format", "{p}"])
        .output()
        .unwrap();
    assert!(tree.status.success(), "{tree:?}");
    let tree = stdout(&tree);
    // "name v1.2.3", and the folder behind it when it is one of ours.
    let libraries = tree
        .lines()
        .filter(|line| !line.contains(" (/") && !line.contains(":\\"));
    let names: std::collections::BTreeSet<String> = libraries
        .filter_map(|line| {
            let mut words = line.split(' ');
            let name = words.next()?;
            Some(format!("{name} {}", words.next()?.strip_prefix('v')?))
        })
        .collect();
    assert!(names.len() > 100, "{names:?}");
    let notices = geotiffy_core::LICENCES.replace('\n', " ");
    let missing: Vec<&String> = names
        .iter()
        .filter(|name| {
            !notices.contains(&format!("{name},")) && !notices.contains(&format!("{name} ="))
        })
        .collect();
    assert!(
        missing.is_empty(),
        "run `cargo xtask notices`: {missing:?} are missing"
    );
}

#[test]
fn compared_files_that_differ_have_an_exit_code_of_their_own() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    let run = |arguments: &[&str]| {
        let output = geotiffy().arg("compare").args(arguments).output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code(), stdout(&output), errors)
    };
    let transform = [500_000.0, 10.0, 0.0, 4_983_000.0, 0.0, -10.0];
    let write = |name: &str, values: &[f32]| {
        let path = at(name);
        test_files::write_numbers(Path::new(&path), (2, 2), values);
        test_files::lie_at(Path::new(&path), 32631, &transform);
        path
    };
    let old = write("old.tif", &[1.0, 2.0, 3.0, f32::NAN]);
    let new = write("new.tif", &[1.0, 2.0, 2.5, f32::NAN]);

    let (code, text, errors) = run(&[&old, &old]);
    assert_eq!((code, errors.as_str()), (Some(0), ""));
    assert!(text.starts_with("The files are the same\n"), "{text}");
    let (code, text, errors) = run(&[&old, &new]);
    assert_eq!((code, errors.as_str()), (Some(3), ""));
    for expected in [
        "The files differ\n",
        "Size                  2 x 2 pixels\n",
        "Place                 from 500000, 4983000 in pixels of 10 x 10\n",
        "Coordinate system     WGS 84 / UTM zone 31N (EPSG:32631)\n",
        "  Pixels in both      3\n",
        "  Different           1 (33.33%)\n",
        "  Largest difference  -0.5 at 500005, 4982985 (column 0, row 1)\n",
    ] {
        assert!(text.contains(expected), "no {expected:?} in\n{text}");
    }
    let (code, text, _) = run(&[&old, &new, "--tolerance", "0.5"]);
    assert_eq!(code, Some(0));
    assert!(
        text.starts_with("The files are the same within 0.5\n"),
        "{text}"
    );

    let (code, text, _) = run(&[&old, &new, "--json"]);
    assert_eq!(code, Some(3));
    let found: Value = serde_json::from_str(&text).unwrap();
    let largest =
        json!({ "difference": -0.5, "column": 0, "row": 1, "x": 500_005.0, "y": 4_982_985.0 });
    assert_eq!(found["bands"][0]["largest"], largest);
    let band = &found["bands"][0];
    let counts = ["pixels", "different", "only_first", "only_second"].map(|name| &band[name]);
    assert_eq!(counts, [&json!(3), &json!(1), &json!(0), &json!(0)]);
    for (name, expected) in [
        ("same", false),
        ("same_size", true),
        ("same_place", true),
        ("same_crs", true),
        ("same_number_of_bands", true),
        ("resampled", false),
    ] {
        assert_eq!(found[name], expected, "{name}");
    }
    assert_eq!(
        (&found["obstacle"], &found["tolerance"]),
        (&Value::Null, &json!(0.0))
    );

    // What reads the same is not left at that.
    let turned = write("turned.tif", &[1.0, 2.0, 3.0, f32::NAN]);
    let transform = [500_000.0, 10.0, 0.0, 4_982_980.0, 0.0, 10.0];
    test_files::lie_at(Path::new(&turned), 32631, &transform);
    let (code, text, _) = run(&[&old, &turned]);
    assert_eq!(code, Some(3));
    assert!(
        text.contains(" in both, but turned or mirrored\n"),
        "{text}"
    );

    // A failure is not a difference.
    let (code, _, errors) = run(&[&old, &at("missing.tif")]);
    assert_eq!(code, Some(1));
    assert!(errors.contains("missing.tif"), "{errors}");
    for wrong in ["-1", "much", "NaN"] {
        assert_eq!(run(&[&old, &new, "--tolerance", wrong]).0, Some(2));
    }
}
