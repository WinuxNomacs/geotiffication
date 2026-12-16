//! Numbers about the pixels in each of several zones.

use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use geotiffy_core::{Crs, Outlines, Raster, Ruler, Zone, ZoneName, Zoned, Zones};
use tempfile::TempDir;
use test_files::{HEIGHT, WIDTH, hill};

const CORNER: (f64, f64) = (500_000.0, 4_983_000.0);
const PIXEL: f64 = 10.0;

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn folder() -> (TempDir, impl Fn(&str) -> PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_owned();
    (folder, move |name: &str| path.join(name))
}

fn write_hills(path: &Path) {
    test_files::write_hills(path, 32631, CORNER, (PIXEL, -PIXEL));
}

/// A place in UTM zone 31N, from a column and a row of the hills.
fn at_pixel((column, row): (f64, f64)) -> (f64, f64) {
    (CORNER.0 + column * PIXEL, CORNER.1 - row * PIXEL)
}

/// The text of a polygon whose outlines are given in columns and rows.
fn polygon(outlines: &[&[(f64, f64)]]) -> String {
    let outline = |corners: &&[(f64, f64)]| {
        let closed = corners.iter().chain(&corners[..1]);
        let texts: Vec<String> = closed
            .map(|&corner| at_pixel(corner))
            .map(|(x, y)| format!("[{x}, {y}]"))
            .collect();
        format!("[{}]", texts.join(", "))
    };
    let outlines: Vec<String> = outlines.iter().map(outline).collect();
    format!("[{}]", outlines.join(", "))
}

/// Writes GeoJSON in UTM zone 31N. Each feature has a name, and the text of one or more polygons.
fn write_features(path: &Path, features: &[(&str, &[String])]) {
    let features: Vec<String> = (features.iter())
        .map(|(name, polygons)| {
            let shape = polygons.join(", ");
            format!(
                r#"{{"type": "Feature", "properties": {{"name": "{name}", "size": 3}},
                    "geometry": {{"type": "MultiPolygon", "coordinates": [{shape}]}}}}"#
            )
        })
        .collect();
    let crs = r#"{"type": "name", "properties": {"name": "urn:ogc:def:crs:EPSG::32631"}}"#;
    let text = format!(
        r#"{{"type": "FeatureCollection", "crs": {crs}, "features": [{}]}}"#,
        features.join(", ")
    );
    fs::write(path, text).unwrap();
}

fn by_outlines(file: &Path, outlines: &Path, field: Option<&str>) -> Result<Zoned, String> {
    let outlines = Outlines::load(outlines, field).map_err(|error| error.to_string())?;
    let raster = Raster::open(file).unwrap();
    (raster.zones(1, &Zones::Outlines(&outlines), &mut go_on)).map_err(|error| error.to_string())
}

fn by_values(file: &Path, zones: &Path) -> Result<Zoned, String> {
    let zones = Raster::open(zones).unwrap();
    let zones = Zones::Values {
        raster: &zones,
        band: 1,
    };
    let raster = Raster::open(file).unwrap();
    (raster.zones(1, &zones, &mut go_on)).map_err(|error| error.to_string())
}

/// Compares the numbers about a zone with those of a list of its values.
fn assert_sums_up(zone: &Zone, values: &[f64]) {
    let count = values.len() as f64;
    let sum: f64 = values.iter().sum();
    let mean = sum / count;
    let spread: f64 = values.iter().map(|value| (value - mean).powi(2)).sum();
    let found = zone.values.as_ref().unwrap();
    assert_eq!(zone.pixels, values.len() as u64, "{}", zone.name);
    for (found, expected) in [
        (zone.sum, sum),
        (found.mean, mean),
        (found.standard_deviation, (spread / count).sqrt()),
        (
            found.lowest,
            values.iter().copied().fold(f64::MAX, f64::min),
        ),
        (
            found.highest,
            values.iter().copied().fold(f64::MIN, f64::max),
        ),
    ] {
        let away = (found - expected).abs();
        assert!(away <= 1e-9 * expected.abs().max(1.0), "{found} {expected}");
    }
}

/// The values of the hills at these pixels.
fn hills(is_inside: impl Fn(usize, usize) -> bool) -> Vec<f64> {
    (0..HEIGHT)
        .flat_map(|row| (0..WIDTH).map(move |column| (column, row)))
        .filter(|&(column, row)| is_inside(column, row))
        .map(|(column, row)| f64::from(hill(column, row)))
        .collect()
}

