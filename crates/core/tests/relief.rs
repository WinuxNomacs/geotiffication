use std::path::{Path, PathBuf};

use geotiffy_core::{
    Area, Channel, Colours, Drawing, Light, PlacedRaster, Ramp, Raster, Rule, Style,
};
use tempfile::TempDir;
use test_files::{HEIGHT, WIDTH};

const UTM: u32 = 32631;
const CORNER: (f64, f64) = (500_000.0, 4_983_000.0);

fn file(write: impl FnOnce(&Path)) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.tif");
    write(&path);
    (folder, path)
}

fn placed(path: &Path) -> PlacedRaster {
    PlacedRaster::new(Raster::open(path).unwrap(), None).unwrap()
}

fn relief(light: Light) -> Style {
    Colours::Relief { band: 1, light }.into()
}

fn greys(path: &Path, light: Light) -> Vec<u8> {
    let raster = placed(path);
    let drawing = raster
        .draw(&relief(light), raster.extent(), WIDTH, HEIGHT)
        .unwrap();
    let pixels = drawing.picture.rgba.as_chunks::<4>().0;
    assert!(pixels.iter().all(|pixel| pixel[3] == 255));
    pixels.iter().map(|pixel| pixel[0]).collect()
}

/// GDAL goes from 1 to 255, and leaves out the outermost pixels.
fn assert_like_gdal(path: &Path, light: Light, options: &[&str], tolerance: f64) {
    let direction = light.direction.to_string();
    let height = light.height.to_string();
    let mut all = vec!["-az", &direction, "-alt", &height];
    all.extend(options);
    let (own, reference) = (
        greys(path, light),
        test_files::gdaldem(path, "hillshade", &all),
    );
    let (mut darkest, mut brightest) = (255, 0);
    for row in 1..HEIGHT - 1 {
        for column in 1..WIDTH - 1 {
            let index = row * WIDTH + column;
            let expected = (reference[index] - 1.0) / 254.0 * 255.0;
            let away = (f64::from(own[index]) - expected).abs();
            assert!(away <= tolerance, "{column}, {row}: {away}");
            darkest = darkest.min(own[index]);
            brightest = brightest.max(own[index]);
        }
    }
    assert!(
        brightest - darkest > 60,
        "too flat to see anything: {darkest} to {brightest}"
    );
}

/// Reference: GDAL's own hillshade, which takes a unit of the map for a metre. In this zone that is 0.04% off.
#[test]
fn the_light_falls_as_in_gdal() {
    let (_folder, path) = file(|path| test_files::write_hills(path, UTM, CORNER, (10.0, -10.0)));
    for (direction, height, exaggeration) in
        [(315.0, 45.0, 1.0), (90.0, 30.0, 1.0), (200.0, 60.0, 3.0)]
    {
        let light = Light {
            direction,
            height,
            exaggeration,
        };
        let higher = exaggeration.to_string();
        assert_like_gdal(&path, light, &["-z", &higher], 1.5);
    }
}

/// Reference: GDAL, told how many metres a degree has there (pyproj 3.7.2, `Geod(ellps="WGS84")`, at 60.05 degrees).
#[test]
fn pixels_in_degrees_have_their_size_on_the_ground() {
    let pixel = (0.0002, -0.0001);
    let (_folder, path) = file(|path| test_files::write_hills(path, 4326, (7.0, 60.06), pixel));
    let scales = ["-xscale", DEGREE.0, "-yscale", DEGREE.1];
    assert_like_gdal(&path, Light::USUAL, &scales, 1.5);
}

const DEGREE: (&str, &str) = ("55715.780190866", "111413.136797878");

/// A metre of this map is half a metre on the ground at 60 degrees north.
#[test]
fn a_map_that_stretches_the_ground_does_not_flatten_its_relief() {
    let north = 8_399_737.889_818_357;
    let (_folder, stretched) =
        file(|path| test_files::write_hills(path, 3857, (0.0, north), (20.0, -20.0)));
    let (_other, plain) = file(|path| test_files::write_hills(path, UTM, CORNER, (10.0, -10.0)));
    let light = Light::USUAL;
    for (one, other) in greys(&stretched, light).iter().zip(greys(&plain, light)) {
        assert!(one.abs_diff(other) <= 3, "{one} {other}");
    }
}

#[test]
fn heights_in_feet_are_lower_than_in_metres() {
    let (_folder, path) = file(|path| test_files::write_hills(path, UTM, CORNER, (10.0, -10.0)));
    let exaggeration = 0.3048;
    let light = Light {
        exaggeration,
        ..Light::USUAL
    };
    let expected = greys(&path, light);
    test_files::measure_in_feet(&path);
    assert_eq!(greys(&path, Light::USUAL), expected);
}

