//! New files whose values are worked out from those of others: formulas, tables, and small patches.

use std::collections::HashMap;
use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use geotiffy_core::{
    Area, Compression, ConvertOptions, Crs, Cut, FillGaps, Fit, Formula, Layout, Named, Numbers,
    Patches, Range, Raster, Reclassification, Resampling, Row, Shape, Task, Window, compute,
    preview_computed,
};
use tempfile::TempDir;
use test_files::{HEIGHT, Hiding, NODATA, WIDTH, hill};

const CORNER: (f64, f64) = (500_000.0, 4_983_000.0);

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn folder() -> (TempDir, impl Fn(&str) -> PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_owned();
    (folder, move |name: &str| path.join(name))
}

fn formula(text: &str) -> Task {
    Task::Calculate(Formula::parse(text).unwrap())
}

fn row(from: f64, to: f64, new: f64) -> Row {
    let (from, to, new) = (Some(from), Some(to), Some(new));
    Row { from, to, new }
}

fn table(rows: &[Row], keeps_others: bool) -> Task {
    Task::Reclassify {
        band: 1,
        table: Reclassification::new(rows.to_vec(), keeps_others).unwrap(),
    }
}

fn patches(smallest: usize, with_corners: bool) -> Task {
    Task::RemovePatches {
        band: 1,
        patches: Patches {
            smallest,
            with_corners,
        },
    }
}

/// Uses the files under their names. The result is as large as was foretold, and lies alone in its folder.
fn attempt(
    task: &Task,
    files: &[&Path],
    options: &ConvertOptions,
) -> Result<(TempDir, Raster), String> {
    let folder = tempfile::tempdir().unwrap();
    let result = folder.path().join("result.tif");
    let sources: Vec<(String, Raster)> = (files.iter())
        .map(|file| {
            let name = file.file_stem().unwrap().to_string_lossy().into_owned();
            (name, Raster::open(file).unwrap())
        })
        .collect();
    let named: Vec<Named> = (sources.iter())
        .map(|(name, raster)| Named { name, raster })
        .collect();
    let outcome = compute(task, &named, &result, options, &mut go_on);
    let left = fs::read_dir(folder.path()).unwrap().count();
    if let Err(error) = outcome {
        assert_eq!(left, 0);
        return Err(error.to_string());
    }
    assert_eq!(left, 1);
    let raster = Raster::open(&result).unwrap();
    let outlook = preview_computed(task, &named, options).unwrap();
    let info = raster.info();
    assert_eq!(
        (outlook.width, outlook.height, outlook.bands),
        (info.width, info.height, 1)
    );
    Ok((folder, raster))
}

fn computed(task: &Task, files: &[&Path]) -> (TempDir, Raster) {
    attempt(task, files, &Default::default()).unwrap()
}

fn refusal(task: &Task, files: &[&Path], options: &ConvertOptions) -> String {
    match attempt(task, files, options) {
        Ok(_) => panic!("it is not refused"),
        Err(error) => error,
    }
}

/// The values of the first band, in which a pixel without data is not a number.
fn values(raster: &Raster) -> Vec<f64> {
    let (width, height) = (raster.info().width, raster.info().height);
    let everything = Window {
        x: 0,
        y: 0,
        width,
        height,
    };
    let values = raster.read(1, everything, width, height).unwrap();
    (values.into_iter())
        .zip(test_files::visible(&raster.info().path))
        .map(|(value, is_visible)| if is_visible { value } else { f64::NAN })
        .collect()
}

fn same(one: f64, other: f64) -> bool {
    one == other || one.is_nan() && other.is_nan()
}

fn write_hills(path: &Path, shift: f64) {
    let corner = (CORNER.0 + shift, CORNER.1 - shift);
    test_files::write_hills(path, 32631, corner, (10.0, -10.0));
}

#[test]
fn a_difference_is_taken_pixel_by_pixel_and_missing_where_one_is() {
    let (_folder, at) = folder();
    let (surface, ground) = (at("surface.tif"), at("ground.tif"));
    write_hills(&surface, 0.0);
    test_files::write(&ground, "DEFLATE");
    test_files::make_holes(&surface, &[(5, 5), (6, 5)]);
    test_files::make_holes(&ground, &[(6, 5), (299, 199)]);
    for text in [
        "A - B",
        "surface - ground",
        "\"surface@1\" - \"ground@1\"",
        "a@1 - \"ground\"@1",
    ] {
        let (_result_folder, result) = computed(&formula(text), &[&surface, &ground]);
        let info = result.info();
        assert_eq!((info.width, info.height), (WIDTH, HEIGHT));
        assert_eq!(info.crs.as_ref().unwrap().epsg, Some(32631));
        assert_eq!(info.bands[0].data_type, "Float32");
        assert!(info.bands[0].nodata.unwrap().is_nan());
        let place = info.placement.unwrap();
        assert_eq!(
            (place.west, place.north, place.pixel_width),
            (CORNER.0, CORNER.1, 10.0)
        );
        for (index, value) in values(&result).into_iter().enumerate() {
            let (x, y) = (index % WIDTH, index / WIDTH);
            let expected = match (x, y) {
                (5 | 6, 5) | (299, 199) => f64::NAN,
                _ => f64::from(hill(x, y) - test_files::value(x, y)),
            };
            assert!(
                same(value, expected),
                "{text} {x}, {y}: {value}, {expected}"
            );
        }
    }
}

