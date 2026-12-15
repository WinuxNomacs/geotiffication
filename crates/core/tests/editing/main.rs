//! Changing pixels and descriptions, taking that back, and saving it.

mod describing;
mod retouching;
mod saving;

use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use geotiffy_core::{
    Area, Change, Crs, Cut, Edit, Edited, Editing, NewMarking, PlacedRaster, Raster, Shape, Spot,
    Window,
};
use tempfile::TempDir;
use test_files::{HEIGHT, Hiding, NODATA, WIDTH, value};

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn folder_with(write: impl Fn(&Path)) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.tif");
    write(&path);
    (folder, path)
}

fn heights() -> (TempDir, PathBuf) {
    folder_with(|path| test_files::write(path, "DEFLATE"))
}

fn start(path: &Path) -> Editing {
    Editing::new(&Raster::open(path).unwrap()).unwrap()
}

fn inside(corners: Vec<(f64, f64)>) -> Spot {
    Spot::Inside(Cut {
        shape: Shape::Polygons(vec![vec![corners]]),
        crs: None,
    })
}

/// An outline in pixels of a raster without a position, whose rows go down from 0.
fn outline(corners: &[(f64, f64)]) -> Spot {
    inside(corners.iter().map(|(x, y)| (*x, -y)).collect())
}

/// The same, where pixels are 10 metres wide and the top left corner lies at (500000, 4983000).
fn placed(corners: &[(f64, f64)]) -> Spot {
    let corners = corners.iter();
    inside(
        corners
            .map(|(x, y)| (500_000.0 + 10.0 * x, 4_983_000.0 - 10.0 * y))
            .collect(),
    )
}

fn set(spot: Spot, values: &[f64]) -> Edit {
    Edit {
        spot,
        bands: Vec::new(),
        change: Change::Values(values.to_vec()),
    }
}

fn remove(spot: Spot) -> Edit {
    Edit {
        spot,
        bands: Vec::new(),
        change: Change::NoData,
    }
}

fn edit(editing: &mut Editing, edit: &Edit) -> Edited {
    editing.edit(edit, &mut go_on).unwrap()
}

fn failure(editing: &mut Editing, edit: &Edit) -> String {
    editing.edit(edit, &mut go_on).unwrap_err().to_string()
}

fn save(editing: &mut Editing) {
    let copy = editing.prepare_save(&mut go_on).unwrap();
    editing.finish_save(copy, false).unwrap();
}

fn band(raster: &Raster, number: usize) -> Vec<f64> {
    let (width, height) = (raster.info().width, raster.info().height);
    let whole = Window {
        x: 0,
        y: 0,
        width,
        height,
    };
    raster.read(number, whole, width, height).unwrap()
}

/// What the file would hold if it were saved now.
fn unsaved(editing: &Editing, number: usize) -> Vec<f64> {
    let view = editing.view().unwrap();
    band(&Raster::open_edited(&view).unwrap(), number)
}

fn saved(path: &Path, number: usize) -> Vec<f64> {
    band(&Raster::open(path).unwrap(), number)
}

/// How a window shows a part of a raster.
struct Look {
    window: Window,
    size: (usize, usize),
    /// Whether each pixel of the window, or of an overview, is one of the look.
    is_exact: bool,
    bands: Vec<Vec<u64>>,
}

/// All of a raster and smaller parts, at many sizes.
fn looks(raster: &Raster) -> Vec<Look> {
    let (width, height) = (raster.info().width, raster.info().height);
    let has_overviews = raster.info().bands[0].overviews > 0;
    let mut looks = Vec::new();
    for (x, y, w, h) in [
        (0, 0, width, height),
        (width / 3, height / 4, width / 2, height / 2),
        (
            width - width / 5,
            height - height / 5,
            width / 5,
            height / 5,
        ),
        (7, 11, 101, 97),
    ] {
        let window = Window {
            x,
            y,
            width: w,
            height: h,
        };
        for reduction in [1.0, 1.3, 1.9, 2.0, 2.7, 4.0, 5.1, 8.0, 13.0] {
            let reduced = |length: usize| ((length as f64 / reduction) as usize).max(1);
            let size = (reduced(w), reduced(h));
            let bands = (1..=raster.info().bands.len())
                .map(|number| {
                    let values = raster.read(number, window, size.0, size.1).unwrap();
                    values.into_iter().map(f64::to_bits).collect()
                })
                .collect();
            let is_exact =
                reduction == 1.0 || has_overviews && [2.0, 4.0, 8.0].contains(&reduction);
            looks.push(Look {
                window,
                size,
                is_exact,
                bands,
            });
        }
    }
    looks
}

