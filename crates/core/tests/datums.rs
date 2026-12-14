//! Conversions between old and new datums, which need the grids that are built in.
//!
//! The expected positions come from pyproj 3.8.0 (PROJ 9.8.1) with the files of PROJ-data 1.25.0.

use geotiffication_core::{Crs, accuracy, transform_point};

const WGS_84: u32 = 4326;
const NAD27: u32 = 4267;

/// The distance on the ground is at most 1 cm.
#[track_caller]
fn assert_near(name: &str, (x, y): (f64, f64), expected: (f64, f64)) {
    let is_in_degrees = expected.0.abs() <= 180.0;
    let unit = if is_in_degrees { 111_320.0 } else { 1.0 };
    let off = (x - expected.0).hypot(y - expected.1) * unit;
    assert!(off < 0.01, "{name}: {off} m off, at {x}, {y}");
}

fn accuracy_at(from: u32, to: u32, place: (f64, f64)) -> geotiffication_core::Accuracy {
    let crs = |code| Crs::from_epsg(code).unwrap();
    accuracy(&crs(from), &crs(to), place).unwrap()
}

#[test]
fn old_datums_are_converted_with_the_grids_of_their_countries() {
    // The last number is how far off the result would be without the grid, in metres.
    for (name, from, to, (x, y), expected, _) in [
        (
            "Kansas",
            NAD27,
            WGS_84,
            (-98.0, 38.5),
            (-98.000328039, 38.500009761),
            2.12,
        ),
        (
            "Alaska",
            NAD27,
            WGS_84,
            (-150.0, 64.0),
            (-150.002316399, 63.999521832),
            5.71,
        ),
        (
            "British Columbia",
            NAD27,
            WGS_84,
            (-120.0, 55.0),
            (-120.001413431, 54.999951456),
            14.92,
        ),
        (
            "Ohio",
            26717,
            26917,
            (330_000.0, 4_430_000.0),
            (330_012.861137, 4_430_216.952744),
            5.05,
        ),
        (
            "Hawaii",
            4135,
            WGS_84,
            (-157.8, 21.3),
            (-157.797257688, 21.296834969),
            1.08,
        ),
        (
            "Puerto Rico",
            4139,
            WGS_84,
            (-66.1, 18.4),
            (-66.099610626, 18.398004217),
            3.0,
        ),
        (
            "London",
            27700,
            32630,
            (530_000.0, 180_000.0),
            (699_294.414432, 5_709_783.426876),
            1.75,
        ),
        (
            "Paris",
            27572,
            2154,
            (600_000.0, 2_428_000.0),
            (651_313.026226, 6_861_349.809553),
            1.39,
        ),
        (
            "Madrid",
            23030,
            25830,
            (440_000.0, 4_474_000.0),
            (439_890.593581, 4_473_792.531),
            0.32,
        ),
        (
            "Munich",
            31468,
            25832,
            (4_468_000.0, 5_333_000.0),
            (691_104.098702, 5_334_410.790941),
            0.28,
        ),
        (
            "Wellington",
            27200,
            2193,
            (2_660_000.0, 5_990_000.0),
            (1_749_978.122, 5_428_287.678),
            2.61,
        ),
        (
            "Alice Springs",
            4202,
            4283,
            (133.9, -23.7),
            (133.901271148, -23.698549039),
            1.04,
        ),
    ] {
        assert_near(name, transform_point(from, to, x, y).unwrap(), expected);
    }
}

