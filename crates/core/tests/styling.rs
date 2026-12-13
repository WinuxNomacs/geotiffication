use std::path::{Path, PathBuf};

use geotiffication_core::{
    Area, Channel, Colours, Crs, Drawing, PlacedRaster, Ramp, Range, Raster, Rule, Style, Within,
};
use tempfile::TempDir;
use test_files::{HEIGHT, WIDTH, value};

fn file(write: impl FnOnce(&Path)) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.tif");
    write(&path);
    (folder, path)
}

fn placed(path: &Path, map: Option<u32>) -> PlacedRaster {
    let map = map.map(|code| Crs::from_epsg(code).unwrap());
    PlacedRaster::new(Raster::open(path).unwrap(), map.as_ref()).unwrap()
}

fn pixel(drawing: &Drawing, column: usize, row: usize) -> [u8; 4] {
    drawing.picture.rgba.as_chunks().0[row * drawing.picture.width + column]
}

fn assert_range(channel: &Channel, low: f64, high: f64, tolerance: f64) {
    let range = channel.range.unwrap();
    let is_close =
        (range.low() - low).abs() <= tolerance && (range.high() - high).abs() <= tolerance;
    assert!(is_close, "{range:?} is not {low} to {high}");
}

/// Reference: numpy 2, `percentile(tile(arange(300), 200), [2, 98])`.
#[test]
fn colours_follow_what_the_bands_show_and_not_their_order() {
    let (_folder, path) = file(test_files::write_satellite);
    let raster = placed(&path, None);
    let info = raster.raster().info();
    assert_eq!(info.bands[3].role.as_deref(), Some("NIR"));
    let style = raster.raster().first_style().unwrap();
    let Colours::Bands(channels) = &style.colours else {
        panic!("{style:?}");
    };
    assert_eq!([0, 1, 2].map(|index| channels[index].band), [3, 2, 1]);
    for channel in channels {
        assert_eq!(channel.rule, Rule::USUAL);
        assert!(!channel.is_estimate);
        let start = 1000.0 * channel.band as f64;
        assert_range(channel, start + 5.98, start + 293.02, 1e-9);
    }
    let drawing = raster.draw(&style, raster.extent(), WIDTH, HEIGHT).unwrap();
    assert_eq!(pixel(&drawing, 2, 0), [0, 0, 0, 255]);
    assert_eq!(pixel(&drawing, 298, 0), [255; 4]);
    let grey = ((100.0_f64 - 5.98) / (293.02 - 5.98) * 255.0).round() as u8;
    assert_eq!(pixel(&drawing, 100, 0), [grey, grey, grey, 255]);
}

#[test]
fn colours_of_8_bits_are_shown_as_they_are() {
    let (_folder, path) = file(test_files::write_multispectral);
    let raster = placed(&path, None);
    let style = raster.raster().first_style().unwrap();
    assert!(
        matches!(&style.colours, Colours::Bands(channels) if channels[0].rule == Rule::AsStored)
    );
    let drawing = raster.draw(&style, raster.extent(), WIDTH, HEIGHT).unwrap();
    assert_eq!(pixel(&drawing, WIDTH - 1, 0), [1, 2, 3, 255]);
    assert_eq!(pixel(&drawing, 0, 0)[3], 0);
}

#[test]
fn a_palette_gives_each_value_its_colour_also_in_samples_of_a_large_file() {
    let colours = [[0, 90, 200, 255], [60, 160, 60, 255]];
    let (_folder, path) = file(test_files::write_classes);
    let raster = placed(&path, None);
    let style = raster.raster().first_style().unwrap();
    let found = vec![10, 90];
    assert_eq!(style.colours, Colours::Palette { band: 1, found });
    let drawing = raster.draw(&style, raster.extent(), WIDTH, HEIGHT).unwrap();
    assert_eq!([0, 1].map(|column| pixel(&drawing, column, 7)), colours);

    let (_folder, path) = file(test_files::write_large_classes);
    let raster = placed(&path, None);
    let style = raster.raster().first_style().unwrap();
    let drawing = raster.draw(&style, raster.extent(), 256, 256).unwrap();
    assert!(drawing.is_rough);
    for pixel in drawing.picture.rgba.as_chunks().0 {
        assert!(colours.contains(pixel), "{pixel:?}");
    }
}

#[test]
fn a_ramp_runs_from_the_lowest_value_to_the_highest_or_back() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let raster = placed(&path, None);
    let range = Range::new(100.0, 200.0);
    let draw = |is_reversed| {
        let channel = Channel {
            range,
            ..Channel::new(1, Rule::Typed)
        };
        let style = Style::from(Colours::Ramp {
            channel,
            ramp: Ramp::Viridis,
            is_reversed,
            light: None,
        });
        raster.draw(&style, raster.extent(), WIDTH, HEIGHT).unwrap()
    };
    let (there, back) = (draw(false), draw(true));
    for (column, row) in [(0, 0), (100, 50), (150, 60), (299, 199)] {
        let part = ((f64::from(value(column, row)) - 100.0) / 100.0).clamp(0.0, 1.0);
        let level = (part * 255.0).round() as usize;
        let colour = |level: usize| {
            let [red, green, blue] = Ramp::Viridis.colours()[level];
            [red, green, blue, 255]
        };
        assert_eq!(pixel(&there, column, row), colour(level));
        assert_eq!(pixel(&back, column, row), colour(255 - level));
    }
}