/// Compares the raster with unsaved edits and the saved one. Between whole steps GDAL rounds positions at the edges of
/// what has changed, so there a pixel can be the one beside it.
fn assert_look_the_same(before: &[Look], after: &[Look], what: &str) {
    for (one, other) in before.iter().zip(after) {
        let pairs = (one.bands.iter().flatten()).zip(other.bands.iter().flatten());
        let different = pairs.filter(|(one, other)| one != other).count();
        let all = one.size.0 * one.size.1 * one.bands.len();
        let most = if one.is_exact { 0 } else { all * 3 / 100 };
        assert!(
            different <= most,
            "{what}: {different} of {all} pixels differ in {:?} at {:?}",
            one.window,
            one.size
        );
    }
}

/// Writes a raster of three pieces by two, with overviews inside it.
fn write_wide(path: &Path, options: &[&str], bands: usize) {
    let plain = path.with_extension("plain");
    test_files::write_bytes(
        &plain,
        (1301, 901, bands),
        (500_000.0, 4_983_000.0),
        10.0,
        |x, y, band| ((x * 7 + y * 13 + band * 31) % 251) as u8,
    );
    test_files::write_as(&plain, "GTiff", options, path);
    fs::remove_file(plain).unwrap();
}

#[test]
fn unsaved_edits_look_as_they_do_when_saved() {
    let kinds: [(&str, &[&str], usize, Option<bool>); 8] = [
        ("tiles", &["TILED=YES", "COMPRESS=DEFLATE"], 1, Some(false)),
        ("strips", &["COMPRESS=LZW"], 1, Some(false)),
        (
            "colours",
            &["TILED=YES", "COMPRESS=ZSTD", "PREDICTOR=2"],
            3,
            Some(false),
        ),
        (
            "separate bands",
            &["INTERLEAVE=BAND", "TILED=YES"],
            3,
            Some(false),
        ),
        (
            "overviews beside it",
            &["TILED=YES", "COMPRESS=DEFLATE"],
            3,
            Some(true),
        ),
        ("not compressed", &[], 1, Some(false)),
        ("no overviews", &["TILED=YES"], 1, None),
        ("no overviews, colours", &["COMPRESS=DEFLATE"], 3, None),
    ];
    test_files::in_parallel(&kinds, |_, &(what, options, bands, overviews)| {
        let (_folder, path) = folder_with(|path| write_wide(path, options, bands));
        if let Some(beside) = overviews {
            test_files::build_overviews(&path, "AVERAGE", &[2, 4, 8], beside);
        }
        let mut editing = start(&path);
        let across = placed(&[
            (400.3, 100.2),
            (1100.7, 300.4),
            (900.1, 800.9),
            (300.0, 600.0),
        ]);
        edit(&mut editing, &set(across, &[250.0]));
        edit(
            &mut editing,
            &set(
                placed(&[
                    (1250.0, 850.0),
                    (1400.0, 850.0),
                    (1400.0, 950.0),
                    (1250.0, 950.0),
                ]),
                &[3.0],
            ),
        );
        // Worked out from the pixels around them, across the edges of pieces.
        let worked_out = [
            ((480.0, 400.0), (620.0, 560.0), Change::Smooth { radius: 4 }),
            (
                (700.0, 100.0),
                (760.0, 700.0),
                Change::Fill {
                    distance: None,
                    only_gaps: false,
                    smoothing: None,
                },
            ),
        ];
        for ((west, north), (east, south), change) in worked_out {
            let spot = placed(&[(west, north), (east, north), (east, south), (west, south)]);
            let bands = Vec::new();
            edit(
                &mut editing,
                &Edit {
                    spot,
                    bands,
                    change,
                },
            );
        }
        let view = editing.view().unwrap();
        let shown = Raster::open_edited(&view).unwrap();
        let before = looks(&shown);
        drop(shown);
        save(&mut editing);
        let after = Raster::open(&path).unwrap();
        let expected = if overviews.is_some() { 3 } else { 0 };
        assert_eq!(after.info().bands[0].overviews, expected, "{what}");
        assert!(!after.has_old_overviews(), "{what}");
        assert_look_the_same(&before, &looks(&after), what);
    });
}