/// So many that several processors share the work.
#[test]
fn every_pixel_of_a_large_file_gets_its_own_result() {
    let (_folder, at) = folder();
    let (file, width, height) = (at("large.tif"), 500, 400);
    let numbers: Vec<f64> = (0..width * height).map(|it| it as f64).collect();
    test_files::write_numbers(&file, (width, height), &numbers);
    let expected: Vec<f64> = numbers.iter().map(|it| it * 2.0).collect();
    assert!(values(&computed(&formula("A * 2"), &[&file]).1) == expected);
    let rows: Vec<Row> = (0..200)
        .map(|it| {
            row(
                f64::from(it) * 1000.0,
                f64::from(it + 1) * 1000.0,
                f64::from(it),
            )
        })
        .collect();
    let expected: Vec<f64> = numbers.iter().map(|it| (it / 1000.0).floor()).collect();
    assert!(values(&computed(&table(&rows, false), &[&file]).1) == expected);
}

#[test]
fn division_by_zero_gives_no_data_also_in_whole_numbers() {
    let (_folder, at) = folder();
    let file = at("counts.tif");
    test_files::write_numbers(&file, (3, 1), &[0_u8, 2, 4]);
    let options = ConvertOptions {
        numbers: Some(Numbers::UInt8),
        ..Default::default()
    };
    let (_result, raster) = attempt(&formula("8 / A"), &[&file], &options).unwrap();
    let values = values(&raster);
    assert!(values[0].is_nan(), "{values:?}");
    assert_eq!(values[1..], [4.0, 2.0]);
}

#[test]
fn what_a_file_says_about_its_old_values_is_not_said_of_the_new_ones() {
    let (_folder, at) = folder();
    let file = at("heights.tif");
    write_hills(&file, 0.0);
    test_files::describe(
        &file,
        &[("TIFFTAG_IMAGEDESCRIPTION", "heights above the sea")],
    );
    let (_result, raster) = computed(&formula("A * 2"), &[&file]);
    let said = test_files::description(&raster.info().path, "TIFFTAG_IMAGEDESCRIPTION");
    assert_eq!(said, None);
}

#[test]
fn a_formula_works_on_what_the_values_stand_for() {
    let (_folder, at) = folder();
    let path = at("warmth.tif");
    test_files::write_numbers(&path, (3, 1), &[0_u8, 100, 255]);
    test_files::describe_band(&path);
    let (_result_folder, result) = computed(&formula("A * 2"), &[&path]);
    for (value, expected) in values(&result).into_iter().zip([-40.0, -20.0, 11.0]) {
        assert!((value - expected).abs() < 1e-5, "{value}, {expected}");
    }
    // What it says about the old values is not true of the new ones.
    assert_eq!(result.info().bands[0].conversion, (1.0, 0.0));
    assert_eq!(result.info().bands[0].name, None);
}

#[test]
fn the_result_lies_where_the_formula_can_have_values() {
    let (_folder, at) = folder();
    let (a, b) = (at("a.tif"), at("b.tif"));
    write_hills(&a, 0.0);
    // 50 pixels further to the east and to the south.
    write_hills(&b, 500.0);
    let (_result_folder, result) = computed(&formula("A - B"), &[&a, &b]);
    let info = result.info();
    assert_eq!((info.width, info.height), (WIDTH - 50, HEIGHT - 50));
    assert_eq!(info.placement.unwrap().west, CORNER.0 + 500.0);
    for (index, value) in values(&result).into_iter().enumerate() {
        let (x, y) = (index % (WIDTH - 50), index / (WIDTH - 50));
        let expected = hill(x + 50, y + 50) - hill(x, y);
        assert_eq!(value, f64::from(expected), "{x}, {y}");
    }

    let (_result_folder, result) = computed(&formula("A - ifmissing(B, 1)"), &[&a, &b]);
    assert_eq!((result.info().width, result.info().height), (WIDTH, HEIGHT));
    let found = values(&result);
    assert_eq!(found[0], f64::from(hill(0, 0)) - 1.0);
    let expected = hill(70, 60) - hill(20, 10);
    assert_eq!(found[60 * WIDTH + 70], f64::from(expected));

    let far = at("far.tif");
    write_hills(&far, 1e5);
    let error = refusal(&formula("A - B"), &[&a, &far], &Default::default());
    assert!(error.contains("do not overlap"), "{error}");
    // A file that the formula does not use changes nothing.
    let (_result_folder, result) = computed(&formula("A * 2"), &[&a, &far]);
    assert_eq!(result.info().width, WIDTH);
}

