//! Whether two files hold the same, and how far their values lie apart.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use geotiffy_core::{Comparison, ConvertOptions, Formula, Named, Numbers, Raster, Task, compute};
use tempfile::TempDir;

const CORNER: (f64, f64) = (500_000.0, 4_983_000.0);

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn folder() -> (TempDir, impl Fn(&str) -> PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_owned();
    (folder, move |name: &str| path.join(name))
}

fn attempt(first: &Path, second: &Path, tolerance: f64) -> Result<Comparison, String> {
    let (first, second) = (Raster::open(first).unwrap(), Raster::open(second).unwrap());
    (first.compare(&second, tolerance, &mut go_on)).map_err(|error| error.to_string())
}

fn compare(first: &Path, second: &Path, tolerance: f64) -> Comparison {
    attempt(first, second, tolerance).unwrap()
}

/// Pixels with data in both, those of them that differ, and those with data in only one.
fn counts(found: &Comparison) -> [u64; 4] {
    let band = &found.bands[0];
    [
        band.pixels,
        band.different,
        band.only_first,
        band.only_second,
    ]
}

fn assert_close(found: f64, expected: f64, tolerance: f64) {
    assert!(
        (found - expected).abs() <= tolerance,
        "{found} instead of {expected}"
    );
}

#[test]
fn a_file_stored_in_another_way_is_the_same() {
    let (_folder, at) = folder();
    test_files::write(&at("map.tif"), "ZSTD");
    test_files::write_as(
        &at("map.tif"),
        "GTiff",
        &["COMPRESS=DEFLATE", "TILED=NO", "PREDICTOR=3"],
        &at("other.tif"),
    );
    test_files::describe(&at("other.tif"), &[("AREA", "somewhere")]);
    let found = compare(&at("map.tif"), &at("other.tif"), 0.0);
    assert!(found.is_same(), "{found:?}");
    let differences = found.bands[0].differences.as_ref().unwrap();
    assert_eq!((differences.mean, &differences.largest), (0.0, &None));

    // Also when it is kept with more digits, and marks what is missing in another way.
    let values = [1.0, f64::NAN, 3.0, f64::NAN];
    test_files::write_numbers(&at("nan.tif"), (2, 2), &values);
    test_files::write_numbers(&at("named.tif"), (2, 2), &[1.0_f32, -1.0, 3.0, -1.0]);
    test_files::set_nodata(&at("named.tif"), -1.0);
    let found = compare(&at("nan.tif"), &at("named.tif"), 0.0);
    assert!(found.is_same(), "{found:?}");
    assert_eq!(counts(&found), [2, 0, 0, 0]);
}

#[test]
fn values_differ_by_more_than_the_tolerance() {
    let (_folder, at) = folder();
    let none = f64::NAN;
    let old = [10.0, 20.0, 30.0, none, 50.0, none];
    let new = [10.0, 20.5, 28.0, 40.0, none, none];
    test_files::write_numbers(&at("old.tif"), (3, 2), &old);
    test_files::write_numbers(&at("new.tif"), (3, 2), &new);
    let found = compare(&at("old.tif"), &at("new.tif"), 0.0);
    assert!(!found.is_same());
    assert!(found.same_size && found.same_place && found.same_crs && found.same_number_of_bands);
    assert_eq!(counts(&found), [3, 2, 1, 1]);
    let differences = found.bands[0].differences.as_ref().unwrap();
    assert_close(differences.mean, -0.5, 1e-12);
    assert_close(differences.root_mean_square, (4.25_f64 / 3.0).sqrt(), 1e-12);
    let largest = differences.largest.unwrap();
    assert_eq!(
        (
            largest.difference,
            largest.column,
            largest.row,
            largest.place
        ),
        (-2.0, 2, 0, None)
    );

    assert_eq!(
        counts(&compare(&at("old.tif"), &at("new.tif"), 0.5))[1],
        1,
        "as far apart as the tolerance is the same"
    );
    let found = compare(&at("old.tif"), &at("new.tif"), 2.0);
    assert_eq!(counts(&found)[1], 0);
    assert!(!found.is_same(), "a pixel has data in one file alone");
    for wrong in [-0.1, f64::NAN, f64::INFINITY] {
        let error = attempt(&at("old.tif"), &at("new.tif"), wrong).unwrap_err();
        assert!(error.contains("tolerance"), "{error}");
    }
}