/// Checks that the overviews are those that GDAL would build from all pixels.
fn assert_overviews_are_right(path: &Path, method: &str, factors: &[i32], tolerance: f64) {
    let again = path.with_extension("again");
    fs::copy(path, &again).unwrap();
    test_files::build_overviews(&again, method, factors, false);
    let raster = Raster::open(path).unwrap();
    let bands = raster.info().bands.len();
    let first = usize::from(!raster.info().has_mask);
    for band in first..=bands {
        for number in 1..=factors.len() {
            let own = test_files::overview(path, band, number);
            let expected = test_files::overview(&again, band, number);
            assert_eq!(own.len(), expected.len());
            for (index, (own, expected)) in own.iter().zip(&expected).enumerate() {
                assert!(
                    (own - expected).abs() <= tolerance || own.is_nan() && expected.is_nan(),
                    "{factors:?} band {band}, overview {number}, pixel {index}: {own} and not {expected}"
                );
            }
        }
    }
    fs::remove_file(again).unwrap();
}

/// Corners of a shape that crosses the borders between pieces, in pixels.
const ACROSS: [(f64, f64); 4] = [
    (400.3, 100.2),
    (1100.7, 300.4),
    (900.1, 800.9),
    (300.0, 600.0),
];

#[test]
fn overviews_follow_the_pixels_as_gdal_would_work_them_out() {
    for factors in [&[2, 4, 8][..], &[3, 9], &[2, 5], &[16]] {
        let (_folder, path) = folder_with(|path| write_wide(path, &["TILED=YES"], 3));
        test_files::build_overviews(&path, "AVERAGE", factors, false);
        let mut editing = start(&path);
        edit(&mut editing, &set(placed(&ACROSS), &[250.0, 3.0, 77.0]));
        // Values worked out from those around them, too.
        let elsewhere = placed(&[(100.5, 500.5), (700.2, 450.0), (650.0, 880.0)]);
        let change = Change::Smooth { radius: 3 };
        let bands = Vec::new();
        edit(
            &mut editing,
            &Edit {
                spot: elsewhere,
                bands,
                change,
            },
        );
        save(&mut editing);
        // Those worked out from other overviews are rounded twice, by GDAL as well.
        assert_overviews_are_right(&path, "AVERAGE", factors, 1.0);
    }
}

#[test]
fn overviews_leave_out_pixels_without_data() {
    let corners = [(40.3, 20.2), (210.7, 31.4), (190.1, 180.9), (30.0, 60.0)];
    let (_folder, path) = heights();
    test_files::build_overviews(&path, "AVERAGE", &[2, 4], false);
    let mut editing = start(&path);
    edit(&mut editing, &remove(placed(&corners)));
    edit(
        &mut editing,
        &set(
            placed(&[(100.0, 100.0), (111.0, 100.0), (111.0, 111.0)]),
            &[5.0],
        ),
    );
    save(&mut editing);
    assert_overviews_are_right(&path, "AVERAGE", &[2, 4], 1e-3);

    let (_folder, path) = folder_with(|path| write_wide(path, &["ALPHA=YES"], 4));
    let mut editing = start(&path);
    edit(
        &mut editing,
        &Edit {
            bands: vec![4],
            ..set(Spot::Everywhere, &[255.0])
        },
    );
    save(&mut editing);
    test_files::build_overviews(&path, "AVERAGE", &[2, 4], false);
    let mut editing = start(&path);
    edit(&mut editing, &remove(placed(&ACROSS)));
    let part = [(500.0, 300.0), (900.0, 300.0), (800.0, 500.0)];
    edit(&mut editing, &set(placed(&part), &[250.0, 3.0, 77.0]));
    save(&mut editing);
    assert_overviews_are_right(&path, "AVERAGE", &[2, 4], 1.0);

    for hiding in [Hiding::Mask, Hiding::Opacity] {
        let (_folder, path) = folder_with(|path| test_files::write_half_hidden(path, hiding));
        test_files::build_overviews(&path, "AVERAGE", &[2, 4], false);
        let mut editing = start(&path);
        edit(&mut editing, &remove(outline(&corners)));
        edit(
            &mut editing,
            &set(
                outline(&[(11.0, 11.0), (60.0, 11.0), (60.0, 33.0)]),
                &[1000.0],
            ),
        );
        save(&mut editing);
        let raster = Raster::open(&path).unwrap();
        for number in 1..=2 {
            let own = test_files::overview(&path, 1, number);
            let shown: Vec<bool> = match hiding {
                Hiding::Mask => test_files::overview(&path, 0, number),
                Hiding::Opacity => test_files::overview(&path, 2, number),
            }
            .iter()
            .map(|&value| value > 0.0)
            .collect();
            assert!(shown.contains(&true) && shown.contains(&false));
            // Nothing of what is hidden, which is 60000, shows in those that can be seen.
            let seen = own.iter().zip(&shown).filter(|pixel| *pixel.1);
            for (&value, _) in seen {
                assert!(
                    (100.0..=1000.0).contains(&value),
                    "{hiding:?} {number}: {value}"
                );
            }
        }
        assert_eq!(raster.info().has_mask, hiding == Hiding::Mask);
    }
}

