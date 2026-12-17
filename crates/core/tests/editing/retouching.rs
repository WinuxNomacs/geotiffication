//! Filling from around, raising, multiplying, smoothing, and the strokes of a brush.

use std::collections::HashSet;

use super::*;

const SIDE: (usize, usize) = (1100, 700);

/// Varied heights over several pieces, with nodata -9999 and no position.
fn write_ground(path: &Path) {
    let values: Vec<f32> = (0..SIDE.0 * SIDE.1)
        .map(|index| {
            let (x, y) = (index % SIDE.0, index / SIDE.0);
            ((x * 7 + y * 13) % 251) as f32 + x as f32 * 0.01
        })
        .collect();
    test_files::write_numbers(path, SIDE, &values);
    test_files::set_nodata(path, NODATA);
}

type Drawn = fn(&[(f64, f64)]) -> Spot;

/// Pixels from `west` to `east` and from `north` to `south`, without the last ones, drawn as [`outline`] or [`placed`] does.
fn rectangle(
    draw: Drawn,
    (west, north): (usize, usize),
    (east, south): (usize, usize),
) -> (Spot, Vec<(usize, usize)>) {
    let (west, north, east, south) = (west as f64, north as f64, east as f64, south as f64);
    let spot = draw(&[(west, north), (east, north), (east, south), (west, south)]);
    let pixels = (north as usize..south as usize)
        .flat_map(|y| (west as usize..east as usize).map(move |x| (x, y)))
        .collect();
    (spot, pixels)
}

fn change(spot: Spot, change: Change) -> Edit {
    Edit {
        spot,
        bands: Vec::new(),
        change,
    }
}

fn fill(spot: Spot, distance: Option<usize>, only_gaps: bool) -> Edit {
    change(
        spot,
        Change::Fill {
            distance,
            only_gaps,
            smoothing: None,
        },
    )
}

#[test]
fn filled_pixels_get_what_gdal_fills_them_with_also_across_pieces() {
    let (folder, path) = folder_with(write_ground);
    let before = saved(&path, 1);
    // Across the edges of pieces, which are at least 512 pixels wide.
    let (spot, pixels) = rectangle(outline, (480, 300), (600, 540));
    let mut editing = start(&path);
    let edited = edit(&mut editing, &fill(spot, Some(70), false));
    assert_eq!(
        (edited.pixels, edited.out_of_reach),
        (pixels.len() as u64, 0)
    );
    let now = unsaved(&editing, 1);

    let holed = folder.path().join("holed.tif");
    fs::copy(&path, &holed).unwrap();
    test_files::make_holes(&holed, &pixels);
    let expected = test_files::gdal_fill(&holed, 70.0);
    let filled: HashSet<_> = pixels.into_iter().collect();
    for (index, (&now, &before)) in now.iter().zip(&before).enumerate() {
        let (x, y) = (index % SIDE.0, index / SIDE.0);
        match filled.contains(&(x, y)) {
            // Float32 holds about 7 digits.
            true => assert!(
                (now - expected[index]).abs() < 1e-3,
                "{x}, {y}: {now} {}",
                expected[index]
            ),
            false => assert_eq!(now, before, "{x}, {y}"),
        }
    }
}

#[test]
fn smoothing_what_is_filled_changes_only_that_also_across_pieces() {
    let (_folder, path) = folder_with(write_ground);
    let before = saved(&path, 1);
    let (spot, chosen) = rectangle(outline, (480, 460), (560, 540));
    let mut editing = start(&path);
    let mut filled = |smoothing| {
        let asked = Change::Fill {
            // Just far enough, so that the margin for smoothing is needed too.
            distance: Some(46),
            only_gaps: false,
            smoothing,
        };
        let edited = edit(&mut editing, &change(spot.clone(), asked));
        assert_eq!(edited.pixels, chosen.len() as u64);
        let now = unsaved(&editing, 1);
        editing.undo();
        now
    };
    let radius = 5;
    let (plain, smooth) = (filled(None), filled(Some(radius)));
    let sigma = radius as f64 / 2.0;
    let mut changed = 0;
    for (index, &value) in smooth.iter().enumerate() {
        let (x, y) = (index % SIDE.0, index / SIDE.0);
        if !((480..560).contains(&x) && (460..540).contains(&y)) {
            assert_eq!(value, before[index], "{x}, {y}");
            continue;
        }
        let (mut sum, mut total) = (0.0, 0.0);
        for row in y - radius..=y + radius {
            for column in x - radius..=x + radius {
                let distance = column.abs_diff(x).pow(2) + row.abs_diff(y).pow(2);
                let weight = (-(distance as f64) / (2.0 * sigma * sigma)).exp();
                sum += plain[row * SIDE.0 + column] * weight;
                total += weight;
            }
        }
        assert!((value - sum / total).abs() < 1e-3, "{x}, {y}: {value}");
        changed += usize::from(value != plain[index]);
    }
    assert!(changed > chosen.len() / 2, "{changed}");
}