/// 100.02 is stored as 100.0199966 in 32 bits, and 4000.02 as 4000.02002.
#[test]
fn rounding_in_the_file_does_not_go_beyond_the_tolerance() {
    let (_folder, at) = folder();
    let old = [100.0_f32, 4000.0, 0.1, 100.0];
    let new = [100.02_f32, 4000.02, 0.12, 100.021];
    test_files::write_numbers(&at("old.tif"), (4, 1), &old);
    test_files::write_numbers(&at("new.tif"), (4, 1), &new);
    assert!(f64::from(new[1]) - f64::from(old[1]) > 0.02);
    assert_eq!(
        counts(&compare(&at("old.tif"), &at("new.tif"), 0.02)),
        [4, 1, 0, 0]
    );
    // Without a tolerance nothing is forgiven.
    let wide = old.map(|value| (f64::from(value) * 1e6).round() / 1e6);
    test_files::write_numbers(&at("wide.tif"), (4, 1), &wide);
    assert_eq!(
        counts(&compare(&at("old.tif"), &at("wide.tif"), 0.0)),
        [4, 1, 0, 0]
    );
}

/// 10,000,001 is the number after 10,000,000 in 32 bits.
#[test]
fn a_difference_far_beyond_the_tolerance_is_never_rounding() {
    let (_folder, at) = folder();
    let is_same = |old: f64, new: f64, tolerance: f64| {
        test_files::write_numbers(&at("a.tif"), (1, 1), &[old as f32]);
        test_files::write_numbers(&at("b.tif"), (1, 1), &[new as f32]);
        compare(&at("a.tif"), &at("b.tif"), tolerance).is_same()
    };
    assert!(!is_same(1e7, 1e7 + 1.0, 0.01));
    assert!(is_same(1e7, 1e7 + 1.0, 1.0));
    // Whole numbers that stand for tenths of a degree, from 273.15 below zero up.
    for (name, value) in [("a.tif", 0_i16), ("b.tif", 1)] {
        test_files::write_numbers(&at(name), (1, 1), &[value]);
        test_files::give_meaning(&at(name), 0.1, -273.15);
    }
    assert!(compare(&at("a.tif"), &at("b.tif"), 0.1).is_same());
    assert!(!compare(&at("a.tif"), &at("b.tif"), 0.0999).is_same());
    // The difference itself is more than a number can hold.
    test_files::write_numbers(&at("a.tif"), (1, 1), &[1.7e308]);
    test_files::write_numbers(&at("b.tif"), (1, 1), &[-1.7e308]);
    for tolerance in [0.0, 1.0] {
        assert!(!compare(&at("a.tif"), &at("b.tif"), tolerance).is_same());
    }
}

/// Another program may write the same position with other last digits.
#[test]
fn turned_files_are_compared_pixel_by_pixel() {
    let (_folder, at) = folder();
    let (sine, cosine) = 30_f64.to_radians().sin_cos();
    let write = |name: &str, shift: f64, change: i16| {
        let values: Vec<i16> = (0..70 * 60)
            .map(|it| (it * 7919 % 1000) as i16 + if it == 1234 { change } else { 0 })
            .collect();
        test_files::write_numbers(&at(name), (70, 60), &values);
        let across = (2.0 * cosine, 2.0 * sine);
        let transform = [
            CORNER.0 + shift,
            across.0,
            across.1,
            CORNER.1,
            across.1,
            -across.0,
        ];
        test_files::lie_at(&at(name), 32631, &transform);
    };
    write("old.tif", 0.0, 0);
    write("new.tif", 1e-7, 1);
    let found = compare(&at("old.tif"), &at("new.tif"), 0.0);
    assert!(found.same_place && !found.is_resampled && !found.is_same());
    assert_eq!(counts(&found), [4200, 1, 0, 0]);
    let largest = found.bands[0].differences.as_ref().unwrap().largest;
    let largest = largest.unwrap();
    assert_eq!(
        (largest.column, largest.row, largest.difference),
        (1234 % 70, 1234 / 70, 1.0)
    );

    // A little in each pixel is much at the end of a long row.
    let row = vec![1_u8; 60_000];
    let widths = [
        ("exact.tif", 2.0),
        ("near.tif", 2.000_000_1),
        ("far.tif", 2.000_01),
    ];
    for (name, width) in widths {
        test_files::write_numbers(&at(name), (60_000, 1), &row);
        let transform = [CORNER.0, width, 0.0, CORNER.1, 0.0, -2.0];
        test_files::lie_at(&at(name), 32631, &transform);
    }
    assert!(compare(&at("exact.tif"), &at("near.tif"), 0.0).is_same());
    assert!(!compare(&at("exact.tif"), &at("far.tif"), 0.0).same_place);
}

