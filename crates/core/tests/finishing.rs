use std::fs;
use std::path::{Path, PathBuf};

use geotiffy_core::{
    Area, Channel, Colours, Drawing, Light, PlacedRaster, Range, Raster, Rule, Smoothing, Style,
    UniqueValues,
};
use tempfile::TempDir;
use test_files::{HEIGHT, WIDTH, value};

const CORNER: (f64, f64) = (500_000.0, 4_983_000.0);

fn file(write: impl FnOnce(&Path)) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("map.tif");
    write(&path);
    (folder, path)
}

fn hills(path: &Path) {
    test_files::write_hills(path, 32631, CORNER, (10.0, -10.0));
}

fn placed(path: &Path) -> PlacedRaster {
    PlacedRaster::new(Raster::open(path).unwrap(), None).unwrap()
}

fn pixel(drawing: &Drawing, column: usize, row: usize) -> [u8; 4] {
    drawing.picture.rgba.as_chunks().0[row * drawing.picture.width + column]
}

#[test]
fn hidden_values_are_not_drawn_and_count_for_no_range() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let raster = placed(&path);
    let mut style = Style::grey(Channel::new(1, Rule::Extremes));
    style.finish.hidden = vec![
        Range::new(0.0, 100.0).unwrap(),
        Range::new(570.0, 1e9).unwrap(),
    ];
    let style = raster.raster().find_ranges(&style).unwrap();
    let range = style.channels()[0].range.unwrap();
    assert_eq!((range.low(), range.high()), (100.25, 569.5));
    let drawing = raster.draw(&style, raster.extent(), WIDTH, HEIGHT).unwrap();
    for (column, row) in [(0, 0), (100, 40), (150, 60), (299, 199)] {
        let is_hidden = !(100.25..570.0).contains(&f64::from(value(column, row)));
        assert_eq!(pixel(&drawing, column, row)[3] == 0, is_hidden);
    }
}

#[test]
fn hidden_heights_give_no_slope_to_the_pixels_beside_them() {
    let (_folder, path) = file(hills);
    let raster = placed(&path);
    let light = Light::USUAL;
    let mut relief = Style::from(Colours::Relief { band: 1, light });
    let draw = |style: &Style| raster.draw(style, raster.extent(), WIDTH, HEIGHT).unwrap();
    let plain = draw(&relief);
    relief.finish.hidden = vec![Range::new(20.0, 1e9).unwrap()];
    let drawing = draw(&relief);
    let is_hidden = |x: usize, y: usize| test_files::hill(x, y) >= 20.0;
    let (mut beside, mut changed) = (0, 0);
    for y in 1..HEIGHT - 1 {
        for x in 1..WIDTH - 1 {
            let (one, other) = (pixel(&plain, x, y), pixel(&drawing, x, y));
            if is_hidden(x, y) {
                assert_eq!(other[3], 0, "{x}, {y}");
            } else if (y - 1..=y + 1).any(|y| (x - 1..=x + 1).any(|x| is_hidden(x, y))) {
                beside += 1;
                changed += usize::from(one != other);
            } else {
                assert_eq!(one, other, "{x}, {y}");
            }
        }
    }
    // Where the ground is even, the slope stays the same without them.
    assert!(changed * 4 > beside, "{changed} of {beside}");
}

/// Such as the black edge of a photograph that has been turned.
#[test]
fn in_colour_a_pixel_is_hidden_when_every_band_holds_a_hidden_value() {
    let (_folder, path) = file(test_files::write_satellite);
    let raster = placed(&path);
    let mut style = raster.raster().first_style().unwrap();
    style.finish.hidden = vec![Range::new(1000.0, 1099.0).unwrap()];
    let drawing = raster.draw(&style, raster.extent(), WIDTH, HEIGHT).unwrap();
    assert_eq!(pixel(&drawing, 50, 50)[3], 255);
    for band in [2, 3] {
        let (low, high) = (1000.0 * band as f64, 1000.0 * band as f64 + 49.0);
        style.finish.hidden.extend(Range::new(low, high));
    }
    let drawing = raster.draw(&style, raster.extent(), WIDTH, HEIGHT).unwrap();
    assert_eq!(pixel(&drawing, 49, 50)[3], 0);
    assert_eq!(pixel(&drawing, 50, 50)[3], 255);
}

#[test]
fn smoothing_leaves_no_steps_and_no_seams() {
    let (_folder, path) = file(hills);
    let raster = placed(&path);
    let mut style = raster.raster().first_style().unwrap();
    // Seen so closely that each pixel is ten pixels wide.
    let area = |column: f64| Area {
        west: CORNER.0 + 1000.3 + column,
        east: CORNER.0 + 1000.3 + column + 64.0,
        north: CORNER.1 - 500.7,
        south: CORNER.1 - 564.7,
    };
    let steps = |drawing: &Drawing| {
        let row = (1..64).map(|x| pixel(drawing, x, 9)[0].abs_diff(pixel(drawing, x - 1, 9)[0]));
        row.max().unwrap()
    };
    let rough = steps(&raster.draw(&style, area(0.0), 64, 64).unwrap());
    for smoothing in [Smoothing::Bilinear, Smoothing::Cubic] {
        style.finish.smoothing = smoothing;
        let whole = raster.draw(&style, area(0.0), 64, 64).unwrap();
        assert!(steps(&whole) < rough, "{smoothing:?}");
        let next = raster.draw(&style, area(32.0), 64, 64).unwrap();
        for row in 0..64 {
            for column in 0..32 {
                let (one, other) = (pixel(&whole, column + 32, row), pixel(&next, column, row));
                assert!(one[0].abs_diff(other[0]) <= 1, "{column}, {row}");
            }
        }
    }
}