#[test]
fn a_mean_that_happens_to_be_the_nodata_value_is_moved_beside_it() {
    let (_folder, path) = folder_with(|path| {
        let values: Vec<i16> = (0..64 * 64).map(|index| index as i16).collect();
        test_files::write_numbers(path, (64, 64), &values);
    });
    test_files::set_nodata(&path, -9999.0);
    test_files::build_overviews(&path, "AVERAGE", &[2], false);
    let mut editing = start(&path);
    // Two columns that are one in the overview.
    let column = |x: f64| outline(&[(x, 0.0), (x + 1.0, 0.0), (x + 1.0, 64.0), (x, 64.0)]);
    edit(&mut editing, &set(column(10.0), &[-10_000.0]));
    edit(&mut editing, &set(column(11.0), &[-9998.0]));
    save(&mut editing);
    let overview = test_files::overview(&path, 1, 1);
    for row in overview.as_chunks::<32>().0 {
        assert!([-10_000.0, -9998.0].contains(&row[5]), "{}", row[5]);
    }
    assert_overviews_are_right(&path, "AVERAGE", &[2], 1.0);
}

#[test]
fn overviews_without_masks_leave_out_what_the_mask_of_the_raster_hides() {
    let (_folder, path) = folder_with(|path| {
        let place = (500_000.0, 4_983_000.0);
        test_files::write_bytes(path, (640, 64, 3), place, 10.0, |x, y, _| (x + y) as u8);
    });
    test_files::build_overviews(&path, "AVERAGE", &[2, 4], true);
    let mut editing = start(&path);
    // Three of the four columns of one pixel of the second overview, and half of one of the first.
    let hidden = placed(&[(321.0, 0.0), (324.0, 0.0), (324.0, 64.0), (321.0, 64.0)]);
    let edited = edit(&mut editing, &remove(hidden));
    assert_eq!(edited.marking, Some(NewMarking::Mask));
    save(&mut editing);
    let pixels = saved(&path, 1);
    let overview = test_files::overview(&path, 1, 2);
    for row in 0..16 {
        let seen = (0..4).map(|line| pixels[(4 * row + line) * 640 + 320]);
        let mean = seen.sum::<f64>() / 4.0;
        let found = overview[row * 160 + 80];
        assert!((found - mean).abs() <= 1.0, "{row}: {found} and not {mean}");
    }
}

#[test]
fn classes_are_not_mixed_in_overviews() {
    let (_folder, path) = folder_with(|path| {
        test_files::write_classes(path);
        test_files::give_position(path);
    });
    test_files::build_overviews(&path, "NEAREST", &[2, 4], false);
    let mut editing = start(&path);
    edit(
        &mut editing,
        &set(
            placed(&[(33.0, 21.0), (140.0, 50.0), (90.0, 170.0)]),
            &[90.0],
        ),
    );
    save(&mut editing);
    assert_overviews_are_right(&path, "NEAREST", &[2, 4], 0.0);
}