#[test]
fn each_polygon_sums_up_the_pixels_with_their_middle_inside() {
    let (_folder, at) = folder();
    let (file, areas) = (at("hills.tif"), at("areas.geojson"));
    write_hills(&file);
    test_files::make_holes(&file, &[(31, 41), (100, 100)]);
    let field: &[(f64, f64)] = &[(30.0, 40.0), (60.4, 40.0), (60.4, 70.6), (30.0, 70.6)];
    let hole: &[(f64, f64)] = &[(35.0, 45.0), (40.0, 45.0), (40.0, 50.0), (35.0, 50.0)];
    let triangle: &[(f64, f64)] = &[(50.0, 60.0), (150.0, 60.0), (50.0, 160.0)];
    let island: &[(f64, f64)] = &[(200.0, 10.0), (203.0, 10.0), (203.0, 12.0), (200.0, 12.0)];
    write_features(
        &areas,
        &[
            ("field, large", &[polygon(&[field, hole])]),
            // Lies over the field in part, and has a second part far away.
            ("triangle", &[polygon(&[triangle]), polygon(&[island])]),
        ],
    );
    let found = by_outlines(&file, &areas, Some("name")).unwrap();
    assert!(found.in_metres);
    let names: Vec<_> = found.zones.iter().map(|it| it.name.to_string()).collect();
    assert_eq!(names, ["field, large", "triangle"]);

    let has_data = |column, row| ![(31, 41), (100, 100)].contains(&(column, row));
    let in_field = hills(|column, row| {
        let in_hole = (35..40).contains(&column) && (45..50).contains(&row);
        (30..60).contains(&column) && (40..71).contains(&row) && !in_hole && has_data(column, row)
    });
    assert_sums_up(&found.zones[0], &in_field);
    let in_triangle = hills(|column, row| {
        // The middle of a pixel never lies on the slanted side but on the diagonal of pixels, which is tested elsewhere.
        let in_triangle = column >= 50 && row >= 60 && column + row + 1 < 210;
        let in_island = (200..203).contains(&column) && (10..12).contains(&row);
        (in_triangle || in_island) && has_data(column, row)
    });
    let on_side = (50..150).filter(|column| *column != 100 || has_data(100, 109));
    let on_side = on_side.count() as u64;
    let triangle = &found.zones[1];
    // A middle exactly on a side belongs to one of the two areas beside it, so all or none of them count.
    assert!([0, on_side].contains(&(triangle.pixels - in_triangle.len() as u64)));

    // In the middle of the zone, its map is 0.04% too small in each direction.
    let size = found.zones[0].area / in_field.len() as f64;
    assert!((size - 100.0 / 0.9996 / 0.9996).abs() < 0.001, "{size}");
    assert!((found.zones[0].area_without_data - size).abs() < 0.001);
    assert_eq!(found.zones[0].most_common, None);

    let csv = found.table().csv();
    let mut rows = csv.lines();
    assert_eq!(
        rows.next(),
        Some(
            "zone,pixels,area,area_without_data,sum,mean,lowest,highest,standard_deviation,most_common"
        )
    );
    assert!(rows.next().unwrap().starts_with("\"field, large\",904,"));
}

#[test]
fn polygons_without_a_chosen_name_have_numbers() {
    let (_folder, at) = folder();
    let (file, areas) = (at("hills.tif"), at("areas.geojson"));
    write_hills(&file);
    let square = |from: f64| {
        let to = from + 5.0;
        polygon(&[&[(from, 0.0), (to, 0.0), (to, 5.0), (from, 5.0)]])
    };
    write_features(&areas, &[("a", &[square(0.0)]), ("b", &[square(20.0)])]);
    // One without any polygon has no place, but keeps its number.
    write_features(
        &areas,
        &[
            ("a", &[square(0.0)]),
            ("nothing", &[]),
            ("b", &[square(20.0)]),
        ],
    );
    let outlines = Outlines::load(&areas, None).unwrap();
    let names: Vec<_> = outlines.list.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(names, ["1", "3"]);
    write_features(&areas, &[("a", &[square(0.0)]), ("b", &[square(20.0)])]);
    let outlines = Outlines::load(&areas, None).unwrap();
    assert_eq!(outlines.fields, ["name", "size"]);
    let names: Vec<_> = outlines.list.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(names, ["1", "2"]);
    let error = by_outlines(&file, &areas, Some("title")).unwrap_err();
    assert!(error.contains("areas.geojson"), "{error}");
    assert!(
        error.contains("it has no column title, only name, size"),
        "{error}"
    );
    // A column of numbers names them too.
    let found = by_outlines(&file, &areas, Some("size")).unwrap();
    assert_eq!(found.zones[1].name, ZoneName::Text("3".into()));
}

