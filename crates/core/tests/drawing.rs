use std::path::PathBuf;

use geotiffy_core::{
    Area, Channel, Crs, Drawing, PlacedRaster, Range, Raster, Rule, Style, convert_points,
};
use tempfile::TempDir;
use test_files::{HEIGHT, SURVEY_SIDE, WIDTH, value};

/// One grey level for each step of 2.25 in the values that `test_files::write` writes.
fn grey() -> Style {
    Style::grey(Channel {
        range: Range::new(0.0, 2.25 * 255.0),
        ..Channel::new(1, Rule::Typed)
    })
}

const WHOLE: Area = Area {
    west: 500_000.0,
    south: 4_981_000.0,
    east: 503_000.0,
    north: 4_983_000.0,
};

fn file(write: impl FnOnce(&std::path::Path)) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.tif");
    write(&path);
    (folder, path)
}

fn placed(path: &PathBuf, map: Option<u32>) -> PlacedRaster {
    let map = map.map(|code| Crs::from_epsg(code).unwrap());
    PlacedRaster::new(Raster::open(path).unwrap(), map.as_ref()).unwrap()
}

/// The grey level of a pixel, or `None` when it is see-through.
fn level(drawing: &Drawing, column: usize, row: usize) -> Option<u8> {
    let picture = &drawing.picture;
    let pixel = &picture.rgba[(row * picture.width + column) * 4..][..4];
    (pixel[3] > 0).then_some(pixel[0])
}

fn expected(x: usize, y: usize) -> u8 {
    (f64::from(value(x, y)) / 2.25).round() as u8
}

#[test]
fn at_actual_size_every_pixel_is_shown_as_it_is() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    for map in [None, Some(32631)] {
        let raster = placed(&path, map);
        assert_eq!(raster.extent(), WHOLE);
        assert!((raster.pixel_size() - 10.0).abs() < 1e-9);
        // 20 pixels further west and north than the raster.
        let area = Area {
            west: WHOLE.west - 200.0,
            north: WHOLE.north + 200.0,
            ..WHOLE
        };
        let drawing = raster.draw(&grey(), area, WIDTH + 20, HEIGHT + 20).unwrap();
        assert!(!drawing.is_rough);
        for row in 0..HEIGHT + 20 {
            for column in 0..WIDTH + 20 {
                let pixel = (column >= 20 && row >= 20).then(|| expected(column - 20, row - 20));
                assert_eq!(level(&drawing, column, row), pixel, "{column}, {row}");
            }
        }
    }
}

#[test]
fn enlarged_pixels_have_sharp_edges_in_the_right_place() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let area = Area {
        west: 501_000.0,
        north: 4_982_000.0,
        east: 501_040.0,
        south: 4_981_960.0,
    };
    let drawing = placed(&path, None).draw(&grey(), area, 64, 64).unwrap();
    for (column, row) in [(0, 0), (15, 15), (16, 15), (15, 16), (63, 63)] {
        let pixel = expected(100 + column / 16, 100 + row / 16);
        assert_eq!(level(&drawing, column, row), Some(pixel), "{column}, {row}");
    }
}

/// The values change by at most 7 pixels' worth of 0.25 from one pixel to the next, less than one grey level. GDAL takes
/// values between pixels and this the nearest one, so they may differ by two levels, and in the outermost pixels.
#[test]
fn another_coordinate_system_gives_the_picture_that_gdal_warps() {
    const SIZE: (usize, usize) = (400, 300);
    for (epsg, is_turned) in [(3857, false), (4326, false), (3035, false), (3857, true)] {
        let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
        if is_turned {
            test_files::turn(&path);
        }
        let raster = placed(&path, Some(epsg));
        let extent = raster.extent();
        let pixel = (extent.width() / 380.0).max(extent.height() / 280.0);
        let corner = (extent.west - 5.0 * pixel, extent.north + 5.0 * pixel);
        let area = Area {
            west: corner.0,
            north: corner.1,
            east: corner.0 + pixel * SIZE.0 as f64,
            south: corner.1 - pixel * SIZE.1 as f64,
        };
        let drawing = raster.draw(&grey(), area, SIZE.0, SIZE.1).unwrap();
        let reference = test_files::warped(&path, epsg, corner, pixel, SIZE);
        let (mut shown, mut only_one) = (0, 0);
        for row in 0..SIZE.1 {
            for column in 0..SIZE.0 {
                let gdal = reference[row * SIZE.0 + column];
                let gdal = (gdal != test_files::NODATA).then_some(gdal / 2.25);
                match (level(&drawing, column, row), gdal) {
                    (Some(level), Some(gdal)) => {
                        shown += 1;
                        assert!(
                            (f64::from(level) - gdal).abs() <= 2.0,
                            "EPSG:{epsg} at {column}, {row}: {level} and {gdal}"
                        );
                    }
                    (None, None) => {}
                    _ => only_one += 1,
                }
            }
        }
        assert!(shown > 30_000, "EPSG:{epsg}: {shown}");
        assert!(only_one < 1500, "EPSG:{epsg}: {only_one}");
    }
}