#[test]
fn a_file_opens_in_the_style_kept_beside_it() {
    let (_folder, path) = file(hills);
    let raster = Raster::open(&path).unwrap();
    assert!(raster.saved_style().is_none());
    let mut style = raster.first_style().unwrap();
    style.finish.brightness = 12.0;
    let beside = Style::beside(&path);
    assert_eq!(beside.file_name().unwrap(), "map.tif.style.json");
    style.save(&beside, &[&path], false).unwrap();
    assert_eq!(raster.saved_style().unwrap().unwrap(), style);

    // Once more, but only when that is allowed, and never over the raster itself.
    let before = fs::read(&beside).unwrap();
    style.finish.brightness = -12.0;
    let problem = style.save(&beside, &[&path], false).unwrap_err();
    assert!(problem.to_string().contains("exists already"), "{problem}");
    assert_eq!(fs::read(&beside).unwrap(), before);
    style.save(&beside, &[&path], true).unwrap();
    assert_eq!(raster.saved_style().unwrap().unwrap(), style);
    let raster_before = fs::read(&path).unwrap();
    assert!(style.save(&path, &[&path], true).is_err());
    assert_eq!(fs::read(&path).unwrap(), raster_before);
    let nowhere = path.with_file_name("gone").join("map.style.json");
    let problem = style.save(&nowhere, &[&path], true).unwrap_err();
    assert!(
        problem.to_string().contains("there is no folder"),
        "{problem}"
    );
}

#[test]
fn a_saved_style_that_cannot_be_used_says_why() {
    let (_folder, path) = file(hills);
    let raster = Raster::open(&path).unwrap();
    let beside = Style::beside(&path);
    let problem = || raster.saved_style().unwrap().unwrap_err().to_string();

    fs::write(&beside, "{\"geotiffy_style\": 1, \"show\"").unwrap();
    assert!(problem().contains("damaged"), "{}", problem());
    fs::write(&beside, "{\"geotiffy_style\": 99}").unwrap();
    assert!(problem().contains("later version"), "{}", problem());
    let huge = fs::File::create(&beside).unwrap();
    huge.set_len(1 << 40)
        .or_else(|_| huge.set_len(1 << 28))
        .unwrap();
    drop(huge);
    assert!(problem().contains("too large"), "{}", problem());

    let other = Style::grey(Channel::new(7, Rule::USUAL));
    other.save(&beside, &[&path], true).unwrap();
    assert!(problem().contains("band 7"), "{}", problem());
    assert!(problem().contains("map.tif.style.json"), "{}", problem());
}

/// The values of a 32-bit file are no round numbers in 64 bits, and the colours are found by comparing them.
#[test]
fn unique_values_still_match_after_they_have_been_saved() {
    let (_folder, path) = file(|path| test_files::write_pixel(path, 1, 0.1_f32));
    let raster = placed(&path);
    let style = Colours::Values(UniqueValues::new(1)).into();
    let style = raster.raster().find_ranges(&style).unwrap();
    let beside = Style::beside(&path);
    style.save(&beside, &[&path], false).unwrap();
    let saved = Style::load(&beside).unwrap();
    // The same as text, as a script passes it on.
    let text = saved.to_json().unwrap();
    assert_eq!(text.trim(), fs::read_to_string(&beside).unwrap().trim());
    assert_eq!(Style::from_json(&text).unwrap(), saved);
    let error = Style::from_json("{}").unwrap_err().to_string();
    assert_eq!(
        error,
        "cannot use the style: it is not a style made by Geotiffy"
    );
    let draw = |style: &Style| raster.draw(style, raster.extent(), 1, 1).unwrap();
    assert_eq!(draw(&saved), draw(&style));
    assert_ne!(pixel(&draw(&saved), 0, 0), [128, 128, 128, 255]);

    let mut hiding = style;
    hiding.finish.hidden.extend(Range::new(0.1, 0.1));
    assert_eq!(pixel(&draw(&hiding), 0, 0)[3], 0);
}

#[test]
fn a_whole_raster_is_drawn_no_finer_than_it_is() {
    let (_folder, path) = file(hills);
    let raster = placed(&path);
    let style = raster.raster().first_style().unwrap();
    for (longest, expected) in [(5000, (300, 200)), (150, (150, 100)), (1, (1, 1))] {
        let picture = raster.draw_whole(&style, longest).unwrap().picture;
        assert_eq!((picture.width, picture.height), expected);
    }
}