#[test]
fn an_edit_changes_the_pixels_whose_middle_is_inside_and_no_others() {
    let (_folder, path) = heights();
    let mut editing = start(&path);
    // From 10.6 to 20.4 across and from 5.5 to 8.5 down: the middles of 11 to 19, and of 5 to 7 or 8.
    let spot = placed(&[(10.6, 5.4), (20.4, 5.4), (20.4, 8.4), (10.6, 8.4)]);
    let edited = edit(&mut editing, &set(spot, &[-3.5]));
    assert_eq!((edited.pixels, edited.is_different), (27, true));
    assert_eq!(edited.values, [-3.5]);
    assert_eq!(
        edit(
            &mut editing,
            &set(
                Spot::Pixel {
                    column: 299,
                    row: 199
                },
                &[4.0]
            )
        )
        .pixels,
        1
    );
    // All that an area touches, as when a part of a file is kept.
    let area = Spot::Inside(Cut {
        shape: Shape::Area(Area {
            west: 500_995.0,
            south: 4_982_000.0,
            east: 501_015.0,
            north: 4_982_010.0,
        }),
        crs: Some(Crs::from_epsg(32631).unwrap()),
    });
    assert_eq!(edit(&mut editing, &set(area, &[8.0])).pixels, 3);

    let expected: Vec<f64> = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .map(|(x, y)| match (x, y) {
            (11..20, 5..8) => -3.5,
            (299, 199) => 4.0,
            (99..102, 99) => 8.0,
            _ => f64::from(value(x, y)),
        })
        .collect();
    assert!(unsaved(&editing, 1) == expected);
    let original = fs::read(&path).unwrap();
    assert!(editing.has_unsaved());
    save(&mut editing);
    assert!(!editing.has_unsaved());
    assert!(fs::read(&path).unwrap() != original);
    assert!(saved(&path, 1) == expected);
    assert!(unsaved(&editing, 1) == expected);
}

#[test]
fn an_outline_in_another_coordinate_system_is_converted() {
    let (_folder, path) = heights();
    let corners = [(100.0, 50.0), (140.0, 50.0), (140.0, 90.0), (100.0, 90.0)]
        .map(|(x, y)| (500_000.0 + 10.0 * x, 4_983_000.0 - 10.0 * y))
        .map(|(x, y)| geotiffy_core::transform_point(32631, 4326, x, y).unwrap());
    let cut = Cut {
        shape: Shape::Polygons(vec![vec![corners.to_vec()]]),
        crs: Some(Crs::from_epsg(4326).unwrap()),
    };
    let mut editing = start(&path);
    let pixels = edit(&mut editing, &set(Spot::Inside(cut), &[1.0])).pixels;
    assert!((1590..=1610).contains(&pixels), "{pixels}");
}

#[test]
fn every_edit_can_be_taken_back_and_made_again() {
    let (_folder, path) = heights();
    let mut editing = start(&path);
    assert!(!editing.can_undo() && !editing.undo() && !editing.redo());
    let mut states = vec![unsaved(&editing, 1)];
    let mut spots = Vec::new();
    for step in 0..5 {
        let at = f64::from(step) * 30.0;
        // Each lies partly over the one before it.
        let spot = placed(&[
            (at, 10.0),
            (at + 50.0, 10.0),
            (at + 50.0, 150.0),
            (at, 150.0),
        ]);
        edit(&mut editing, &set(spot.clone(), &[f64::from(step) - 100.0]));
        spots.push(spot);
        states.push(unsaved(&editing, 1));
    }
    for state in states.iter().rev().skip(1) {
        assert!(editing.undo());
        assert!(unsaved(&editing, 1) == *state);
    }
    assert!(!editing.undo() && !editing.has_unsaved());
    for state in &states[1..] {
        assert!(editing.redo());
        assert!(unsaved(&editing, 1) == *state);
    }
    // What follows a step that is taken back is forgotten with the next edit.
    assert!(editing.undo() && editing.undo() && editing.can_redo());
    edit(&mut editing, &set(spots[0].clone(), &[33.0]));
    assert!(!editing.can_redo());
    assert!(editing.undo());
    assert!(unsaved(&editing, 1) == states[3]);
}