/// Reference: `gdalwarp` puts the second file on the pixels of the first.
#[test]
fn a_file_with_other_pixels_is_brought_onto_those_of_the_finest_one() {
    let (_folder, at) = folder();
    let (fine, coarse) = (at("fine.tif"), at("coarse.tif"));
    write_hills(&fine, 0.0);
    // In degrees, around the whole of the first one.
    test_files::write_hills(&coarse, 4326, (2.99, 45.01), (0.0003, -0.0003));
    let (_result_folder, result) = computed(&formula("B"), &[&fine, &coarse]);
    assert_eq!(result.info().crs.as_ref().unwrap().epsg, Some(4326));
    let (_result_folder, result) = computed(&formula("A * 0 + B"), &[&fine, &coarse]);
    let info = result.info();
    assert_eq!((info.width, info.height), (WIDTH, HEIGHT));
    assert_eq!(info.crs.as_ref().unwrap().epsg, Some(32631));
    let reference = test_files::gdalwarp(
        &coarse,
        &[
            "-t_srs",
            "EPSG:32631",
            "-r",
            "bilinear",
            "-te",
            "500000",
            "4981000",
            "503000",
            "4983000",
            "-ts",
            "300",
            "200",
        ],
    );
    let pairs = values(&result).into_iter().zip(&reference.bands[0]);
    for (index, (value, &expected)) in pairs.enumerate() {
        // GDAL finds places within an eighth of a pixel, and here that is up to half a metre of height.
        assert!(
            (value - expected).abs() < 0.1,
            "{index}: {value}, {expected}"
        );
    }
}

/// Between two classes lies no meaning, but between two heights it does.
#[test]
fn classes_are_not_mixed_when_they_are_brought_onto_other_pixels() {
    let (_folder, at) = folder();
    let (heights, codes) = (at("heights.tif"), at("codes.tif"));
    test_files::write_hills(&heights, 32631, CORNER, (3.0, -3.0));
    test_files::write_codes(&codes, 100, 100);
    let task = formula("A * 0 + B");
    let (_result_folder, result) = computed(&task, &[&heights, &codes]);
    let found = values(&result);
    let is_code = |value: &f64| [10.0, 30.0, 77.0].contains(value);
    assert!(found.iter().all(is_code));
    assert!(found.contains(&10.0) && found.contains(&77.0));
    let smooth = ConvertOptions {
        resampling: Some(Resampling::Bilinear),
        ..Default::default()
    };
    let (_result_folder, result) = attempt(&task, &[&heights, &codes], &smooth).unwrap();
    assert!(!values(&result).iter().all(is_code));
}

#[test]
fn a_comparison_gives_a_mask_of_small_numbers() {
    let (_folder, at) = folder();
    let path = at("hills.tif");
    write_hills(&path, 0.0);
    test_files::make_holes(&path, &[(3, 0)]);
    for layout in [Layout::Tiles, Layout::CloudOptimized] {
        let options = ConvertOptions {
            layout,
            ..Default::default()
        };
        let (_result_folder, result) = attempt(&formula("A > 50"), &[&path], &options).unwrap();
        assert_eq!(result.info().bands[0].data_type, "Byte");
        assert!(result.info().has_mask);
        for (index, value) in values(&result).into_iter().enumerate() {
            let (x, y) = (index % WIDTH, index / WIDTH);
            let expected = match index {
                3 => f64::NAN,
                _ => f64::from(u8::from(hill(x, y) > 50.0)),
            };
            assert!(same(value, expected), "{x}, {y}: {value}");
        }
    }
    // Nothing can be missing, so nothing marks it.
    let bytes = at("bytes.tif");
    test_files::write_bytes(&bytes, (9, 9, 1), CORNER, 10.0, |x, _, _| x as u8);
    let (_result_folder, result) = computed(&formula("A > 4"), &[&bytes]);
    assert!(!result.info().has_mask && result.info().bands[0].nodata.is_none());
    assert_eq!(values(&result)[3..6], [0.0, 0.0, 1.0]);
}

#[test]
fn bands_of_one_file_are_combined_and_its_hidden_pixels_stay_hidden() {
    let (_folder, at) = folder();
    let path = at("drone.tif");
    test_files::write_multispectral(&path);
    let (_result_folder, result) = computed(&formula("(A@4 - A@1) / (A@4 + A@1)"), &[&path]);
    for (index, value) in values(&result).into_iter().enumerate() {
        let expected = match index % WIDTH < WIDTH / 2 {
            true => f64::NAN,
            false => f64::from(0.6_f32),
        };
        assert!(same(value, expected), "{index}: {value}");
    }
    // The band that hides the others has values everywhere, also beside another band.
    for (text, expected) in [("A@5", 255.0), ("ifmissing(A@2, 0) + A@5", 257.0)] {
        let (_result_folder, result) = computed(&formula(text), &[&path]);
        let found = values(&result);
        assert_eq!((found[0], found[WIDTH - 1]), (0.0, expected), "{text}");
    }

    let masked = at("masked.tif");
    test_files::write_half_hidden(&masked, Hiding::Mask);
    let (_result_folder, result) = computed(&formula("A + 1"), &[&masked]);
    let found = values(&result);
    let width = result.info().width;
    assert!(found[0].is_nan());
    assert_eq!((found[width / 2], found[width - 1]), (101.0, 201.0));
}