/// Small files can say that they have any number of bands.
#[test]
fn many_bands_with_long_rows_are_compared_a_few_at_a_time() {
    let (_folder, at) = folder();
    let (width, bands) = (3_000_000, 6);
    for (name, change) in [("old.tif", 0), ("new.tif", 1)] {
        test_files::write_bytes(&at(name), (width, 1, bands), CORNER, 1.0, |x, _, band| {
            band as u8
                + if x == 2_999_999 && band == 5 {
                    change
                } else {
                    0
                }
        });
    }
    let (old, new) = (
        Raster::open(at("old.tif")).unwrap(),
        Raster::open(at("new.tif")).unwrap(),
    );
    let mut reported = Vec::new();
    let found = old
        .compare(&new, 0.0, &mut |done| {
            reported.push(done);
            ControlFlow::Continue(())
        })
        .unwrap();
    let different: Vec<u64> = found.bands.iter().map(|band| band.different).collect();
    assert_eq!(different, [0, 0, 0, 0, 1, 0]);
    let is_whole = reported.is_sorted() && reported.last() == Some(&1.0);
    assert!(is_whole, "{reported:?}");
    // Each band is begun and ended on its own.
    assert_eq!(reported.len(), 2 * bands, "{reported:?}");
}

#[test]
fn values_count_as_what_they_stand_for() {
    let (_folder, at) = folder();
    test_files::write_numbers(&at("stored.tif"), (2, 1), &[200_i16, 300]);
    test_files::describe_band(&at("stored.tif"));
    test_files::write_numbers(&at("plain.tif"), (2, 1), &[0.0_f64, 11.0]);
    let found = compare(&at("stored.tif"), &at("plain.tif"), 1e-9);
    assert_eq!(counts(&found), [2, 1, 0, 0]);
    let largest = found.bands[0].differences.as_ref().unwrap().largest;
    assert_close(largest.unwrap().difference, 1.0, 1e-9);
}