#[test]
fn edits_can_be_taken_back_after_saving() {
    for overviews in [None, Some(false), Some(true)] {
        let (_folder, path) = heights();
        if let Some(beside) = overviews {
            test_files::build_overviews(&path, "AVERAGE", &[2, 4], beside);
        }
        let all = |path: &Path| -> Vec<Vec<f64>> {
            let levels = if overviews.is_some() { 3 } else { 1 };
            (0..levels)
                .map(|number| test_files::overview(path, 1, number))
                .collect()
        };
        let original = all(&path);
        let mut editing = start(&path);
        edit(
            &mut editing,
            &set(placed(&ACROSS.map(|(x, y)| (x / 5.0, y / 5.0))), &[1.0]),
        );
        save(&mut editing);
        let first = all(&path);
        edit(
            &mut editing,
            &remove(placed(&[(20.0, 20.0), (290.0, 30.0), (30.0, 190.0)])),
        );
        save(&mut editing);
        let second = all(&path);
        assert!(first != original && second != first);

        assert!(editing.undo());
        assert!(editing.has_unsaved());
        assert!(unsaved(&editing, 1) == first[0]);
        save(&mut editing);
        assert!(all(&path) == first);
        assert!(editing.undo());
        assert!(unsaved(&editing, 1) == original[0]);
        save(&mut editing);
        assert!(all(&path) == original);
        assert!(!editing.can_undo() && !editing.has_unsaved());
        assert!(editing.redo() && editing.redo());
        assert!(unsaved(&editing, 1) == second[0]);
        save(&mut editing);
        assert!(all(&path) == second);
    }
}

#[test]
fn values_mean_what_a_click_on_the_map_shows() {
    let (_folder, path) = folder_with(|path| {
        test_files::write_numbers(path, (20, 10), &[1_i16; 200]);
        test_files::describe_band(path);
    });
    let (scale, offset) = test_files::meaning(&path, 1);
    assert!((scale, offset) != (1.0, 0.0));
    let mut editing = start(&path);
    let wanted = 40.0 * scale + offset;
    let pixel = Spot::Pixel { column: 3, row: 2 };
    let edited = edit(&mut editing, &set(pixel.clone(), &[wanted + scale * 0.4]));
    // The nearest that the file can store.
    assert!(
        (edited.values[0] - wanted).abs() < 1e-9,
        "{:?}",
        edited.values
    );
    assert_eq!(unsaved(&editing, 1)[2 * 20 + 3], 40.0);
    for (value, part) in [
        (32_768.0 * scale + offset, "cannot hold"),
        (-32_769.0 * scale + offset, "cannot hold"),
        (f64::NAN, "cannot hold"),
        (f64::INFINITY, "cannot hold"),
    ] {
        let error = failure(&mut editing, &set(pixel.clone(), &[value]));
        assert!(error.contains(part), "{error}");
    }
}

#[test]
fn what_cannot_be_done_is_an_error_and_changes_nothing() {
    let (_folder, path) = heights();
    let mut editing = start(&path);
    let whole = Spot::Everywhere;
    let with_bands = |bands: &[usize]| Edit {
        bands: bands.to_vec(),
        ..set(Spot::Everywhere, &[1.0])
    };
    let far = [(400.0, 400.0), (500.0, 400.0), (500.0, 500.0)];
    let tiny = [(10.6, 10.6), (10.9, 10.6), (10.9, 10.9)];
    for (edit, part) in [
        (set(whole.clone(), &[NODATA]), "stands for no data"),
        (set(whole.clone(), &[1e39]), "cannot hold 1"),
        (set(whole.clone(), &[]), "0 values are given for 1 bands"),
        (
            set(whole.clone(), &[1.0, 2.0]),
            "2 values are given for 1 bands",
        ),
        (with_bands(&[2]), "there is no band 2"),
        (with_bands(&[0]), "there is no band 0"),
        (with_bands(&[1, 1]), "named twice"),
        (
            set(
                Spot::Pixel {
                    column: 300,
                    row: 0,
                },
                &[1.0],
            ),
            "outside",
        ),
        (
            set(
                Spot::Pixel {
                    column: 0,
                    row: 200,
                },
                &[1.0],
            ),
            "outside",
        ),
        (set(placed(&far), &[1.0]), "outside the file"),
        (set(placed(&tiny), &[1.0]), "no pixel has its middle inside"),
    ] {
        let error = failure(&mut editing, &edit);
        assert!(error.contains(part), "{error}");
        assert!(!editing.can_undo() && !editing.has_unsaved());
    }
    // Pixels that have the value already are no change to take back.
    let first = set(Spot::Pixel { column: 4, row: 0 }, &[3.0]);
    let edited = editing.edit(&first, &mut go_on).unwrap();
    assert_eq!((edited.pixels, edited.is_different), (1, false));
    assert!(!editing.can_undo());

    let (_folder, path) = folder_with(test_files::write_complex);
    let error = failure(&mut start(&path), &set(whole, &[1.0]));
    assert!(error.contains("which cannot be changed"), "{error}");
}

