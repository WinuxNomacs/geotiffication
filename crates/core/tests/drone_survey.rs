//! Reads pieces of a real drone survey, described in `data/README.md`. The expected values come from rasterio 1.5.2
//! (GDAL 3.12.2).

use std::path::Path;

use geotiffication_core::{Raster, Window};

const SIDE: usize = 512;
/// Positions in metres and pixel sizes: far below the 5 cm pixels.
const TOLERANCE: f64 = 1e-6;

fn open(name: &str) -> Raster {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/aukerman")
        .join(name);
    Raster::open(path).unwrap()
}

fn read(raster: &Raster, band: usize) -> Vec<f64> {
    let everything = Window {
        x: 0,
        y: 0,
        width: SIDE,
        height: SIDE,
    };
    raster.read(band, everything, SIDE, SIDE).unwrap()
}

fn assert_close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not {expected}"
    );
}

#[test]
fn reads_the_colours_and_opacity_of_an_orthophoto() {
    let raster = open("orthophoto.tif");
    let sums = [35_707_701.0, 38_791_595.0, 27_597_118.0, 62_813_895.0];
    assert_eq!(raster.info().bands.len(), sums.len());
    for (index, sum) in sums.into_iter().enumerate() {
        assert_eq!(raster.info().bands[index].data_type, "Byte");
        assert_eq!(read(&raster, index + 1).iter().sum::<f64>(), sum);
    }
    let transparent = read(&raster, 4)
        .iter()
        .filter(|&&value| value == 0.0)
        .count();
    assert_eq!(transparent, 15_815);
}

#[test]
fn the_empty_edges_of_an_orthophoto_are_see_through() {
    let raster = open("orthophoto.tif");
    assert_eq!(raster.info().opacity_band, Some(4));
    let picture = raster.picture(SIDE).unwrap();
    let shown: Vec<f64> = picture.rgba.iter().map(|&level| level.into()).collect();
    for band in 1..=4 {
        let drawn = shown.iter().skip(band - 1).step_by(4).copied();
        assert!(drawn.eq(read(&raster, band)), "band {band}");
    }
}

#[test]
fn reads_heights_and_tells_them_from_missing_ones() {
    for (name, count, sum, lowest, highest) in [
        (
            "dsm.tif",
            246_349,
            60_884_910.930_404_66,
            239.908_004_760_742_2,
            261.420_989_990_234_4,
        ),
        (
            "dtm.tif",
            246_484,
            59_742_737.211_547_85,
            239.869_995_117_187_5,
            250.850_006_103_515_62,
        ),
    ] {
        let raster = open(name);
        let nodata = raster.info().bands[0].nodata;
        assert_eq!(nodata, Some(-9999.0), "{name}");
        let heights: Vec<f64> = read(&raster, 1)
            .into_iter()
            .filter(|&value| Some(value) != nodata)
            .collect();
        assert_eq!(heights.len(), count, "{name}");
        assert_close(heights.iter().sum(), sum, 0.001);
        assert_eq!(
            heights.iter().copied().fold(f64::INFINITY, f64::min),
            lowest
        );
        assert_eq!(
            heights.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            highest
        );
    }
}

/// Layers of one survey look as if they share a grid, but do not: comparing them pixel by pixel needs resampling.
#[test]
fn places_each_layer_of_a_survey_on_its_own_grid() {
    for (name, west, north, pixel_width, pixel_height) in [
        (
            "orthophoto.tif",
            437_115.737_127_991_8,
            4_572_692.620_641_001,
            0.049_997_410_980_185_55,
            0.049_993_855_123_715_826,
        ),
        ("dsm.tif", 437_115.751, 4_572_692.632_5, 0.05, 0.05),
        ("dtm.tif", 437_115.731, 4_572_692.648_5, 0.05, 0.05),
    ] {
        let raster = open(name);
        let crs = raster.info().crs.as_ref().unwrap();
        assert_eq!(crs.epsg, Some(32617), "{name}");
        let place = raster.info().placement.unwrap();
        assert_close(place.west, west, TOLERANCE);
        assert_close(place.north, north, TOLERANCE);
        assert_close(place.pixel_width, pixel_width, 1e-9);
        assert_close(place.pixel_height, pixel_height, 1e-9);
    }
}