#[test]
fn a_raster_without_a_position_is_counted_in_pixels() {
    let (_folder, path) =
        file(|path| test_files::write_half_hidden(path, test_files::Hiding::Mask));
    let raster = placed(&path, Some(32631));
    assert!(!raster.has_position());
    let extent = raster.extent();
    assert_eq!((extent.west, extent.north), (0.0, 0.0));
    assert_eq!((extent.width(), extent.height()), (300.0, 200.0));
    let style = raster.raster().first_style().unwrap();
    let drawing = raster.draw(&style, extent, WIDTH, HEIGHT).unwrap();
    assert_eq!(level(&drawing, WIDTH / 2 - 1, 5), None);
    assert_eq!(level(&drawing, WIDTH / 2, 5), Some(0));
    assert_eq!(level(&drawing, WIDTH / 2 + 1, 5), Some(255));
}

/// The poles lie infinitely far away in Mercator's projection.
#[test]
fn a_map_of_the_world_can_be_shown_where_the_poles_cannot() {
    let (_folder, path) = file(test_files::write_world);
    let raster = placed(&path, Some(3857));
    const EDGE: f64 = 20_037_508.342_789;
    let area = Area {
        west: -EDGE,
        south: -EDGE,
        east: EDGE,
        north: EDGE,
    };
    assert!((raster.extent().east - EDGE).abs() < 1.0);
    let drawing = raster
        .draw(&raster.raster().first_style().unwrap(), area, 256, 256)
        .unwrap();
    for row in 0..256 {
        for column in 0..256 {
            assert_eq!(level(&drawing, column, row), Some(128), "{column}, {row}");
        }
    }
}

/// UTM zone 31 cannot show the other side of the world, and what it shows near its edge is bent without measure.
#[test]
fn what_the_map_cannot_hold_is_left_out() {
    let (_folder, path) = file(test_files::write_world);
    let raster = placed(&path, Some(32631));
    let style = raster.raster().first_style().unwrap();
    let area = Area {
        west: -2_000_000.0,
        south: 2_000_000.0,
        east: 3_000_000.0,
        north: 7_000_000.0,
    };
    let drawing = raster.draw(&style, area, 256, 256).unwrap();
    assert_eq!(level(&drawing, 128, 128), Some(128));
    let far = Area {
        west: -3e8,
        south: -3e8,
        east: 3e8,
        north: 3e8,
    };
    raster.draw(&style, far, 256, 256).unwrap();
}

/// Draws a raster without a place, stored in rows, at its actual size from the top left corner.
fn draw_rows(size: (usize, usize), (width, height): (usize, usize)) -> Drawing {
    let (_folder, path) = file(|path| test_files::write_rows(path, size, 1));
    let raster = placed(&path, None);
    let style = Style::grey(Channel {
        range: Range::new(0.0, 255.0),
        ..Channel::new(1, Rule::Typed)
    });
    let area = Area {
        west: 0.0,
        south: -(height as f64),
        east: width as f64,
        north: 0.0,
    };
    raster.draw(&style, area, width, height).unwrap()
}

fn assert_shows_the_rows(drawing: &Drawing) {
    assert!(!drawing.is_rough);
    for row in 0..drawing.picture.height {
        for column in 0..drawing.picture.width {
            let expected = test_files::value_in_rows(column, row);
            assert_eq!(
                level(drawing, column, row),
                Some(expected),
                "{column}, {row}"
            );
        }
    }
}

/// The window draws tiles next to each other at once when a file is stored in rows: here seven.
#[test]
fn a_wide_and_low_drawing_shows_every_pixel() {
    assert_shows_the_rows(&draw_rows((21_600, 2048), (7 * 512, 512)));
    assert_shows_the_rows(&draw_rows((21_600, 8192), (12 * 512, 512)));
}