#[test]
fn the_kind_of_number_is_wide_enough_or_as_asked_for() {
    let (_folder, at) = folder();
    let (whole, real) = (at("whole.tif"), at("real.tif"));
    test_files::write_numbers(&whole, (2, 1), &[16_777_217_i32, 5]);
    let (_result_folder, result) = computed(&formula("A + 0"), &[&whole]);
    assert_eq!(result.info().bands[0].data_type, "Float64");
    assert_eq!(values(&result), [16_777_217.0, 5.0]);

    test_files::write_numbers(&real, (4, 1), &[-5.0_f32, 1.4, 254.6, 300.0]);
    let bytes = |fit| ConvertOptions {
        numbers: Some(Numbers::UInt8),
        fit,
        ..Default::default()
    };
    let error = refusal(&formula("A"), &[&real], &bytes(Fit::Refuse));
    assert!(
        error.contains("2 values do not fit: they go from -5 to 300"),
        "{error}"
    );
    let (_result_folder, result) = attempt(&formula("A"), &[&real], &bytes(Fit::CutOff)).unwrap();
    assert_eq!(values(&result), [0.0, 1.0, 255.0, 255.0]);
    // The file says how to get the values back.
    for (range, scale, offset) in [
        (Range::new(0.0, 510.0), 2.0, 0.0),
        (None, 610.0 / 255.0, -10.0),
    ] {
        let options = bytes(Fit::Stretch(range));
        let (_result_folder, result) = attempt(&formula("A * 2"), &[&real], &options).unwrap();
        let found = result.info().bands[0].conversion;
        assert!(
            (found.0 - scale).abs() < 1e-9 && found.1 == offset,
            "{found:?}"
        );
        let third = values(&result)[2] * scale + offset;
        assert!((third - 509.2).abs() <= scale, "{third}");
    }
    // Numbers that grow beyond all bounds are told, not hidden.
    let error = refusal(&formula("exp(A * 10)"), &[&real], &Default::default());
    assert!(error.contains("do not fit"), "{error}");
}

#[test]
fn whole_numbers_too_large_to_compute_with_are_refused() {
    let (_folder, at) = folder();
    let large = at("large.tif");
    test_files::write_numbers(&large, (2, 1), &[1_i64, (1 << 53) + 1]);
    let error = refusal(&formula("A > 5"), &[&large], &Default::default());
    assert!(error.contains("2^53"), "{error}");
}

#[test]
fn stretching_goes_by_the_values_that_have_an_end() {
    let (_folder, at) = folder();
    let file = at("numbers.tif");
    test_files::write_numbers(&file, (4, 1), &[10.0_f32, 1000.0, 20.0, 30.0]);
    let options = ConvertOptions {
        numbers: Some(Numbers::UInt8),
        fit: Fit::Stretch(None),
        ..Default::default()
    };
    let to_infinity = formula("if(A > 100, exp(A), A)");
    let (_made, result) = attempt(&to_infinity, &[&file], &options).unwrap();
    assert_eq!(values(&result), [0.0, 255.0, 128.0, 255.0]);
}

/// A few hundred bytes can claim rows that would take all memory.
#[test]
fn rows_that_are_too_long_to_hold_are_refused() {
    let (_folder, at) = folder();
    let file = at("wide.tif");
    test_files::write_empty(&file, (17_000_000, 2));
    let error = refusal(&patches(5, false), &[&file], &Default::default());
    assert!(error.contains("its rows have 17000000 pixels"), "{error}");
    // Already before anything is made, which takes long.
    let raster = Raster::open(&file).unwrap();
    let files = [Named {
        name: "wide",
        raster: &raster,
    }];
    let outlook = preview_computed(&patches(5, false), &files, &Default::default());
    assert!(outlook.is_err());
}

#[test]
fn complex_numbers_are_refused_with_the_place_in_the_formula() {
    let (_folder, at) = folder();
    let file = at("radar.tif");
    test_files::write_complex(&file);
    let error = refusal(&formula("2 * radar"), &[&file], &Default::default());
    assert!(
        error.contains("at character 5: band 1 of radar holds complex numbers"),
        "{error}"
    );
}