/// So many pixels that they are read in several parts, with zones across their borders.
#[test]
fn a_large_file_gives_the_same_as_its_values() {
    let (_folder, at) = folder();
    let file = at("large.tif");
    let (width, height) = (2500, 4000);
    let value = |column: usize, row: usize| ((column * 31 + row * 7919) % 1009) as u16;
    let numbers: Vec<u16> = (0..width * height)
        .map(|it| value(it % width, it / width))
        .collect();
    test_files::write_numbers(&file, (width, height), &numbers);
    test_files::give_position(&file);
    let areas = at("areas.shp");
    let origin = Raster::open(&file).unwrap().info().placement.unwrap();
    let place = |column: usize, row: usize| {
        let (x, y) = (column as f64 * PIXEL, row as f64 * PIXEL);
        (origin.west + x, origin.north - y)
    };
    let rectangle = |[west, north, east, south]: [usize; 4]| {
        [
            place(west, north),
            place(east, north),
            place(east, south),
            place(west, south),
        ]
    };
    let limits = [
        [100, 5, 2400, 3990],
        [700, 1000, 703, 3000],
        [0, 0, 2500, 4000],
    ];
    let outlines = limits.map(rectangle);
    let outlines: Vec<&[(f64, f64)]> = outlines.iter().map(|it| &it[..]).collect();
    test_files::write_shapefile(&areas, &outlines, Some(32631));
    let found = by_outlines(&file, &areas, None).unwrap();
    for ([west, north, east, south], zone) in limits.into_iter().zip(&found.zones) {
        let values: Vec<f64> = (north..south)
            .flat_map(|row| (west..east).map(move |column| f64::from(value(column, row))))
            .collect();
        assert_sums_up(zone, &values);
        assert_eq!(zone.area_without_data, 0.0);
        let mut counts = [0; 1009];
        for value in &values {
            counts[*value as usize] += 1;
        }
        let most = counts.iter().max().unwrap();
        let most_common = counts.iter().position(|count| count == most).unwrap();
        assert_eq!(zone.most_common, Some(most_common as f64));
    }

    let mut calls = 0;
    let raster = Raster::open(&file).unwrap();
    let outlines = Outlines::load(&areas, None).unwrap();
    let error = raster
        .zones(1, &Zones::Outlines(&outlines), &mut |_| {
            calls += 1;
            ControlFlow::Break(())
        })
        .unwrap_err();
    assert!(error.is_cancelled());
    assert_eq!(calls, 1);
}

#[test]
fn what_lies_beside_the_file_is_without_data() {
    let (_folder, at) = folder();
    let (file, areas) = (at("hills.tif"), at("areas.geojson"));
    write_hills(&file);
    let half: &[(f64, f64)] = &[(-20.0, 50.0), (20.0, 50.0), (20.0, 60.0), (-20.0, 60.0)];
    let outside: &[(f64, f64)] = &[(-20.0, 50.0), (-10.0, 50.0), (-10.0, 60.0), (-20.0, 60.0)];
    write_features(
        &areas,
        &[
            ("half", &[polygon(&[half])]),
            ("outside", &[polygon(&[outside])]),
        ],
    );
    let found = by_outlines(&file, &areas, Some("name")).unwrap();
    let corners: Vec<_> = half.iter().copied().map(at_pixel).collect();
    let ruler = Ruler::new(Some(&Crs::from_epsg(32631).unwrap())).unwrap();
    let whole = ruler.area(&corners).unwrap().value;
    let zone = &found.zones[0];
    assert_eq!(zone.pixels, 200);
    assert!((zone.area - whole / 2.0).abs() < whole * 1e-5);
    assert!((zone.area + zone.area_without_data - whole).abs() < whole * 1e-9);
    let zone = &found.zones[1];
    assert_eq!((zone.pixels, zone.area, zone.sum), (0, 0.0, 0.0));
    assert_eq!((&zone.values, zone.most_common), (&None, None));
    assert!((zone.area_without_data - whole / 4.0).abs() < whole * 1e-5);

    write_features(&areas, &[("outside", &[polygon(&[outside])])]);
    let error = by_outlines(&file, &areas, None).unwrap_err();
    assert!(
        error.contains("the outlines lie outside the file"),
        "{error}"
    );
}