#[test]
fn filling_only_gaps_leaves_the_data_and_everything_can_only_have_its_gaps_filled() {
    let (folder, path) = folder_with(|path| test_files::write(path, "DEFLATE"));
    let holes = [(10, 10), (11, 10), (150, 100), (299, 199), (0, 0)];
    test_files::make_holes(&path, &holes);
    let before = saved(&path, 1);
    let reference = folder.path().join("reference.tif");
    fs::copy(&path, &reference).unwrap();
    let expected = test_files::gdal_fill(&reference, 100.0);

    let mut editing = start(&path);
    // Without only_gaps, which "Everywhere" cannot do without.
    let edited = edit(&mut editing, &fill(Spot::Everywhere, None, false));
    assert_eq!(edited.out_of_reach, 0);
    let now = unsaved(&editing, 1);
    for (index, (&now, &before)) in now.iter().zip(&before).enumerate() {
        match before == NODATA {
            true => assert!((now - expected[index]).abs() < 1e-3, "{index}"),
            false => assert_eq!(now, before, "{index}"),
        }
    }

    // In a drawn outline, only its gaps.
    editing.undo();
    let (spot, _) = rectangle(placed, (5, 5), (20, 20));
    let edited = edit(&mut editing, &fill(spot, None, true));
    // Two gaps lie inside.
    assert_eq!(edited.pixels, 2);
    let now = unsaved(&editing, 1);
    assert!((now[10 * WIDTH + 10] - expected[10 * WIDTH + 10]).abs() < 1e-3);
    assert_eq!(now[100 * WIDTH + 150], NODATA);
    assert_eq!(now[9 * WIDTH + 10], before[9 * WIDTH + 10]);
}

#[test]
fn filled_pixels_that_were_hidden_are_shown_and_those_out_of_reach_stay_hidden() {
    for hiding in [Hiding::Mask, Hiding::Opacity] {
        let (_folder, path) = folder_with(|path| test_files::write_half_hidden(path, hiding));
        let mut editing = start(&path);
        let edited = edit(&mut editing, &fill(Spot::Everywhere, Some(5), true));
        // The hidden half is 150 columns wide, and the data begins at its edge.
        let half = (WIDTH / 2) as u64;
        assert_eq!(
            edited.out_of_reach,
            (half - 5) * HEIGHT as u64,
            "{hiding:?}"
        );
        save(&mut editing);
        let visible = test_files::visible(&path);
        let values = saved(&path, 1);
        for x in [0, 144, 145, 149] {
            assert_eq!(visible[x], x >= 145, "{hiding:?} {x}");
        }
        // The nearest data in each quarter lies in the first column with data, which holds 100.
        assert_eq!(values[149], 100.0, "{hiding:?}");
        assert_eq!(values[144], 60_000.0, "{hiding:?}");
    }
}

#[test]
fn raising_and_multiplying_change_what_pixels_mean_and_cut_off_what_does_not_fit() {
    let (_folder, path) = folder_with(|path| {
        test_files::write_numbers(path, (20, 10), &[1_i16; 200]);
        test_files::describe_band(path);
    });
    let (scale, offset) = test_files::meaning(&path, 1);
    let mut editing = start(&path);
    // One pixel is far up already.
    edit(
        &mut editing,
        &set(
            Spot::Pixel { column: 0, row: 0 },
            &[32_000.0 * scale + offset],
        ),
    );
    let edited = edit(
        &mut editing,
        &change(Spot::Everywhere, Change::Add(vec![1000.0 * scale])),
    );
    assert_eq!(edited.cut_off, 1);
    let now = unsaved(&editing, 1);
    assert_eq!((now[0], now[1]), (32_767.0, 1001.0));

    // What the pixels mean is multiplied, not what the file stores: (1001 * 0.1 - 20) * 2 = 160.2, stored as 1802.
    let (spot, _) = rectangle(outline, (1, 0), (2, 1));
    let edited = edit(&mut editing, &change(spot, Change::Multiply(vec![2.0])));
    assert_eq!(edited.cut_off, 0);
    let now = unsaved(&editing, 1);
    assert_eq!((now[1], now[2]), (1802.0, 1001.0));
}