/// Overviews are of no use at the actual size, so samples would stay there for good.
#[test]
fn a_very_wide_raster_stored_in_rows_shows_every_pixel_at_its_actual_size() {
    assert_shows_the_rows(&draw_rows((92_160, 600), (512, 512)));
}

#[test]
fn a_large_drawing_comes_from_overviews_and_not_from_samples() {
    let (_folder, path) = file(test_files::write_survey);
    test_files::build_overviews(&path, "AVERAGE", &[2, 4, 8, 16], true);
    let raster = placed(&path, None);
    let style = raster.raster().first_style().unwrap();
    let drawing = raster.draw(&style, raster.extent(), 4000, 4000).unwrap();
    assert!(!drawing.is_rough);
}

/// Such a file is too small to get overviews, so nothing would ever replace the samples.
#[test]
fn a_raster_that_gets_no_overviews_is_not_drawn_from_samples() {
    let (_folder, path) = file(|path| test_files::write_rows(path, (70_000, 700), 100));
    let raster = placed(&path, None);
    assert!(!raster.raster().needs_overviews());
    let style = raster.raster().first_style().unwrap();
    let drawing = raster.draw(&style, raster.extent(), 5000, 50).unwrap();
    assert!(!drawing.is_rough);
}

#[test]
fn a_large_raster_without_overviews_is_drawn_from_samples() {
    let (_folder, path) = file(test_files::write_survey);
    let raster = placed(&path, None);
    let style = raster.raster().first_style().unwrap();
    assert_eq!(style.channels()[0].range, Range::new(40.0, 200.0));
    assert!(style.channels()[0].is_estimate);
    let drawing = raster.draw(&style, raster.extent(), 512, 512).unwrap();
    assert!(drawing.is_rough);
    assert_eq!(level(&drawing, 60, 60), None);
    assert_eq!(level(&drawing, 60, 400), Some(0));
    assert_eq!(level(&drawing, 400, 60), Some(255));

    let pixel = raster.pixel_size();
    let close = Area {
        west: raster.extent().west + pixel * (SURVEY_SIDE / 2 - 100) as f64,
        east: raster.extent().west + pixel * (SURVEY_SIDE / 2 + 100) as f64,
        ..raster.extent()
    };
    let close = Area {
        south: close.north - 200.0 * pixel,
        ..close
    };
    let drawing = raster.draw(&style, close, 200, 200).unwrap();
    assert!(!drawing.is_rough);
}

#[test]
fn absurd_drawings_are_refused() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let raster = placed(&path, None);
    for (width, height) in [(0, 10), (1_000_000, 1_000_000), (usize::MAX, 2)] {
        assert!(raster.draw(&grey(), WHOLE, width, height).is_err());
    }
    let nothing = Area {
        west: f64::NAN,
        ..WHOLE
    };
    assert!(raster.draw(&grey(), nothing, 10, 10).is_err());
}

#[test]
fn points_that_cannot_be_converted_do_not_spoil_the_others() {
    let (degrees, mercator) = (Crs::from_epsg(4326).unwrap(), Crs::from_epsg(3857).unwrap());
    let points = [(3.0, 45.0), (0.0, f64::INFINITY), (3.0, 45.0)];
    let converted = convert_points(&degrees, &mercator, &points).unwrap();
    assert_eq!(converted[1], None);
    assert_eq!(converted[0], converted[2]);
    assert!((converted[0].unwrap().0 - 333_958.472_38).abs() < 0.001);
    assert!(Crs::from_epsg(999_999).is_err());
}

/// Without a block that cannot be read, a style is still chosen from the others.
#[test]
fn the_range_of_a_damaged_file_comes_from_what_can_be_read() {
    let (_folder, path) = file(|path| test_files::write(path, "DEFLATE"));
    let range = || {
        let style = Raster::open(&path).unwrap().first_style().unwrap();
        let range = style.channels()[0].range.unwrap();
        (range.low(), range.high())
    };
    let whole = range();
    test_files::damage_pixels(&path);
    let damaged = range();
    let highest = f64::from(value(WIDTH - 1, HEIGHT - 1));
    assert!(damaged.0 >= 0.0 && damaged.1 <= highest, "{damaged:?}");
    assert!(damaged.1 - damaged.0 > (whole.1 - whole.0) / 2.0);

    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, &bytes[..bytes.len() / 10]).unwrap();
    assert!(
        Raster::open(&path)
            .and_then(|raster| raster.first_style())
            .is_err()
    );
}
