use std::path::{Path, PathBuf};

use geotiffication_core::{
    Area, Channel, Classes, Colours, Drawing, PlacedRaster, Ramp, Raster, Rule, Split, Style,
    UniqueValues, Within,
};
use tempfile::TempDir;
use test_files::{HEIGHT, WIDTH, value};

fn file(write: impl FnOnce(&Path)) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.tif");
    write(&path);
    (folder, path)
}

fn placed(path: &Path) -> PlacedRaster {
    PlacedRaster::new(Raster::open(path).unwrap(), None).unwrap()
}

fn pixel(drawing: &Drawing, column: usize, row: usize) -> [u8; 4] {
    drawing.picture.rgba.as_chunks().0[row * drawing.picture.width + column]
}

fn classes(split: Split, count: usize) -> Style {
    let channel = Channel::new(1, Rule::Extremes);
    Colours::Classes(Classes::new(channel, split, count, Ramp::Viridis)).into()
}

fn found(style: &Style) -> &Classes {
    match &style.colours {
        Colours::Classes(classes) => classes,
        _ => panic!("{style:?}"),
    }
}

fn close(found: &[f64], expected: &[f64], tolerance: f64) {
    let is_close = found.len() == expected.len()
        && found
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() <= tolerance);
    assert!(is_close, "{found:?} is not {expected:?}");
}

/// Reference: rasterio 1.5.2 and numpy 2 over the pixels with data, `linspace` and `percentile`.
#[test]
fn limits_of_real_heights_are_those_of_numpy() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/aukerman/dsm.tif");
    let raster = Raster::open(path).unwrap();
    for (split, limits) in [(Split::EqualSteps, STEPS), (Split::EqualCounts, COUNTS)] {
        let style = raster.find_ranges(&classes(split, 5)).unwrap();
        close(found(&style).limits(), &limits, 1e-6);
        assert!(!found(&style).channel.is_estimate);
    }
}

const STEPS: [f64; 4] = [
    244.210_601_806_640_62,
    248.513_198_852_539_06,
    252.815_795_898_437_5,
    257.118_392_944_335_94,
];
const COUNTS: [f64; 4] = [
    240.505_996_704_101_56,
    240.774_002_075_195_3,
    249.286_984_252_929_7,
    255.244_995_117_187_5,
];

#[test]
fn every_pixel_has_the_colour_of_its_class() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let raster = placed(&path);
    let mut style = raster
        .raster()
        .find_ranges(&classes(Split::EqualCounts, 4))
        .unwrap();
    if let Colours::Classes(classes) = &mut style.colours {
        classes.classes_mut()[2].colour = [9, 8, 7, 0];
    }
    let drawing = raster.draw(&style, raster.extent(), WIDTH, HEIGHT).unwrap();
    let mut counts = [0_usize; 4];
    for row in 0..HEIGHT {
        for column in 0..WIDTH {
            let value = f64::from(value(column, row));
            let limits = found(&style).limits();
            let class = limits.iter().filter(|&&limit| limit <= value).count();
            counts[class] += 1;
            let expected = found(&style).classes()[class].colour;
            assert_eq!(pixel(&drawing, column, row), expected);
        }
    }
    let quarter = WIDTH * HEIGHT / 4;
    assert!(
        counts
            .iter()
            .all(|count| count.abs_diff(quarter) < quarter / 50),
        "{counts:?}"
    );
}

#[test]
fn limits_can_follow_from_what_the_map_shows() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let raster = placed(&path);
    // Columns 100 to 149 and rows 50 to 79.
    let area = Area {
        west: 501_000.0,
        east: 501_500.0,
        north: 4_982_500.0,
        south: 4_982_200.0,
    };
    let (low, high) = (f64::from(value(100, 50)), f64::from(value(149, 79)));
    for split in [Split::EqualSteps, Split::EqualCounts] {
        let mut style = classes(split, 2);
        style.channels_mut()[0].within = Within::View;
        let style = raster.find_ranges(&style, area).unwrap();
        // The values rise evenly, so that both lie in the middle.
        close(found(&style).limits(), &[(low + high) / 2.0], 0.5);
        // The whole file has no view to look in, so what was found before stays.
        assert_eq!(raster.raster().find_ranges(&style).unwrap(), style);
    }
}