#[test]
fn only_the_chosen_area_has_values_also_where_gaps_are_replaced() {
    let (_folder, at) = folder();
    let path = at("hills.tif");
    write_hills(&path, 0.0);
    let corner = |x: f64, y: f64| (CORNER.0 + x * 10.0, CORNER.1 - y * 10.0);
    let options = |shape| ConvertOptions {
        cut: Some(Cut { shape, crs: None }),
        ..Default::default()
    };
    // Its long side passes no middle of a pixel.
    let triangle = vec![corner(10.0, 10.0), corner(50.5, 10.0), corner(10.0, 50.5)];
    let polygons = options(Shape::Polygons(vec![vec![triangle]]));
    let task = formula("ifmissing(A, 0) * 0 + 1");
    let (_result_folder, result) = attempt(&task, &[&path], &polygons).unwrap();
    assert_eq!((result.info().width, result.info().height), (41, 41));
    for (index, value) in values(&result).into_iter().enumerate() {
        let (x, y) = (index % 41, index / 41);
        let expected = if x + y < 40 { 1.0 } else { f64::NAN };
        assert!(same(value, expected), "{x}, {y}: {value}");
    }

    let area = |from: f64, to: f64| {
        let ((west, north), (east, south)) = (corner(from, 10.0), corner(to, 20.0));
        options(Shape::Area(Area {
            west,
            south,
            east,
            north,
        }))
    };
    let (_result_folder, result) = attempt(&formula("A"), &[&path], &area(5.0, 9.0)).unwrap();
    assert_eq!((result.info().width, result.info().height), (4, 10));
    assert_eq!(values(&result)[0], f64::from(hill(5, 10)));
    let error = refusal(&formula("A"), &[&path], &area(400.0, 500.0));
    assert!(error.contains("outside"), "{error}");
}

#[test]
fn other_pixels_and_another_system_can_be_asked_for() {
    let (_folder, at) = folder();
    let path = at("hills.tif");
    write_hills(&path, 0.0);
    let options = ConvertOptions {
        crs: Some(Crs::from_epsg(3857).unwrap()),
        pixel_size: Some(25.0),
        ..Default::default()
    };
    let (_result_folder, result) = attempt(&formula("A * 2"), &[&path], &options).unwrap();
    let place = result.info().placement.unwrap();
    assert_eq!((place.pixel_width, place.pixel_height), (25.0, 25.0));
    assert_eq!(result.info().crs.as_ref().unwrap().epsg, Some(3857));
    // On exactly these pixels.
    let numbers = [place.west, place.south, place.east, place.north].map(|it| it.to_string());
    let (width, height) = (result.info().width, result.info().height);
    let size = [width.to_string(), height.to_string()];
    let mut arguments = vec!["-t_srs", "EPSG:3857", "-r", "average", "-te"];
    arguments.extend(numbers.iter().map(String::as_str));
    arguments.push("-ts");
    arguments.extend(size.iter().map(String::as_str));
    let reference = test_files::gdalwarp(&path, &arguments);
    let mut compared = 0;
    for (value, &expected) in values(&result).iter().zip(&reference.bands[0]) {
        if expected == NODATA {
            assert!(value.is_nan());
        } else {
            let half = value / 2.0;
            assert!((half - expected).abs() < 1e-3, "{half}, {expected}");
            compared += 1;
        }
    }
    assert!(compared > 10_000, "{compared}");
}

#[test]
fn a_turned_file_keeps_its_pixels() {
    let (_folder, at) = folder();
    let path = at("turned.tif");
    test_files::write(&path, "DEFLATE");
    test_files::turn(&path);
    let (_result_folder, result) = computed(&formula("A + A"), &[&path]);
    let source = Raster::open(&path).unwrap();
    assert_eq!((result.info().width, result.info().height), (WIDTH, HEIGHT));
    let (new, old) = (
        result.info().placement.unwrap(),
        source.info().placement.unwrap(),
    );
    assert!((new.west - old.west).abs() < 1e-6 && (new.south - old.south).abs() < 1e-6);
    let expected = f64::from(test_files::value(7, 0)) * 2.0;
    assert_eq!(values(&result)[7], expected);
}

#[test]
fn files_without_a_position_lie_on_each_other_when_they_have_the_same_size() {
    let (_folder, at) = folder();
    let files = ["a.tif", "b.tif", "c.tif"].map(&at);
    test_files::write_numbers(&files[0], (2, 2), &[1_u8, 2, 3, 4]);
    test_files::write_numbers(&files[1], (2, 2), &[10_u8, 20, 30, 40]);
    test_files::write_numbers(&files[2], (3, 1), &[1_u8, 2, 3]);
    let (_result_folder, result) = computed(&formula("B - A"), &[&files[0], &files[1]]);
    assert_eq!(values(&result), [9.0, 18.0, 27.0, 36.0]);
    assert_eq!(result.info().placement, None);
    let error = refusal(
        &formula("A + B"),
        &[&files[0], &files[2]],
        &Default::default(),
    );
    assert!(error.contains("same size"), "{error}");
}