/// Computed with the grid of each place's own country alone. PROJ by itself is 6 to 8 m off in New York, Boston and
/// Chicago, and 1.5 m in Toronto.
#[test]
fn each_side_of_the_borders_of_the_usa_uses_the_grid_of_its_own_country() {
    for (name, (x, y), expected) in [
        ("New York", (-74.0, 40.7), (-73.999584364, 40.700102119)),
        ("Boston", (-71.1, 42.3), (-71.099495901, 42.300097461)),
        ("Chicago", (-87.65, 41.85), (-87.650052336, 41.850032907)),
        ("Detroit", (-83.05, 42.35), (-83.049921905, 42.350038204)),
        ("Seattle", (-122.3, 47.6), (-122.301236507, 47.599820895)),
        ("Key West", (-81.8, 24.6), (-81.799814563, 24.600422938)),
        ("Juneau", (-134.4, 58.3), (-134.401771938, 58.299672366)),
        ("Toronto", (-79.4, 43.7), (-79.399801389, 43.7000569)),
        ("Montreal", (-73.6, 45.5), (-73.599588606, 45.500039902)),
        ("Vancouver", (-123.1, 49.25), (-123.101319722, 49.249829092)),
        ("Winnipeg", (-97.1, 49.9), (-97.10032077, 49.899999355)),
        (
            "Whitehorse",
            (-135.05, 60.7),
            (-135.051872397, 60.699707208),
        ),
    ] {
        // NAD83, WGS 84, and by way of Web Mercator.
        for to in [4269, WGS_84] {
            let name = format!("{name} to {to}");
            let found = transform_point(NAD27, to, x, y).unwrap();
            assert_near(&name, found, expected);
            let back = transform_point(to, NAD27, expected.0, expected.1).unwrap();
            assert_near(&format!("{name} and back"), back, (x, y));
        }
        let (east, north) = transform_point(NAD27, 3857, x, y).unwrap();
        let found = transform_point(3857, WGS_84, east, north).unwrap();
        assert_near(&format!("{name} to Web Mercator"), found, expected);
    }
}

#[test]
fn a_conversion_within_one_datum_is_exact() {
    for (from, to, place) in [
        (32632, 3857, (500_000.0, 5_500_000.0)),
        (3857, WGS_84, (1_000_000.0, 6_000_000.0)),
        (26717, NAD27, (330_000.0, 4_430_000.0)),
        (27700, 27700, (530_000.0, 180_000.0)),
    ] {
        let found = accuracy_at(from, to, place);
        assert_eq!((found.metres, found.missing), (Some(0.0), None), "{from}");
    }
}

/// The figures are those of the EPSG register, but for the USA: see crates/gdal-src/border.sql.
#[test]
fn the_accuracy_is_that_of_the_method_used_at_the_place() {
    for (from, to, place, metres) in [
        (25832, WGS_84, (500_000.0, 5_500_000.0), 1.0),
        (NAD27, WGS_84, (-74.0, 40.7), 1.9),
        (NAD27, WGS_84, (-79.4, 43.7), 2.0),
        (NAD27, 4269, (-74.0, 40.7), 0.15),
        (4269, NAD27, (-79.4, 43.7), 1.5),
        (27700, 4258, (530_000.0, 180_000.0), 0.03),
    ] {
        let found = accuracy_at(from, to, place);
        assert_eq!(found.metres, Some(metres), "{from} to {to} at {place:?}");
    }
}

#[test]
fn a_grid_that_would_do_better_is_named() {
    // AGD84 in Perth. Its grid is left out for its size.
    let found = accuracy_at(4203, 4283, (115.9, -32.0));
    let missing = found.missing.expect("a grid is missing");
    assert_eq!(missing.name, "au_icsm_National_84_02_07_01.tif");
    assert_eq!((found.metres, missing.metres), (Some(1.0), 0.1));

    // Several would do, some with two grids: the best is named. And of two grids, the one that is not built in.
    for (from, to, place, name, others, metres) in [
        (
            4203,
            7844,
            (115.9, -32.0),
            "au_icsm_National_84_02_07_01.tif",
            0,
            0.11,
        ),
        (
            NAD27,
            6318,
            (-98.0, 38.5),
            "us_noaa_nadcon5_nad83_1986_nad83_harn_conus.tif",
            3,
            0.18,
        ),
    ] {
        let missing = accuracy_at(from, to, place).missing.unwrap();
        assert_eq!(
            (missing.name.as_str(), missing.others, missing.metres),
            (name, others, metres)
        );
    }

    // Nothing better is known, and something hardly better.
    for (from, to, place) in [
        (27700, 4258, (530_000.0, 180_000.0)),
        (4203, WGS_84, (115.9, -32.0)),
        (4269, WGS_84, (-79.4, 43.7)),
    ] {
        assert_eq!(accuracy_at(from, to, place).missing, None, "{from}");
    }
}

#[test]
fn the_accuracy_is_unknown_where_both_datums_are_only_taken_to_be_the_same() {
    // It only says which ellipsoid it uses.
    let found = accuracy_at(4008, WGS_84, (-98.0, 38.5));
    assert_eq!((found.metres, found.missing), (None, None));
}