/// GDAL's overlay of the same files is checked in the tests of formulas, so the numbers of a formula are the reference.
#[test]
fn files_on_other_grids_are_compared_where_they_overlap_as_a_formula_does() {
    let (_folder, at) = folder();
    test_files::write_hills(&at("a.tif"), 32631, CORNER, (10.0, -10.0));
    // Finer, and it begins 500 metres further east.
    test_files::write_hills(
        &at("b.tif"),
        32631,
        (CORNER.0 + 500.0, CORNER.1 - 3.0),
        (4.0, -4.0),
    );
    let (a, b) = (
        Raster::open(at("a.tif")).unwrap(),
        Raster::open(at("b.tif")).unwrap(),
    );
    let named = [
        Named {
            name: "a",
            raster: &a,
        },
        Named {
            name: "b",
            raster: &b,
        },
    ];
    let task = Task::Calculate(Formula::parse("b - a").unwrap());
    let options = ConvertOptions {
        numbers: Some(Numbers::Float64),
        ..Default::default()
    };
    compute(&task, &named, &at("less.tif"), &options, &mut go_on).unwrap();
    let less = Raster::open(at("less.tif")).unwrap();
    let expected = less.statistics(1, &mut go_on).unwrap();
    let values = expected.values.unwrap();

    let found = a.compare(&b, 0.0, &mut go_on).unwrap();
    assert!(!found.is_same());
    assert!(found.same_size && !found.same_place && found.same_crs);
    assert!(found.is_resampled);
    assert_eq!(found.bands[0].pixels, expected.pixels_with_data);
    assert!(found.bands[0].pixels > 10_000);
    let differences = found.bands[0].differences.as_ref().unwrap();
    assert_close(differences.mean, values.mean, 1e-6);
    let squares = values.mean.powi(2) + values.standard_deviation.powi(2);
    assert_close(differences.root_mean_square, squares.sqrt(), 1e-6);
    let largest = differences.largest.unwrap();
    let furthest = match values.highest > -values.lowest {
        true => values.highest,
        false => values.lowest,
    };
    assert_close(largest.difference, furthest, 1e-6);
    // The column and the row are those of the first file at that place.
    let (x, y) = largest.place.unwrap();
    let own = (
        ((x - CORNER.0) / 10.0) as usize,
        ((CORNER.1 - y) / 10.0) as usize,
    );
    assert_eq!((largest.column, largest.row), own);
    assert!(x > CORNER.0 + 500.0);

    // Cut off at the right, with the same corner.
    test_files::write_bytes(&at("narrow.tif"), (25, 20, 1), CORNER, 10.0, |x, _, _| {
        x as u8
    });
    test_files::write_bytes(&at("left.tif"), (30, 20, 1), CORNER, 10.0, |x, _, _| {
        x as u8
    });
    let found = compare(&at("left.tif"), &at("narrow.tif"), 0.0);
    assert_eq!(counts(&found), [500, 0, 0, 0]);
    assert!(found.same_place && !found.same_size && !found.is_same());

    // What lies beside one of them is not missing in it.
    let corner = (CORNER.0 + 100.0, CORNER.1);
    test_files::write_bytes(&at("right.tif"), (30, 20, 1), corner, 10.0, |x, _, _| {
        x as u8 + 10
    });
    let found = compare(&at("left.tif"), &at("right.tif"), 0.0);
    assert_eq!(
        (counts(&found), found.is_resampled),
        ([400, 0, 0, 0], false)
    );
    assert!(!found.is_same());
}

#[test]
fn files_that_cannot_lie_on_each_other_differ_without_numbers() {
    let (_folder, at) = folder();
    let write = |name: &str, corner: (f64, f64)| {
        test_files::write_hills(&at(name), 32631, corner, (10.0, -10.0));
    };
    write("here.tif", CORNER);
    write("beside.tif", (CORNER.0 + 3000.0, CORNER.1));
    write("far.tif", (CORNER.0 + 300_000.0, CORNER.1 - 4_000_000.0));
    // On the other side of the world.
    test_files::write_hills(&at("away.tif"), 4326, (170.0, -40.0), (0.0001, -0.0001));
    test_files::write_numbers(&at("nowhere.tif"), (300, 200), &vec![1.0_f64; 60_000]);
    test_files::write_numbers(&at("small.tif"), (3, 2), &[1.0_f64; 6]);
    for (other, reason) in [
        ("beside.tif", "do not overlap"),
        ("far.tif", "do not overlap"),
        ("away.tif", ""),
        ("nowhere.tif", "coordinate system"),
    ] {
        let found = compare(&at("here.tif"), &at(other), 0.0);
        assert!(!found.is_same(), "{other}");
        assert!(found.bands.is_empty(), "{other}");
        let obstacle = found.obstacle.unwrap();
        assert!(obstacle.contains(reason), "{other}: {obstacle}");
    }
    let found = compare(&at("nowhere.tif"), &at("small.tif"), 0.0);
    assert!(!found.same_size && found.same_place && found.same_crs);
    assert!(found.obstacle.unwrap().contains("the same size"));
}