#[test]
fn bands_can_get_values_of_their_own() {
    let (_folder, path) = folder_with(test_files::write_multispectral);
    let mut editing = start(&path);
    let shape = [(100.0, 50.0), (200.0, 50.0), (200.0, 60.0), (100.0, 60.0)];
    edit(
        &mut editing,
        &set(outline(&shape), &[11.0, 12.0, 13.0, 14.0]),
    );
    let some = Edit {
        bands: vec![4, 2],
        ..set(outline(&shape[..3]), &[44.0, 22.0])
    };
    edit(&mut editing, &some);
    save(&mut editing);
    let at = |x: usize, y: usize| -> Vec<f64> {
        (1..=5)
            .map(|band| saved(&path, band)[y * WIDTH + x])
            .collect()
    };
    // The opacity was 0 in the left half: a pixel that gets a value can be seen.
    assert_eq!(at(101, 59), [11.0, 12.0, 13.0, 14.0, 255.0]);
    assert_eq!(at(199, 50), [11.0, 22.0, 13.0, 44.0, 255.0]);
    assert_eq!(at(99, 55), [1.0, 2.0, 3.0, 4.0, 0.0]);
}

#[test]
fn pixels_lose_their_data_the_way_the_file_says_it() {
    let shape = [(140.0, 50.0), (160.0, 50.0), (160.0, 60.0), (140.0, 60.0)];
    let inside =
        |index: usize| (140..160).contains(&(index % WIDTH)) && (50..60).contains(&(index / WIDTH));
    for hiding in [Hiding::Mask, Hiding::Opacity] {
        let (_folder, path) = folder_with(|path| test_files::write_half_hidden(path, hiding));
        let mut editing = start(&path);
        assert_eq!(edit(&mut editing, &remove(outline(&shape))).marking, None);
        save(&mut editing);
        for (index, seen) in test_files::visible(&path).into_iter().enumerate() {
            assert_eq!(
                seen,
                index % WIDTH >= WIDTH / 2 && !inside(index),
                "{hiding:?} {index}"
            );
        }
        // And with a value they have data again.
        edit(&mut editing, &set(outline(&shape), &[7.0]));
        save(&mut editing);
        for (index, seen) in test_files::visible(&path).into_iter().enumerate() {
            assert_eq!(
                seen,
                index % WIDTH >= WIDTH / 2 || inside(index),
                "{hiding:?} {index}"
            );
        }
    }
    let (_folder, path) = heights();
    let mut editing = start(&path);
    assert_eq!(edit(&mut editing, &remove(placed(&shape))).marking, None);
    save(&mut editing);
    for (index, value) in saved(&path, 1).into_iter().enumerate() {
        assert_eq!(value == NODATA, inside(index));
    }
}