#[test]
fn a_formula_for_other_files_says_what_is_missing() {
    let (_folder, at) = folder();
    let (one, other) = (at("one.tif"), at("sub-one.tif"));
    test_files::write_numbers(&one, (1, 1), &[1_u8]);
    fs::copy(&one, &other).unwrap();
    let (one, other): (&Path, &Path) = (&one, &other);
    for (text, files, problem) in [
        (
            "A - B",
            vec![one],
            "at character 5: no file is called B: there is only one file, A",
        ),
        (
            "A - C",
            vec![one, other],
            "at character 5: no file is called C: there are only 2 files",
        ),
        ("A@2", vec![one], "at character 1: A has no band 2"),
        (
            "two + 1",
            vec![one],
            "at character 1: no file is called two",
        ),
        (
            "\"A\" + 1",
            vec![one],
            "at character 1: no file is called A",
        ),
        (
            "one + 1",
            vec![one, one],
            "at character 1: more than one file is called one",
        ),
        ("A * nodata", vec![one], "no pixel can have a value"),
        ("A / 0", vec![one], "no pixel of the result has a value"),
    ] {
        let error = refusal(&formula(text), &files, &Default::default());
        assert!(error.contains(problem), "{text}: {error}");
        assert!(error.starts_with("cannot calculate "), "{error}");
    }
    let (_result_folder, result) = computed(&formula("\"sub-one@1\" + one"), &[one, other]);
    assert_eq!(values(&result), [2.0]);
}

#[test]
fn a_damaged_file_is_named_and_gives_no_result() {
    let (_folder, at) = folder();
    let (good, bad) = (at("good.tif"), at("bad.tif"));
    test_files::write(&good, "DEFLATE");
    test_files::write(&bad, "DEFLATE");
    test_files::damage_pixels(&bad);
    let (good, bad): (&Path, &Path) = (&good, &bad);
    for (task, files) in [
        (formula("A + B"), vec![good, bad]),
        (formula("A + 1"), vec![bad]),
        (table(&[row(0.0, 9.0, 1.0)], true), vec![bad]),
    ] {
        let error = refusal(&task, &files, &Default::default());
        assert!(error.contains("bad.tif"), "{error}");
    }
}

#[test]
fn work_that_is_stopped_leaves_nothing_behind() {
    let (_folder, at) = folder();
    let (codes, result_folder) = (at("codes.tif"), tempfile::tempdir().unwrap());
    test_files::write_codes(&codes, 600, 600);
    let raster = Raster::open(&codes).unwrap();
    let named = Named {
        name: "codes",
        raster: &raster,
    };
    let result = result_folder.path().join("result.tif");
    for task in [
        formula("A + 1"),
        table(&[row(10.0, 10.0, 1.0)], true),
        patches(5, false),
    ] {
        for stop_at in [0.0, 0.2, 0.4, 0.6, 0.8] {
            let mut stop = |done: f64| match done >= stop_at {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            };
            let outcome = compute(&task, &[named], &result, &Default::default(), &mut stop);
            assert!(outcome.unwrap_err().is_cancelled());
            assert_eq!(fs::read_dir(result_folder.path()).unwrap().count(), 0);
        }
    }
    // The source can never be the result.
    let options = ConvertOptions {
        overwrite: true,
        ..Default::default()
    };
    assert!(compute(&formula("A"), &[named], &codes, &options, &mut go_on).is_err());
}

#[test]
fn heights_become_classes_by_a_table() {
    let (_folder, at) = folder();
    let path = at("hills.tif");
    write_hills(&path, 0.0);
    test_files::make_holes(&path, &[(0, 0)]);
    let rows = [
        Row {
            from: None,
            ..row(0.0, 0.0, 1.0)
        },
        row(0.0, 50.0, 2.0),
        Row {
            new: None,
            ..row(50.0, 60.0, 0.0)
        },
    ];
    let expected = |height: f64, keeps_others: bool| match height {
        ..0.0 => 1.0,
        0.0..50.0 => 2.0,
        50.0..60.0 => f64::NAN,
        _ if keeps_others => height,
        _ => f64::NAN,
    };
    for (keeps_others, numbers) in [(false, "Byte"), (true, "Float32")] {
        let (_result_folder, result) = computed(&table(&rows, keeps_others), &[&path]);
        assert_eq!(result.info().bands[0].data_type, numbers);
        assert!(values(&result)[0].is_nan());
        for (index, value) in values(&result).into_iter().enumerate().skip(1) {
            let height = f64::from(hill(index % WIDTH, index / WIDTH));
            let expected = expected(height, keeps_others);
            assert!(same(value, expected), "{height}: {value}, {expected}");
        }
    }
}