#[test]
fn a_file_without_data_has_one_class_and_no_values() {
    let (_folder, path) = file(test_files::write_nothing);
    let raster = placed(&path);
    for split in [Split::EqualSteps, Split::EqualCounts] {
        let style = raster.raster().find_ranges(&classes(split, 5)).unwrap();
        assert_eq!(found(&style).classes().len(), 1);
        assert_eq!(found(&style).channel.range, None);
        raster.draw(&style, raster.extent(), 30, 20).unwrap();
    }
    let style = Colours::Values(UniqueValues::new(1)).into();
    let style = raster.raster().find_ranges(&style).unwrap();
    assert!(matches!(&style.colours, Colours::Values(values) if values.values().is_empty()));
}

#[test]
fn classes_of_a_damaged_file_come_from_what_can_be_read() {
    let (_folder, path) = file(|path| test_files::write(path, "DEFLATE"));
    test_files::damage_pixels(&path);
    let raster = Raster::open(&path).unwrap();
    let highest = f64::from(value(WIDTH - 1, HEIGHT - 1));
    for split in [Split::EqualSteps, Split::EqualCounts] {
        let style = raster.find_ranges(&classes(split, 4)).unwrap();
        let limits = found(&style).limits();
        assert_eq!(limits.len(), 3);
        assert!(limits.iter().all(|limit| (0.0..=highest).contains(limit)));
        assert!(found(&style).channel.is_estimate);
    }
    let style = Colours::Values(UniqueValues::new(1)).into();
    let style = raster.find_ranges(&style).unwrap();
    assert!(
        matches!(&style.colours, Colours::Values(values) if values.is_estimate() && values.found() > 9)
    );
}

#[test]
fn every_value_of_a_small_file_is_found_and_of_a_large_one_most() {
    let listed = |path: &Path| {
        let raster = Raster::open(path).unwrap();
        let style = Colours::Values(UniqueValues::new(1)).into();
        let Colours::Values(values) = raster.find_ranges(&style).unwrap().colours else {
            panic!("another kind");
        };
        let listed: Vec<f64> = values.values().iter().map(|it| it.value()).collect();
        (listed, values.is_estimate())
    };
    let (_folder, path) = file(|path| test_files::write_codes(path, 2000, 2000));
    assert_eq!(listed(&path), (vec![10.0, 30.0, 77.0], false));
    let (_folder, path) = file(|path| test_files::write_codes(path, 4000, 3000));
    assert_eq!(listed(&path), (vec![10.0, 30.0], true));
}

/// The mean of two codes is another code, such as water between a forest and a road.
#[test]
fn overviews_do_not_mix_the_values_of_classes() {
    let (_folder, path) = file(|path| test_files::write_codes(path, 6000, 4000));
    let raster = Raster::open(&path).unwrap();
    let mut go_on = |_: f64| std::ops::ControlFlow::Continue(());
    raster
        .build_overviews(false, &mut go_on)
        .unwrap()
        .install()
        .unwrap();
    let raster = placed(&path);
    assert!(raster.raster().info().bands[0].overviews > 0);
    let style = Colours::Values(UniqueValues::new(1)).into();
    let style = raster.raster().find_ranges(&style).unwrap();
    let Colours::Values(values) = &style.colours else {
        panic!("{style:?}");
    };
    let colours: Vec<_> = values.values().iter().map(|it| it.colour).collect();
    let drawing = raster.draw(&style, raster.extent(), 600, 400).unwrap();
    for pixel in &drawing.picture.rgba.as_chunks().0[1..] {
        assert!(colours.contains(pixel), "{pixel:?}");
    }
}

#[test]
fn classes_of_another_band_are_looked_for_again() {
    let (_folder, path) = file(test_files::write_satellite);
    let raster = Raster::open(&path).unwrap();
    for split in [Split::EqualSteps, Split::EqualCounts] {
        let one = raster.find_ranges(&classes(split, 3)).unwrap();
        let mut two = one.clone();
        assert!(two.take_ranges(&one));
        two.channels_mut()[0].band = 2;
        assert!(!two.take_ranges(&one));
        let two = raster.find_ranges(&two).unwrap();
        assert!(found(&two).limits()[0] > 2000.0);
        let mut more = one.clone();
        if let Colours::Classes(classes) = &mut more.colours {
            classes.set_count(6);
        }
        // Equal steps follow from the range that is known.
        assert_eq!(more.take_ranges(&one), split == Split::EqualSteps);
    }
    assert!(
        raster
            .find_ranges(&Colours::Values(UniqueValues::new(9)).into())
            .is_err()
    );
}