#[test]
fn a_file_that_cannot_mark_missing_data_gets_a_value_that_is_not_in_use() {
    let spot = || placed(&[(10.0, 10.0), (20.0, 10.0), (20.0, 20.0), (10.0, 20.0)]);
    let bytes = |values: fn(usize, usize, usize) -> u8| {
        folder_with(|path| {
            test_files::write_bytes(path, (64, 64, 3), (500_000.0, 4_983_000.0), 10.0, values);
            test_files::build_overviews(path, "AVERAGE", &[2, 4], false);
        })
    };
    for (values, expected) in [
        (
            (|x, y, _| (x + y) as u8) as fn(usize, usize, usize) -> u8,
            255.0,
        ),
        (|x, _, _| if x < 32 { 255 } else { 9 }, 0.0),
        // 255 and 0 are taken, and the means of both too.
        (
            |x, _, band| if (x + band) % 2 == 0 { 255 } else { 0 },
            254.0,
        ),
    ] {
        let (_folder, path) = bytes(values);
        let mut editing = start(&path);
        let marking = edit(&mut editing, &remove(spot())).marking;
        assert_eq!(marking, Some(NewMarking::Nodata(expected)));
        save(&mut editing);
        let raster = Raster::open(&path).unwrap();
        assert!(
            raster
                .info()
                .bands
                .iter()
                .all(|band| band.nodata == Some(expected))
        );
        let hidden = test_files::visible(&path)
            .into_iter()
            .filter(|seen| !seen)
            .count();
        assert_eq!(hidden, 100);
        drop(raster);
        assert!(editing.undo());
        assert_eq!(editing.description().nodata, None);
        save(&mut editing);
        assert_eq!(Raster::open(&path).unwrap().info().bands[0].nodata, None);
    }

    // A value that is only in an overview would hide pixels there.
    let (_folder, path) = bytes(|x, y, _| (x + y) as u8);
    test_files::spoil_overviews(&path, 255.0);
    // 0 is in the first pixel, and 254 in none.
    let marking = edit(&mut start(&path), &remove(spot())).marking;
    assert_eq!(marking, Some(NewMarking::Nodata(254.0)));

    let numbers = |write: fn(&Path)| {
        let (folder, path) = folder_with(write);
        let mut editing = start(&path);
        let marking = edit(&mut editing, &remove(Spot::Pixel { column: 1, row: 0 })).marking;
        save(&mut editing);
        (folder, path, marking.unwrap())
    };
    let (_folder, path, marking) =
        numbers(|path| test_files::write_numbers(path, (2, 1), &[1.5_f32, 2.5]));
    assert!(matches!(marking, NewMarking::Nodata(value) if value.is_nan()));
    assert!(saved(&path, 1)[1].is_nan());
    assert!(
        Raster::open(&path).unwrap().info().bands[0]
            .nodata
            .unwrap()
            .is_nan()
    );
    let (_folder, _path, marking) =
        numbers(|path| test_files::write_numbers(path, (3, 1), &[-9999_i32, 5, i32::MIN]));
    assert_eq!(marking, NewMarking::Nodata(f64::from(i32::MAX)));
    let (_folder, _path, marking) =
        numbers(|path| test_files::write_numbers(path, (2, 1), &[7_u16, 5]));
    assert_eq!(marking, NewMarking::Nodata(65_535.0));
}

#[test]
fn a_file_whose_values_are_all_in_use_gets_a_mask() {
    for overviews in [None, Some(false), Some(true)] {
        let (_folder, path) = folder_with(|path| {
            let place = (500_000.0, 4_983_000.0);
            test_files::write_bytes(path, (600, 64, 3), place, 10.0, |x, _, _| x as u8);
        });
        if let Some(beside) = overviews {
            test_files::build_overviews(&path, "AVERAGE", &[2, 4], beside);
        }
        let mut editing = start(&path);
        let shape = [(500.0, 10.0), (520.0, 10.0), (520.0, 20.0), (500.0, 20.0)];
        let some = Edit {
            bands: vec![1],
            ..remove(placed(&shape))
        };
        assert!(failure(&mut editing, &some).contains("hides a pixel in all bands"));
        let edited = edit(&mut editing, &remove(placed(&shape)));
        assert_eq!(
            (edited.pixels, edited.marking),
            (200, Some(NewMarking::Mask))
        );
        let expected = |index: usize| {
            !((500..520).contains(&(index % 600)) && (10..20).contains(&(index / 600)))
        };
        let view = editing.view().unwrap();
        let shown = Raster::open_edited(&view).unwrap();
        assert!(shown.info().has_mask);
        let shown = PlacedRaster::new(shown, None).unwrap();
        for index in 0..600 * 25 {
            let (x, y) = ((index % 600) as f64 + 0.5, (index / 600) as f64 + 0.5);
            let place = (500_000.0 + 10.0 * x, 4_983_000.0 - 10.0 * y);
            let pixel = shown.identify(place).unwrap().unwrap();
            assert_eq!(pixel.is_hidden, !expected(index), "{index}");
        }
        drop(shown);
        save(&mut editing);
        let visible = test_files::visible(&path);
        assert!(
            visible
                .into_iter()
                .enumerate()
                .all(|(index, seen)| seen == expected(index))
        );
        if overviews == Some(false) {
            assert_overviews_are_right(&path, "AVERAGE", &[2, 4], 1.0);
        }
        // Taken back, nothing is hidden, also once that is saved.
        assert!(editing.undo());
        assert!(
            !Raster::open_edited(&editing.view().unwrap())
                .unwrap()
                .info()
                .has_mask
        );
        save(&mut editing);
        assert!(test_files::visible(&path).into_iter().all(|seen| seen));
        assert!(editing.redo());
        save(&mut editing);
        let visible = test_files::visible(&path);
        assert!(
            visible
                .into_iter()
                .enumerate()
                .all(|(index, seen)| seen == expected(index))
        );
    }
}