#[test]
fn raising_leaves_pixels_without_data_and_steps_over_the_nodata_value() {
    let (_folder, path) = heights();
    test_files::make_holes(&path, &[(1, 0)]);
    let before = saved(&path, 1);
    let mut editing = start(&path);
    // The first pixel holds 0. Lowered by 9999 it would be the nodata value.
    let edited = edit(
        &mut editing,
        &change(Spot::Everywhere, Change::Add(vec![NODATA])),
    );
    assert_eq!(edited.cut_off, 0);
    let now = unsaved(&editing, 1);
    assert_eq!(now[1], NODATA);
    assert!(
        now[0] != NODATA && (now[0] - NODATA).abs() < 1e-3,
        "{}",
        now[0]
    );
    assert_eq!(now[2], before[2] + NODATA);
}

/// Each pixel of `part` worked out by itself, as smoothing is described.
fn smoothed_by_hand(values: &[f64], width: usize, radius: usize, (x, y): (usize, usize)) -> f64 {
    let height = values.len() / width;
    let sigma = radius as f64 / 2.0;
    let (mut sum, mut total) = (0.0, 0.0);
    for other_y in y.saturating_sub(radius)..(y + radius + 1).min(height) {
        for other_x in x.saturating_sub(radius)..(x + radius + 1).min(width) {
            let value = values[other_y * width + other_x];
            if value == NODATA {
                continue;
            }
            let (dx, dy) = (other_x.abs_diff(x), other_y.abs_diff(y));
            let weight = (-((dx * dx + dy * dy) as f64) / (2.0 * sigma * sigma)).exp();
            sum += value * weight;
            total += weight;
        }
    }
    sum / total
}

#[test]
fn smoothing_gives_each_pixel_the_weighted_mean_of_those_around_it_also_across_pieces() {
    let (_folder, path) = folder_with(write_ground);
    let (spot, pixels) = rectangle(outline, (500, 330), (560, 380));
    test_files::make_holes(&path, &[(520, 350), (600, 360)]);
    let before = saved(&path, 1);
    let mut editing = start(&path);
    edit(&mut editing, &change(spot, Change::Smooth { radius: 6 }));
    let now = unsaved(&editing, 1);
    let all = before.clone();
    for (index, (&now, &before)) in now.iter().zip(&before).enumerate() {
        let (x, y) = (index % SIDE.0, index / SIDE.0);
        match pixels.contains(&(x, y)) && before != NODATA {
            true => {
                let expected = smoothed_by_hand(&all, SIDE.0, 6, (x, y));
                assert!((now - expected).abs() < 1e-3, "{x}, {y}: {now} {expected}");
            }
            false => assert_eq!(now, before, "{x}, {y}"),
        }
    }
}

#[test]
fn a_brush_stroke_changes_the_pixels_near_its_line() {
    let (_folder, path) = heights();
    let mut editing = start(&path);
    // In columns and rows, where pixels are 10 metres wide and the top left corner lies at (500000, 4983000).
    let stroke = |line: &[(f64, f64)], radius| Spot::Stroke {
        line: (line.iter())
            .map(|(x, y)| (500_000.0 + 10.0 * x, 4_983_000.0 - 10.0 * y))
            .collect(),
        crs: None,
        radius,
    };
    // A click: the middles at most 3 pixels from that of pixel 10, 10.
    let edited = edit(&mut editing, &set(stroke(&[(10.5, 10.5)], 3.0), &[1.0]));
    assert_eq!(edited.pixels, 29);
    let edited = edit(
        &mut editing,
        &set(stroke(&[(50.5, 20.5), (80.5, 20.5)], 2.0), &[2.0]),
    );
    // Rows at 0 and 2 from the line, then 1 from it: 31, 31 + 4 and 31 + 2 pixels.
    assert_eq!(edited.pixels, 2 * 31 + 35 + 2 * 33);
    let now = unsaved(&editing, 1);
    assert_eq!(now[20 * WIDTH + 60], 2.0);
    assert_eq!(now[22 * WIDTH + 60], 2.0);
    assert!(now[23 * WIDTH + 60] != 2.0);
    // The same line drawn on a map in degrees.
    let (utm, degrees) = (
        Crs::from_epsg(32631).unwrap(),
        Crs::from_epsg(4326).unwrap(),
    );
    let ends = [(500_505.0, 4_982_795.0), (500_805.0, 4_982_795.0)];
    let ends = geotiffy_core::convert_points(&utm, &degrees, &ends).unwrap();
    let drawn = Spot::Stroke {
        line: ends.into_iter().map(Option::unwrap).collect(),
        crs: Some(degrees),
        // Not 2, since converting moves the line by a little, and whole rows lie 2 pixels from it.
        radius: 2.5,
    };
    let edited = edit(&mut editing, &set(drawn, &[4.0]));
    // Rows at 0, 1 and 2 from the line: 31 + 4, 31 + 4 and 31 + 2 pixels.
    assert_eq!(edited.pixels, 35 + 2 * 35 + 2 * 33);
    assert_eq!(unsaved(&editing, 1)[22 * WIDTH + 60], 4.0);
    // Partly outside the file, and wholly.
    let edited = edit(
        &mut editing,
        &set(stroke(&[(-1.5, 0.5), (1.5, 0.5)], 1.0), &[3.0]),
    );
    assert_eq!(edited.pixels, 3 + 2);
    let error = failure(&mut editing, &set(stroke(&[(-10.0, -10.0)], 2.0), &[3.0]));
    assert!(error.contains("outside the file"), "{error}");
    let error = failure(&mut editing, &set(stroke(&[(5.0, 5.0)], 0.0), &[3.0]));
    assert!(error.contains("radius above 0"), "{error}");
}