#[test]
fn codes_get_other_codes_and_the_rest_stays() {
    let (_folder, at) = folder();
    let path = at("codes.tif");
    test_files::write_codes(&path, 600, 600);
    let task = table(&[row(10.0, 10.0, 1.0), row(77.0, 77.0, 300.0)], true);
    let options = ConvertOptions {
        layout: Layout::CloudOptimized,
        ..Default::default()
    };
    let (_result_folder, result) = attempt(&task, &[&path], &options).unwrap();
    // 300 is too large for 8 bits.
    assert_eq!(result.info().bands[0].data_type, "UInt16");
    assert!(!result.info().has_mask);
    let found = values(&result);
    assert_eq!([found[0], found[1], found[599]], [300.0, 1.0, 30.0]);

    // Only classes: no smaller copy in the file mixes them.
    let task = table(&[row(10.0, 10.0, 1.0), row(30.0, 30.0, 9.0)], false);
    let (_result_folder, result) = attempt(&task, &[&path], &options).unwrap();
    assert!(values(&result)[0].is_nan());
    let smallest = test_files::smallest_overview(&result.info().path);
    assert!(
        smallest.iter().all(|value| [0.0, 1.0, 9.0].contains(value)),
        "{smallest:?}"
    );
}

#[test]
fn a_table_speaks_of_what_the_values_stand_for() {
    let (_folder, at) = folder();
    let path = at("warmth.tif");
    test_files::write_numbers(&path, (3, 1), &[0_u8, 200, 250]);
    test_files::describe_band(&path);
    let task = table(&[row(-30.0, -10.0, 100.0)], true);
    let (_result_folder, result) = computed(&task, &[&path]);
    assert_eq!(result.info().bands[0].data_type, "Float32");
    assert_eq!(values(&result), [100.0, 0.0, 5.0]);
}

/// What removing patches should give, found in the plainest way: pixel by pixel from each patch.
fn without_patches(values: &[f64], width: usize, smallest: usize, with_corners: bool) -> Vec<f64> {
    let height = values.len() / width;
    let beside = |index: usize| {
        let (x, y) = ((index % width) as i64, (index / width) as i64);
        let mut steps = vec![(0, -1), (-1, 0), (1, 0), (0, 1)];
        if with_corners {
            steps.extend([(-1, -1), (1, -1), (-1, 1), (1, 1)]);
        }
        (steps.into_iter())
            .map(|(dx, dy)| (x + dx, y + dy))
            .filter(|(x, y)| (0..width as i64).contains(x) && (0..height as i64).contains(y))
            .map(|(x, y)| y as usize * width + x as usize)
            .filter(|&other| !values[other].is_nan())
            .collect::<Vec<_>>()
    };
    const NONE: usize = usize::MAX;
    let mut patch_of = vec![NONE; values.len()];
    let mut patches: Vec<Vec<usize>> = Vec::new();
    for start in 0..values.len() {
        if patch_of[start] != NONE || values[start].is_nan() {
            continue;
        }
        let mut patch = vec![start];
        patch_of[start] = patches.len();
        let mut next = 0;
        while next < patch.len() {
            for other in beside(patch[next]) {
                if patch_of[other] == NONE && values[other] == values[start] {
                    patch_of[other] = patches.len();
                    patch.push(other);
                }
            }
            next += 1;
        }
        patches.push(patch);
    }
    let mut result = values.to_vec();
    for (number, patch) in patches.iter().enumerate() {
        if patch.len() >= smallest {
            continue;
        }
        let around = patch.iter().flat_map(|&index| beside(index));
        let sizes: HashMap<usize, usize> = around
            .map(|other| patch_of[other])
            .filter(|&other| other != number)
            .map(|other| (other, patches[other].len()))
            .collect();
        let Some(&size) = sizes.values().max() else {
            continue;
        };
        let largest: Vec<_> = sizes.iter().filter(|(_, it)| **it == size).collect();
        assert!(
            largest.len() == 1 && size >= smallest,
            "the test data leaves open which patch is meant"
        );
        for &index in patch {
            result[index] = values[patches[*largest[0].0][0]];
        }
    }
    result
}

/// Two fields, with specks of other values in both that lie apart from each other.
fn write_specks(path: &Path) {
    let value = |x: usize, y: usize, _| match (x % 20, y % 16) {
        (4, 3) => 200,
        // Three pixels that only touch at their corners.
        (10, 5) | (11, 6) | (12, 7) => 150,
        // Four in a square.
        (15 | 16, 11 | 12) => 90,
        _ if x < 70 => 10,
        _ => 20,
    };
    test_files::write_bytes(path, (150, 96, 1), CORNER, 10.0, value);
}

#[test]
fn small_patches_take_the_value_around_them() {
    let (_folder, at) = folder();
    let path = at("specks.tif");
    write_specks(&path);
    let before = values(&Raster::open(&path).unwrap());
    for (smallest, with_corners) in [(2, false), (2, true), (4, false), (4, true), (5, false)] {
        let (_result_folder, result) = computed(&patches(smallest, with_corners), &[&path]);
        let expected = without_patches(&before, 150, smallest, with_corners);
        assert_ne!(before, expected);
        assert_eq!(values(&result), expected, "{smallest} {with_corners}");
        assert_eq!(result.info().bands[0].data_type, "Byte");
        assert_eq!(result.info().placement.unwrap().west, CORNER.0);
    }
    // Pixels that touch at a corner belong together only when that is asked for.
    let count = |with_corners| {
        let (_result_folder, result) = computed(&patches(3, with_corners), &[&path]);
        (values(&result).iter())
            .filter(|value| **value == 150.0)
            .count()
    };
    assert!(count(false) == 0 && count(true) > 20);
}