#[test]
fn the_pixels_with_the_same_value_are_a_zone() {
    let (_folder, at) = folder();
    let (file, codes) = (at("hills.tif"), at("codes.tif"));
    write_hills(&file);
    test_files::write_codes(&codes, WIDTH, HEIGHT);
    let found = by_values(&file, &codes).unwrap();
    let names: Vec<_> = found.zones.iter().map(|zone| zone.name.clone()).collect();
    assert_eq!(names, [10.0, 30.0, 77.0].map(ZoneName::Value));
    let code = |column: usize, row: usize| match (column, row) {
        (0, 0) => 77,
        (0..151, _) => 10,
        _ => 30,
    };
    for (zone, name) in found.zones.iter().zip([10, 30, 77]) {
        assert_sums_up(zone, &hills(|column, row| code(column, row) == name));
    }

    // Also in what the values stand for.
    test_files::describe_band(&codes);
    let found = by_values(&file, &codes).unwrap();
    assert_eq!(found.zones[0].name, ZoneName::Value(-19.0));
}

/// Between two classes there is no third one.
#[test]
fn zones_with_other_pixels_keep_their_values() {
    let (_folder, at) = folder();
    let (file, codes) = (at("hills.tif"), at("codes.tif"));
    write_hills(&file);
    // Pixels of 70 metres, which begin 30 metres further to the east and reach beyond the hills.
    let numbers: Vec<u8> = (0..50 * 40).map(|it| [3, 200][it % 50 % 2]).collect();
    test_files::write_numbers(&codes, (50, 40), &numbers);
    let transform = [CORNER.0 + 30.0, 70.0, 0.0, CORNER.1, 0.0, -70.0];
    test_files::lie_at(&codes, 32631, &transform);
    let found = by_values(&file, &codes).unwrap();
    assert_eq!(found.zones.len(), 2);
    for (index, zone) in found.zones.iter().enumerate() {
        let is_inside = |column: usize, _| column >= 3 && (column - 3) / 7 % 2 == index;
        assert_sums_up(zone, &hills(is_inside));
    }

    // And when their pixels are finer: those of the file that is summed up stay.
    let numbers: Vec<u8> = (0..1000 * 1000)
        .map(|it| [3, 200][it % 1000 / 500])
        .collect();
    test_files::write_numbers(&codes, (1000, 1000), &numbers);
    let transform = [CORNER.0, 3.0, 0.0, CORNER.1, 0.0, -3.0];
    test_files::lie_at(&codes, 32631, &transform);
    let found = by_values(&file, &codes).unwrap();
    let pixels: Vec<_> = found.zones.iter().map(|zone| zone.pixels).collect();
    assert_eq!(pixels, [150 * 200, 150 * 200]);
}

#[test]
fn what_makes_no_zones_is_refused() {
    let (_folder, at) = folder();
    let (file, codes) = (at("hills.tif"), at("codes.tif"));
    write_hills(&file);
    let numbers: Vec<f32> = (0..WIDTH * HEIGHT).map(|it| it as f32).collect();
    test_files::write_numbers(&codes, (WIDTH, HEIGHT), &numbers);
    test_files::give_position(&codes);
    test_files::lie_at(
        &codes,
        32631,
        &[CORNER.0, PIXEL, 0.0, CORNER.1, 0.0, -PIXEL],
    );
    // 60,000 are still possible.
    assert_eq!(by_values(&file, &codes).unwrap().zones.len(), 60_000);
    let many = at("many.tif");
    let numbers: Vec<f32> = (0..400 * 300).map(|it| it as f32).collect();
    test_files::write_numbers(&many, (400, 300), &numbers);
    let error = by_values(&many, &many).unwrap_err();
    assert!(error.contains("many.tif holds more than 100000"), "{error}");

    test_files::lie_at(
        &codes,
        32631,
        &[CORNER.0 + 1e5, PIXEL, 0.0, CORNER.1, 0.0, -PIXEL],
    );
    let error = by_values(&file, &codes).unwrap_err();
    assert!(error.contains("no zone lies where"), "{error}");

    let raster = Raster::open(&file).unwrap();
    let zones = Zones::Values {
        raster: &raster,
        band: 2,
    };
    assert!(raster.zones(1, &zones, &mut go_on).is_err());
    let zones = Zones::Values {
        raster: &raster,
        band: 1,
    };
    assert!(raster.zones(0, &zones, &mut go_on).is_err());

    test_files::write(&file, "DEFLATE");
    test_files::damage_pixels(&file);
    let areas = at("areas.geojson");
    let everything: &[(f64, f64)] = &[(0.0, 0.0), (300.0, 0.0), (300.0, 200.0), (0.0, 200.0)];
    write_features(&areas, &[("all", &[polygon(&[everything])])]);
    let error = by_outlines(&file, &areas, None).unwrap_err();
    assert!(error.contains("hills.tif"), "{error}");
}

