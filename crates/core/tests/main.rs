//! All tests of the engine from outside, in one program. Each program holds all of GDAL, so one for every file would take minutes to
//! link, and to be looked at by a virus scanner.

mod basemaps;
mod charts;
mod classes;
mod comparing;
mod computing;
mod contours;
mod converting;
mod datums;
mod drawing;
mod drone_survey;
mod editing;
mod exporting;
mod features;
mod finishing;
mod formats;
mod joining;
mod map_tools;
mod measuring;
mod overviews;
mod pixels;
mod projects;
mod reading;
mod relief;
mod styling;
mod terrain;
mod volumes;
mod zones;

/// Such a file would not be built, and its tests would never run.
#[test]
fn no_file_of_tests_is_left_out() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_str().unwrap();
        let is_named = include_str!("main.rs").contains(&format!("\nmod {name};"));
        assert!(is_named || ["main", "data"].contains(&name), "{name}");
    }
}