#[test]
fn pixels_without_data_are_no_patch_and_fill_none() {
    let (_folder, at) = folder();
    let path = at("specks.tif");
    write_specks(&path);
    test_files::set_nodata(&path, 200.0);
    let before = values(&Raster::open(&path).unwrap());
    let expected = without_patches(&before, 150, 5, false);
    let cloud = ConvertOptions {
        layout: Layout::CloudOptimized,
        compression: Compression::Zstd,
        ..Default::default()
    };
    for options in [ConvertOptions::default(), cloud] {
        let (_result_folder, result) = attempt(&patches(5, false), &[&path], &options).unwrap();
        assert_eq!(result.info().bands[0].nodata, Some(200.0));
        for (index, (found, &expected)) in values(&result).iter().zip(&expected).enumerate() {
            assert!(same(*found, expected), "{index}: {found}, {expected}");
        }
    }

    let masked = at("masked.tif");
    write_specks(&masked);
    test_files::hide_left_half(&masked, false);
    let before = values(&Raster::open(&masked).unwrap());
    let (_result_folder, result) = computed(&patches(5, false), &[&masked]);
    assert!(result.info().has_mask);
    let expected = without_patches(&before, 150, 5, false);
    for (index, (found, expected)) in values(&result).into_iter().zip(expected).enumerate() {
        assert!(same(found, expected), "{index}: {found}, {expected}");
    }
}

/// Smaller copies in the file would still show the patches.
#[test]
fn the_result_has_no_overviews_from_before_the_patches_were_removed() {
    let (_folder, at) = folder();
    let (path, whole) = (at("classes.tif"), at("whole.tif"));
    test_files::write_classes(&path);
    let options = ["BLOCKSIZE=128", "OVERVIEW_RESAMPLING=NEAREST"];
    test_files::write_as(&path, "COG", &options, &whole);
    assert!(Raster::open(&whole).unwrap().info().bands[0].overviews > 0);
    let (_result_folder, result) = computed(&patches(5, false), &[&whole]);
    assert_eq!(result.info().bands[0].overviews, 0);
    assert!(result.info().bands[0].palette.is_some());
}

#[test]
fn patches_need_whole_numbers_and_a_sensible_size() {
    let (_folder, at) = folder();
    let (heights, codes) = (at("heights.tif"), at("codes.tif"));
    write_hills(&heights, 0.0);
    test_files::write_codes(&codes, 50, 50);
    let error = refusal(&patches(5, false), &[&heights], &Default::default());
    assert!(error.contains("only whole numbers form patches"), "{error}");
    let rounded = ConvertOptions {
        numbers: Some(Numbers::Int16),
        ..Default::default()
    };
    attempt(&patches(5, false), &[&heights], &rounded).unwrap();
    for (smallest, problem) in [
        (0, "2 pixels or more"),
        (1, "2 pixels or more"),
        (1 << 31, "too many"),
    ] {
        let error = refusal(&patches(smallest, false), &[&codes], &Default::default());
        assert!(error.contains(problem), "{error}");
    }
    let error = refusal(&patches(5, false), &[&codes, &codes], &Default::default());
    assert!(error.contains("one file"), "{error}");
}

#[test]
fn what_makes_no_sense_for_a_computed_band_is_refused() {
    let (_folder, at) = folder();
    let path = at("hills.tif");
    write_hills(&path, 0.0);
    let plain = ConvertOptions::default;
    let bands = ConvertOptions {
        bands: vec![1],
        ..plain()
    };
    let gaps = ConvertOptions {
        fill_gaps: Some(FillGaps {
            distance: 5,
            smoothing: None,
        }),
        ..plain()
    };
    let no_size = ConvertOptions {
        pixel_size: Some(0.0),
        ..plain()
    };
    let jpeg = ConvertOptions {
        compression: Compression::Jpeg { quality: 90 },
        ..plain()
    };
    let stretched = ConvertOptions {
        fit: Fit::Stretch(None),
        ..plain()
    };
    for (options, problem) in [
        (bands, "which bands"),
        (gaps, "a step of its own"),
        (no_size, "more than 0"),
        (jpeg, "whole numbers of 8 bits"),
        (stretched, "kind of whole number"),
    ] {
        let error = refusal(&formula("A"), &[&path], &options);
        assert!(error.contains(problem), "{error}");
    }
    let missing = Task::Reclassify {
        band: 2,
        table: Reclassification::new(vec![row(0.0, 1.0, 5.0)], true).unwrap(),
    };
    let error = refusal(&missing, &[&path], &Default::default());
    assert!(error.contains("there is no band 2"), "{error}");
}