/// The light comes from a direction on the map, however the pixels lie on it.
#[test]
fn a_turned_raster_is_lit_from_the_same_side() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let light = |direction| Light {
        direction,
        exaggeration: 20.0,
        ..Light::USUAL
    };
    let before = greys(&path, light(300.0));
    test_files::turn(&path);
    let raster = Raster::open(&path).unwrap();
    let placed = PlacedRaster::new(raster, None).unwrap();
    let extent = placed.extent();
    let drawing = placed
        .draw(&relief(light(270.0)), extent, 400, 400)
        .unwrap();
    let after = drawing.picture.rgba.as_chunks::<4>().0[200 * 400 + 200];
    // An even slope, so every pixel is as bright as the others.
    assert_eq!(after[3], 255);
    assert!(
        after[0].abs_diff(before[WIDTH * 100 + 150]) <= 1,
        "{after:?}"
    );
}

#[test]
fn no_seams_show_where_two_drawings_meet() {
    let (_folder, path) = file(|path| test_files::write_hills(path, UTM, CORNER, (10.0, -10.0)));
    let raster = placed(&path);
    let style = Style::from(Colours::Ramp {
        channel: Channel::new(1, Rule::Extremes),
        ramp: Ramp::Batlow,
        is_reversed: false,
        light: Some(Light::USUAL),
    });
    let style = raster.raster().find_ranges(&style).unwrap();
    for reduction in [1, 4] {
        let whole = draw(&raster, &style, (0, 0), (72, 48), reduction);
        let side = 16;
        for (left, top) in [(0, 0), (16, 0), (32, 16), (56, 32)] {
            let part = draw(&raster, &style, (left, top), (side, side), reduction);
            for y in 0..side {
                for x in 0..side {
                    let expected = at(&whole, left + x, top + y);
                    assert_eq!(at(&part, x, y), expected, "{reduction}: {x}, {y}");
                }
            }
        }
    }
}

/// `size` pixels from `corner` on, which is counted in pixels of the drawing.
fn draw(
    raster: &PlacedRaster,
    style: &Style,
    corner: (usize, usize),
    size: (usize, usize),
    reduction: usize,
) -> Drawing {
    let pixel = 10.0 * reduction as f64;
    // One pixel of the raster from where those of an overview begin, as on a map that has been moved.
    let west = CORNER.0 + 10.0 + corner.0 as f64 * pixel;
    let north = CORNER.1 - 10.0 - corner.1 as f64 * pixel;
    let area = Area {
        west,
        north,
        east: west + size.0 as f64 * pixel,
        south: north - size.1 as f64 * pixel,
    };
    raster.draw(style, area, size.0, size.1).unwrap()
}

fn at(drawing: &Drawing, column: usize, row: usize) -> [u8; 4] {
    drawing.picture.rgba.as_chunks().0[row * drawing.picture.width + column]
}

/// A hole in the data is no cliff: around it the ground goes on as it was.
#[test]
fn pixels_without_data_cast_no_shadow() {
    let (_folder, path) = file(|path| test_files::write_hills(path, UTM, CORNER, (10.0, -10.0)));
    let before = greys(&path, Light::USUAL);
    let holes = [(100, 100), (101, 100), (0, 0), (200, 50)];
    test_files::make_holes(&path, &holes);
    let raster = placed(&path);
    let drawing = raster
        .draw(&relief(Light::USUAL), raster.extent(), WIDTH, HEIGHT)
        .unwrap();
    for (column, row) in holes {
        assert_eq!(at(&drawing, column, row)[3], 0);
        for (x, y) in [(column + 2, row), (column, row + 1)] {
            let after = at(&drawing, x, y)[0];
            assert!(after.abs_diff(before[y * WIDTH + x]) < 25, "{x}, {y}");
        }
    }
}

#[test]
fn a_shaded_ramp_keeps_its_colours_on_level_ground() {
    let (_folder, path) = file(test_files::write_world);
    let raster = placed(&path);
    let style = |light| {
        Style::from(Colours::Ramp {
            channel: Channel::new(1, Rule::Extremes),
            ramp: Ramp::Viridis,
            is_reversed: false,
            light,
        })
    };
    let draw = |light| {
        let style = raster.raster().find_ranges(&style(light)).unwrap();
        raster.draw(&style, raster.extent(), 90, 45).unwrap()
    };
    assert_eq!(draw(Some(Light::USUAL)), draw(None));
}

#[test]
fn a_light_that_cannot_be_is_an_error() {
    let (_folder, path) = file(|path| test_files::write_hills(path, UTM, CORNER, (10.0, -10.0)));
    let raster = placed(&path);
    let usual = Light::USUAL;
    for light in [
        Light {
            height: 0.0,
            ..usual
        },
        Light {
            direction: f64::NAN,
            ..usual
        },
        Light {
            exaggeration: -1.0,
            ..usual
        },
    ] {
        let drawn = raster.draw(&relief(light), raster.extent(), 10, 10);
        assert!(drawn.unwrap_err().to_string().contains("light"));
    }
    // Far too steep is dark or bright, and no error.
    let steep = Light {
        exaggeration: 1e300,
        ..usual
    };
    raster
        .draw(&relief(steep), raster.extent(), 10, 10)
        .unwrap();
}