#[test]
fn edits_that_cannot_work_out_new_values_are_errors_and_change_nothing() {
    let (_folder, path) = heights();
    test_files::make_holes(&path, &[(0, 0), (1, 0), (0, 1), (1, 1)]);
    let mut editing = start(&path);
    let (holes, _) = rectangle(placed, (0, 0), (2, 2));
    for (asked, part) in [
        (Change::Smooth { radius: 1 }, "hold no data"),
        (Change::Add(vec![1.0]), "hold no data"),
        (Change::Smooth { radius: 0 }, "from 1 to 50"),
        (Change::Smooth { radius: 51 }, "from 1 to 50"),
        (
            Change::Fill {
                distance: None,
                only_gaps: true,
                smoothing: Some(51),
            },
            "from 1 to 50",
        ),
        (
            Change::Add(vec![1.0, 2.0]),
            "2 values are given for 1 bands",
        ),
        (Change::Multiply(vec![f64::NAN]), "not a number"),
        (
            Change::Fill {
                distance: Some(0),
                only_gaps: false,
                smoothing: None,
            },
            "from 1 to 1000",
        ),
        (
            Change::Fill {
                distance: Some(1001),
                only_gaps: false,
                smoothing: None,
            },
            "from 1 to 1000",
        ),
    ] {
        let error = failure(&mut editing, &change(holes.clone(), asked));
        assert!(error.contains(part), "{error}");
    }
    let (wide, _) = rectangle(placed, (100, 50), (200, 150));
    let error = failure(&mut editing, &fill(wide.clone(), None, true));
    assert!(error.contains("no gaps to fill"), "{error}");
    assert!(!editing.can_undo());
    edit(&mut editing, &remove(wide));
    let before = unsaved(&editing, 1);
    let (inner, _) = rectangle(placed, (120, 70), (180, 130));
    let error = failure(&mut editing, &fill(inner, Some(1), true));
    assert!(error.contains("no data lies near enough"), "{error}");
    assert_eq!(unsaved(&editing, 1), before);

    let (_folder, path) = folder_with(test_files::write_classes);
    let mut editing = start(&path);
    let error = failure(
        &mut editing,
        &change(Spot::Everywhere, Change::Smooth { radius: 2 }),
    );
    assert!(error.contains("classes"), "{error}");
    let smoothly = Change::Fill {
        distance: None,
        only_gaps: true,
        smoothing: Some(2),
    };
    let error = failure(&mut editing, &change(Spot::Everywhere, smoothly));
    assert!(error.contains("classes"), "{error}");
    // Classes are filled with the nearest value, never one between.
    let (spot, _) = rectangle(outline, (10, 10), (15, 11));
    edit(&mut editing, &fill(spot, None, false));
    let now = unsaved(&editing, 1);
    assert!(now.iter().all(|&value| value == 10.0 || value == 90.0));

    let (_folder, path) = folder_with(|path| test_files::write_half_hidden(path, Hiding::Opacity));
    let mut editing = start(&path);
    let opacity = Edit {
        spot: Spot::Everywhere,
        bands: vec![2],
        change: Change::Add(vec![1.0]),
    };
    let error = failure(&mut editing, &opacity);
    assert!(error.contains("how opaque"), "{error}");
}