#[test]
fn bands_are_compared_one_by_one_and_hidden_pixels_hold_nothing() {
    let (_folder, at) = folder();
    let write = |name: &str, bands: usize, change: u8| {
        test_files::write_bytes(&at(name), (20, 10, bands), CORNER, 1.0, |x, _, band| {
            x as u8 + if band == 2 { change } else { 0 }
        });
    };
    write("three.tif", 3, 0);
    write("changed.tif", 3, 1);
    write("two.tif", 2, 0);
    let found = compare(&at("three.tif"), &at("changed.tif"), 0.0);
    let different: Vec<u64> = found.bands.iter().map(|band| band.different).collect();
    assert_eq!(different, [0, 200, 0]);
    let found = compare(&at("three.tif"), &at("two.tif"), 0.0);
    assert!(!found.is_same() && !found.same_number_of_bands);
    assert_eq!(found.bands.len(), 2);
    assert!(found.bands.iter().all(|band| band.is_same()));

    std::fs::copy(at("three.tif"), at("masked.tif")).unwrap();
    test_files::hide_left_half(&at("masked.tif"), false);
    let found = compare(&at("three.tif"), &at("masked.tif"), 0.0);
    assert_eq!(counts(&found), [100, 0, 100, 0]);
    let found = compare(&at("masked.tif"), &at("three.tif"), 0.0);
    assert_eq!(counts(&found), [100, 0, 0, 100]);
    assert!(compare(&at("masked.tif"), &at("masked.tif"), 0.0).is_same());
}

/// So many pixels are read in several parts.
#[test]
fn the_largest_difference_is_found_anywhere_in_a_large_file() {
    let (_folder, at) = folder();
    let side = 3000;
    let spot = (1234, 2890);
    test_files::write_bytes(&at("old.tif"), (side, side, 1), CORNER, 1.0, |_, _, _| 7);
    test_files::write_bytes(&at("new.tif"), (side, side, 1), CORNER, 1.0, |x, y, _| {
        if (x, y) == spot { 3 } else { 7 }
    });
    let mut reported = Vec::new();
    let (old, new) = (
        Raster::open(at("old.tif")).unwrap(),
        Raster::open(at("new.tif")).unwrap(),
    );
    let found = old
        .compare(&new, 0.0, &mut |done| {
            reported.push(done);
            ControlFlow::Continue(())
        })
        .unwrap();
    assert!(reported.len() > 2 && reported.is_sorted(), "{reported:?}");
    assert_eq!(counts(&found), [9_000_000, 1, 0, 0]);
    let largest = (found.bands[0].differences.as_ref().unwrap().largest).unwrap();
    assert_eq!((largest.difference, largest.column), (-4.0, spot.0));
    assert_eq!(largest.row, spot.1);
    assert_eq!(largest.place, Some((CORNER.0 + 1234.5, CORNER.1 - 2890.5)));

    let stopped = old.compare(&new, 0.0, &mut |_| ControlFlow::Break(()));
    assert!(stopped.unwrap_err().is_cancelled());
}

/// Two that differ would seem to be the same.
#[test]
fn numbers_that_cannot_be_told_apart_are_refused() {
    let (_folder, at) = folder();
    let large = 1_i64 << 53;
    test_files::write_numbers(&at("one.tif"), (2, 1), &[1, large]);
    test_files::write_numbers(&at("other.tif"), (2, 1), &[1, large + 1]);
    let error = attempt(&at("one.tif"), &at("other.tif"), 0.0).unwrap_err();
    assert!(
        error.contains("2^53") && error.contains("one.tif"),
        "{error}"
    );
    // Also where the grids differ, which by itself is no failure.
    test_files::write_complex(&at("radar.tif"));
    for other in ["radar.tif", "one.tif", "three.tif"] {
        test_files::write_numbers(&at("three.tif"), (3, 1), &[1_u8, 2, 3]);
        let error = attempt(&at(other), &at("radar.tif"), 0.0).unwrap_err();
        assert!(
            error.contains("complex") && error.contains("radar.tif"),
            "{error}"
        );
    }
}

#[test]
fn a_damaged_file_is_an_error_and_not_a_difference() {
    let (_folder, at) = folder();
    test_files::write(&at("map.tif"), "ZSTD");
    std::fs::copy(at("map.tif"), at("damaged.tif")).unwrap();
    test_files::damage_pixels(&at("damaged.tif"));
    assert!(attempt(&at("map.tif"), &at("damaged.tif"), 0.0).is_err());
}