/// So is the ground of a hole that reaches beyond the file.
#[test]
fn ground_beside_a_file_in_degrees_is_measured_on_the_earth() {
    let (_folder, at) = folder();
    let file = at("degrees.tif");
    test_files::write_numbers(&file, (100, 100), &[1.0_f32; 100 * 100]);
    test_files::lie_at(&file, 4326, &[0.0, 0.1, 0.0, 60.0, 0.0, -0.1]);
    let rectangle = |[west, south, east, north]: [f64; 4]| {
        vec![(west, north), (east, north), (east, south), (west, south)]
    };
    let edge = rectangle([5.0, 52.0, 15.0, 58.0]);
    let hole = rectangle([8.0, 54.0, 12.0, 56.0]);
    let crs = Crs::from_epsg(4326).unwrap();
    let ruler = Ruler::new(Some(&crs)).unwrap();
    // The ruler follows great circles from corner to corner, and an outline the lines of its map. On short sides it is the same.
    let in_short_sides = |outline: &[(f64, f64)]| {
        let next = outline.iter().cycle().skip(1);
        let sides = outline.iter().zip(next).flat_map(|(one, other)| {
            (0..2000).map(move |step| {
                let part = f64::from(step) / 2000.0;
                let between = |one: f64, other: f64| one + (other - one) * part;
                (between(one.0, other.0), between(one.1, other.1))
            })
        });
        ruler.area(&sides.collect::<Vec<_>>()).unwrap().value
    };
    let ground = in_short_sides(&edge) - in_short_sides(&hole);
    let outlines = Outlines::one(vec![edge, hole], Some(crs));
    let raster = Raster::open(&file).unwrap();
    let found = raster
        .zones(1, &Zones::Outlines(&outlines), &mut go_on)
        .unwrap();
    let zone = &found.zones[0];
    assert_eq!(zone.pixels, 50 * 60 - 20 * 20);
    let whole = zone.area + zone.area_without_data;
    assert!((whole - ground).abs() < ground * 1e-4, "{whole} {ground}");
    // A little less than half, since the hole is not in the middle.
    let share = zone.area / ground;
    assert!((share - 2600.0 / 5200.0).abs() < 0.01, "{share}");
}

/// Where an outline crosses itself, what it goes round twice is no part of it, in the file and beside it.
#[test]
fn ground_beside_a_file_counts_as_in_it_where_an_outline_crosses_itself() {
    let (_folder, at) = folder();
    let (file, areas) = (at("hills.tif"), at("areas.geojson"));
    write_hills(&file);
    // Two triangles that meet at their tips: one left of the file, one in it. Their areas go round in opposite ways.
    let bow: &[(f64, f64)] = &[(-20.0, 40.0), (20.0, 80.0), (20.0, 40.0), (-20.0, 80.0)];
    // Wider than the squares that the ground beside a file is laid on.
    let wide: &[(f64, f64)] = &[(-9000.0, 40.0), (20.0, 40.0), (20.0, 60.0), (-9000.0, 60.0)];
    write_features(
        &areas,
        &[("bow", &[polygon(&[bow])]), ("wide", &[polygon(&[wide])])],
    );
    let found = by_outlines(&file, &areas, Some("name")).unwrap();
    let pixel = PIXEL * PIXEL;
    let triangle = 40.0 * 20.0 / 2.0 * pixel;
    let zone = &found.zones[0];
    for found in [zone.area, zone.area_without_data] {
        // Pixels whose middle lies on a side count on one of the two sides.
        assert!(
            (found - triangle).abs() < triangle * 0.06,
            "{found} {triangle}"
        );
    }
    // The map is a little larger than the ground.
    let beside = found.zones[1].area_without_data / (9000.0 * 20.0 * pixel);
    assert!((beside - 1.0).abs() < 0.01, "{beside}");
}