/// Reference: rasterio 1.5.2 and numpy 2 over the pixels with data.
#[test]
fn ranges_of_real_heights_are_those_of_numpy() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/aukerman/dsm.tif");
    let raster = Raster::open(path).unwrap();
    for (rule, low, high) in [
        (Rule::USUAL, 240.248_992_919_921_88, 258.660_003_662_109_4),
        (Rule::Extremes, 239.908_004_760_742_2, 261.420_989_990_234_4),
        (
            Rule::Deviations(1.5),
            236.893_802_958_759_04,
            257.404_212_705_235_24,
        ),
    ] {
        let style = Style::grey(Channel::new(1, rule));
        let found = raster.find_ranges(&style).unwrap();
        assert!(!found.channels()[0].is_estimate);
        assert_range(&found.channels()[0], low, high, 1e-6);
    }
    let first = raster.first_style().unwrap();
    assert_eq!(first.channels()[0].rule, Rule::USUAL);
}

#[test]
fn a_range_can_follow_from_what_the_map_shows() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let style = Style::grey(Channel {
        within: Within::View,
        ..Channel::new(1, Rule::Extremes)
    });
    let found = |raster: &PlacedRaster, area: Area| {
        let style = raster.find_ranges(&style, area).unwrap();
        style.channels()[0].clone()
    };
    // Columns 100 to 149 and rows 50 to 79.
    let area = Area {
        west: 501_000.0,
        east: 501_500.0,
        north: 4_982_500.0,
        south: 4_982_200.0,
    };
    let (low, high) = (f64::from(value(100, 50)), f64::from(value(149, 79)));
    assert_range(&found(&placed(&path, None), area), low, high, 0.0);

    // The same place on a map that is bent against the raster, with a few pixels more around it.
    let (utm, mercator) = (
        Crs::from_epsg(32631).unwrap(),
        Crs::from_epsg(3857).unwrap(),
    );
    let corners = [(area.west, area.south), (area.east, area.north)];
    let corners = geotiffication_core::convert_points(&utm, &mercator, &corners).unwrap();
    let (from, to) = (corners[0].unwrap(), corners[1].unwrap());
    let bent = Area {
        west: from.0,
        south: from.1,
        east: to.0,
        north: to.1,
    };
    assert_range(&found(&placed(&path, Some(3857)), bent), low, high, 12.0);

    let elsewhere = Area {
        west: 0.0,
        east: 10.0,
        ..area
    };
    assert_eq!(found(&placed(&path, None), elsewhere).range, None);
    // The whole file has no view to look in, so what was found before stays.
    let raster = placed(&path, None);
    let before = raster.find_ranges(&style, area).unwrap();
    assert_eq!(raster.raster().find_ranges(&before).unwrap(), before);
}

#[test]
fn a_file_without_data_is_empty_and_not_an_error() {
    let (_folder, path) = file(test_files::write_nothing);
    let raster = placed(&path, None);
    for rule in [Rule::USUAL, Rule::Extremes, Rule::Deviations(2.0)] {
        let style = Style::grey(Channel::new(1, rule));
        let style = raster.raster().find_ranges(&style).unwrap();
        assert_eq!(style.channels()[0].range, None);
        let drawing = raster.draw(&style, raster.extent(), 30, 20).unwrap();
        assert!(
            drawing
                .picture
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 0)
        );
    }
}

#[test]
fn one_single_value_is_shown_in_the_middle_of_the_ramp() {
    let (_folder, path) = file(|path| test_files::write_pixel(path, 1, 7_i16));
    let raster = placed(&path, None);
    let style = raster.raster().first_style().unwrap();
    assert_eq!(style.channels()[0].range, Range::new(7.0, 7.0));
    let drawing = raster.draw(&style, raster.extent(), 1, 1).unwrap();
    assert_eq!(pixel(&drawing, 0, 0), [128, 128, 128, 255]);
}

#[test]
fn a_style_for_another_file_is_an_error() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let raster = placed(&path, None);
    let style = |band| Style::grey(Channel::new(band, Rule::USUAL));
    let palette = Colours::Palette {
        band: 1,
        found: Vec::new(),
    }
    .into();
    for (style, problem) in [
        (style(2), "band 2, which the file does not have"),
        (style(0), "band 0"),
        (palette, "colours of band 1, which has none"),
    ] {
        let drawn = raster.draw(&style, raster.extent(), 10, 10).unwrap_err();
        let found = raster.raster().find_ranges(&style).unwrap_err();
        for error in [drawn, found] {
            assert!(error.to_string().contains(problem), "{error}");
        }
    }
}