/// Far from the middle of its zone, a map in UTM shows the earth much too large.
#[test]
fn pixels_count_with_the_ground_at_their_own_place() {
    let (_folder, at) = folder();
    let file = at("wide.tif");
    test_files::write_numbers(&file, (100, 10), &[1_u8; 1000]);
    let side = 30_000.0;
    let transform = [CORNER.0, side, 0.0, CORNER.1, 0.0, -side];
    test_files::lie_at(&file, 32631, &transform);
    let crs = Crs::from_epsg(32631).unwrap();
    let ruler = Ruler::new(Some(&crs)).unwrap();
    let raster = Raster::open(&file).unwrap();
    let areas = [0.0, 90.0].map(|column| {
        let (west, north) = (CORNER.0 + column * side, CORNER.1);
        let (east, south) = (west + 10.0 * side, north - 10.0 * side);
        let corners = vec![(west, north), (east, north), (east, south), (west, south)];
        let expected = ruler.area(&corners).unwrap().value;
        let outlines = Outlines::one(vec![corners], Some(crs.clone()));
        let found = raster
            .zones(1, &Zones::Outlines(&outlines), &mut go_on)
            .unwrap();
        let area = found.zones[0].area;
        assert!((area / expected - 1.0).abs() < 0.01, "{area} {expected}");
        area
    });
    assert!(areas[1] < areas[0] * 0.9);
}

/// Zones are never mixed, however many there are, and 0 has no sign.
#[test]
fn zones_of_many_kinds_keep_their_values_on_other_pixels() {
    let (_folder, at) = folder();
    let (file, codes) = (at("hills.tif"), at("codes.tif"));
    write_hills(&file);
    let numbers: Vec<f32> = (0..50 * 40)
        .map(|it| (it * 7919 % 2003) as f32 / 8.0)
        .collect();
    test_files::write_numbers(&codes, (50, 40), &numbers);
    test_files::lie_at(&codes, 32631, &[CORNER.0, 70.0, 0.0, CORNER.1, 0.0, -70.0]);
    let found = by_values(&file, &codes).unwrap();
    assert!(found.zones.len() > 1000);
    for zone in &found.zones {
        let ZoneName::Value(value) = zone.name else {
            panic!("{}", zone.name);
        };
        assert!(numbers.contains(&(value as f32)), "{value}");
    }

    // GDAL writes no block that only holds 0, so something else lies beside them.
    let numbers: Vec<f32> = (0..WIDTH * HEIGHT)
        .map(|it| {
            if it % WIDTH == 0 {
                5.0
            } else {
                [0.0, -0.0][it / WIDTH % 2]
            }
        })
        .collect();
    test_files::write_numbers(&codes, (WIDTH, HEIGHT), &numbers);
    test_files::lie_at(
        &codes,
        32631,
        &[CORNER.0, PIXEL, 0.0, CORNER.1, 0.0, -PIXEL],
    );
    let found = by_values(&file, &codes).unwrap();
    let names: Vec<_> = found.zones.iter().map(|it| it.name.to_string()).collect();
    assert_eq!(names, ["0", "5"]);
}

#[test]
fn the_most_common_value_is_left_out_when_there_are_too_many() {
    let (_folder, at) = folder();
    let (file, zones) = (at("numbers.tif"), at("zones.tif"));
    let size = (2500, 2100);
    let numbers: Vec<u32> = (0..2500 * 2100).collect();
    test_files::write_numbers(&file, size, &numbers);
    test_files::write_numbers(&zones, size, &vec![1_u8; numbers.len()]);
    let found = by_values(&file, &zones).unwrap();
    assert!(!found.in_metres);
    let zone = &found.zones[0];
    assert_eq!((zone.pixels, zone.most_common), (5_250_000, None));
    assert_eq!(zone.area, 5_250_000.0);
}
