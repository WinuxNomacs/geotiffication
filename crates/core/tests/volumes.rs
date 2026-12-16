//! How much lies above a base and below it, for shapes whose volume is known.

use std::f64::consts::PI;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use geotiffy_core::{Base, Crs, Outline, Outlines, Raster, Rim, Volume, Volumes};
use tempfile::TempDir;

const CORNER: (f64, f64) = (500_000.0, 4_983_000.0);
/// The side of the raster in pixels, and that of a pixel in metres.
const SIDE: usize = 400;
const PIXEL: f64 = 0.5;
/// How much larger the ground is than its map, in the middle of zone 31.
const GROUND: f64 = 1.0 / (0.9996 * 0.9996);

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn folder() -> (TempDir, impl Fn(&str) -> PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_owned();
    (folder, move |name: &str| path.join(name))
}

/// Writes a height for the middle of each pixel, given in metres from the top left corner.
fn write(path: &Path, height: impl Fn(f64, f64) -> f64) {
    let heights: Vec<f64> = (0..SIDE * SIDE)
        .map(|it| {
            let middle = |index: usize| (index as f64 + 0.5) * PIXEL;
            height(middle(it % SIDE), middle(it / SIDE))
        })
        .collect();
    test_files::write_numbers(path, (SIDE, SIDE), &heights);
    let transform = [CORNER.0, PIXEL, 0.0, CORNER.1, 0.0, -PIXEL];
    test_files::lie_at(path, 32631, &transform);
}

/// A pile in the shape of a cone, 20 metres high and 80 wide, in the middle.
fn cone(x: f64, y: f64) -> f64 {
    (20.0 - (x - 100.0).hypot(y - 100.0) / 2.0).max(0.0)
}

const CONE: f64 = PI * 40.0 * 40.0 * 20.0 / 3.0;

fn slope(x: f64, y: f64) -> f64 {
    300.0 + 0.2 * x - 0.1 * y
}

/// Corners in metres from the top left corner of the raster, to the right and down.
fn outline(name: &str, corners: &[(f64, f64)]) -> Outline {
    let corners = (corners.iter()).map(|(x, y)| (CORNER.0 + x, CORNER.1 - y));
    Outline {
        name: name.into(),
        polygons: vec![vec![corners.collect()]],
    }
}

fn all(list: Vec<Outline>) -> Outlines {
    Outlines {
        list,
        crs: Some(Crs::from_epsg(32631).unwrap()),
        fields: Vec::new(),
    }
}

fn all_of(name: &str, corners: &[(f64, f64)]) -> Outlines {
    all(vec![outline(name, corners)])
}

/// Around the foot of the cone, with nothing of it outside.
fn around_cone() -> Outlines {
    let corners = [(50.0, 45.0), (155.0, 50.0), (150.0, 160.0), (45.0, 150.0)];
    all(vec![outline("pile", &corners)])
}

fn measure(file: &Path, outlines: Option<&Outlines>, base: &Base) -> Result<Volumes, String> {
    let raster = Raster::open(file).unwrap();
    (raster.volumes(1, outlines, base, &mut go_on)).map_err(|error| error.to_string())
}

fn one(file: &Path, outlines: Option<&Outlines>, base: &Base) -> Volume {
    let mut found = measure(file, outlines, base).unwrap();
    assert!(found.in_metres);
    assert_eq!(found.volumes.len(), 1);
    found.volumes.remove(0)
}

fn assert_close(found: f64, expected: f64, within: f64) {
    assert!((found - expected).abs() <= within, "{found} {expected}");
}

#[test]
fn a_cone_on_level_ground_is_as_large_as_geometry_says() {
    let (_folder, at) = folder();
    let file = at("cone.tif");
    write(&file, |x, y| 100.0 + cone(x, y));
    let outlines = around_cone();
    for base in [
        Base::Rim(Rim::Plane),
        Base::Rim(Rim::Lowest),
        Base::Rim(Rim::Mean),
        Base::Level(100.0),
    ] {
        let volume = one(&file, Some(&outlines), &base);
        assert_eq!(volume.name.as_deref(), Some("pile"));
        // In steps of half a metre a cone has not quite its volume.
        assert_close(volume.above, CONE * GROUND, CONE * 1e-3);
        assert_close(volume.below, 0.0, 1e-6);
        assert_close(volume.net(), volume.above, 1e-6);
        let (low, high) = volume.base.unwrap();
        assert_close(low, 100.0, 1e-9);
        assert_close(high, 100.0, 1e-9);
        let rim = matches!(base, Base::Rim(_)).then_some(1.0);
        assert_eq!(volume.rim_with_data, rim);
    }
    // The shoelace formula, for the outline above.
    let volume = one(&file, Some(&outlines), &Base::Level(105.0));
    assert_close(volume.area, 11_325.0 * GROUND, 15.0);
    assert_close(volume.area_without_data, 0.0, 1e-9);
    // Its tip, which is 3/4 as wide and high, and around it 5 metres that are missing.
    let tip = CONE * 0.75_f64.powi(3);
    assert_close(volume.above, tip * GROUND, CONE * 1e-3);
    let below = volume.area * 5.0 - (CONE - tip) * GROUND;
    assert_close(volume.below, below, CONE * 1e-3);
    assert_close(volume.net(), volume.above - volume.below, 1e-9);
}

#[test]
fn on_a_slope_the_base_is_the_tilted_plane_through_the_outline() {
    let (_folder, at) = folder();
    let file = at("slope.tif");
    write(&file, |x, y| slope(x, y) + cone(x, y));
    let outlines = around_cone();
    let volume = one(&file, Some(&outlines), &Base::Rim(Rim::Plane));
    assert_close(volume.above, CONE * GROUND, CONE * 1e-3);
    assert_close(volume.below, 0.0, 1e-3);
    // A pit of the same shape.
    write(&file, |x, y| slope(x, y) - cone(x, y));
    let volume = one(&file, Some(&outlines), &Base::Rim(Rim::Plane));
    assert_close(volume.below, CONE * GROUND, CONE * 1e-3);
    assert_close(volume.above, 0.0, 1e-3);
    // The lowest place along the outline is at its left lower corner.
    let volume = one(&file, Some(&outlines), &Base::Rim(Rim::Lowest));
    let (low, high) = volume.base.unwrap();
    assert_eq!(low, high);
    assert_close(low, slope(45.0, 150.0), 0.2);
    // The mean goes by length, not by the number of corners.
    let sides = [
        ((50.0, 45.0), (155.0, 50.0)),
        ((155.0, 50.0), (150.0, 160.0)),
        ((150.0, 160.0), (45.0, 150.0)),
        ((45.0, 150.0), (50.0, 45.0)),
    ];
    let (mut sum, mut whole) = (0.0, 0.0);
    for ((x, y), (to_x, to_y)) in sides {
        let length = f64::hypot(to_x - x, to_y - y);
        sum += length * (slope(x, y) + slope(to_x, to_y)) / 2.0;
        whole += length;
    }
    let volume = one(&file, Some(&outlines), &Base::Rim(Rim::Mean));
    assert_close(volume.base.unwrap().0, sum / whole, 0.05);

    // A slanted side is longer than it looks from the number of its pixels.
    write(&file, |x, _| x);
    let triangle = all_of("it", &[(50.0, 50.0), (150.0, 50.0), (150.0, 150.0)]);
    let volume = one(&file, Some(&triangle), &Base::Rim(Rim::Mean));
    let slanted = 2_f64.sqrt() * 100.0;
    let mean = (100.0 * 100.0 + 150.0 * 100.0 + 100.0 * slanted) / (200.0 + slanted);
    assert_close(volume.base.unwrap().0, mean, 0.3);
}

#[test]
fn another_raster_is_a_base_also_with_other_pixels_and_units() {
    let (_folder, at) = folder();
    let (file, ground) = (at("surface.tif"), at("ground.tif"));
    write(&file, |x, y| slope(x, y) + cone(x, y) - 2.0);
    write(&ground, slope);
    let other = Raster::open(&ground).unwrap();
    let base = Base::Raster {
        raster: &other,
        band: 1,
    };
    let volume = one(&file, None, &base);
    assert_eq!((volume.name.as_deref(), volume.rim_with_data), (None, None));
    let all = 200.0 * 200.0 * GROUND;
    assert_close(volume.area, all, all * 1e-5);
    assert_close(volume.net(), CONE * GROUND - 2.0 * all, CONE * 1e-3);
    let (low, high) = volume.base.unwrap();
    assert_close(low, slope(0.25, 199.75), 1e-9);
    assert_close(high, slope(199.75, 0.25), 1e-9);

    // Pixels of 2 metres, in feet, and only below a part of the surface.
    let coarse = at("coarse.tif");
    let heights: Vec<f64> = (0..80 * 120)
        .map(|it| {
            let middle = |index: usize| index as f64 * 2.0 + 1.0;
            slope(middle(it % 80), middle(it / 80)) / 0.3048
        })
        .collect();
    test_files::write_numbers(&coarse, (80, 120), &heights);
    let transform = [CORNER.0, 2.0, 0.0, CORNER.1, 0.0, -2.0];
    test_files::lie_at(&coarse, 32631, &transform);
    test_files::measure_in_feet(&coarse);
    let other = Raster::open(&coarse).unwrap();
    let base = Base::Raster {
        raster: &other,
        band: 1,
    };
    let volume = one(&file, None, &base);
    let covered = 160.0 * 200.0 * GROUND;
    assert_close(volume.area, covered, covered * 1e-5);
    assert_close(volume.area_without_data, all - covered, covered * 1e-5);
    assert_close(volume.net(), CONE * GROUND - 2.0 * covered, CONE * 1e-3);
    // In the unit of the surface.
    assert_close(volume.base.unwrap().1, slope(159.0, 1.0), 0.5);
    // Between the middles of coarse pixels the base changes evenly, and not in steps.
    // In steps, this strip along the left side of coarse pixels would have 1.5 cubic metres more.
    let corners = [(20.0, 20.0), (20.5, 20.0), (20.5, 40.0), (20.0, 40.0)];
    let volume = one(&file, Some(&all_of("strip", &corners)), &base);
    assert_close(volume.above, 0.0, 1e-3);
    assert_close(volume.below, 2.0 * 10.0 * GROUND, 0.4);
}

#[test]
fn two_surfaces_without_a_place_are_compared_in_the_unit_of_the_first() {
    let (_folder, at) = folder();
    let (file, feet, other) = (at("metres.tif"), at("feet.tif"), at("other.tif"));
    test_files::write_numbers(&file, (2, 2), &[10.0_f64; 4]);
    test_files::write_numbers(&feet, (2, 2), &[10.0_f64; 4]);
    test_files::measure_in_feet(&feet);
    test_files::write_numbers(&other, (2, 2), &[10.0_f64; 4]);
    test_files::measure_in(&other, "cubits");
    let against = |ground: &Path| {
        let raster = Raster::open(ground).unwrap();
        let base = Base::Raster {
            raster: &raster,
            band: 1,
        };
        measure(&file, None, &base)
    };
    let found = against(&feet).unwrap();
    assert!(!found.in_metres);
    assert_close(found.volumes[0].above, 4.0 * (10.0 - 3.048), 1e-9);
    // A guess would be wrong by some factor.
    let error = against(&other).unwrap_err();
    assert!(
        error.contains("other.tif: its values are in \"cubits\""),
        "{error}"
    );
    assert_close(against(&file).unwrap().volumes[0].above, 0.0, 0.0);
}

#[test]
fn heights_in_feet_give_cubic_metres() {
    let (_folder, at) = folder();
    let file = at("cone.tif");
    write(&file, |x, y| (100.0 + cone(x, y)) / 0.3048);
    test_files::measure_in_feet(&file);
    let outlines = around_cone();
    for base in [Base::Rim(Rim::Plane), Base::Level(100.0 / 0.3048)] {
        let volume = one(&file, Some(&outlines), &base);
        assert_close(volume.above, CONE * GROUND, CONE * 1e-3);
        assert_close(volume.base.unwrap().0, 100.0 / 0.3048, 1e-6);
    }
    write(&file, |x, y| (100.0 - cone(x, y)) / 0.3048);
    test_files::measure_in_feet(&file);
    let volume = one(&file, Some(&outlines), &Base::Rim(Rim::Plane));
    assert_close(volume.below, CONE * GROUND, CONE * 1e-3);

    // Without a coordinate system nothing says how long a side is, so nothing is converted.
    test_files::write_numbers(&file, (3, 2), &[5.0_f32; 6]);
    test_files::measure_in_feet(&file);
    let found = measure(&file, None, &Base::Level(1.0)).unwrap();
    assert!(!found.in_metres);
    let volume = &found.volumes[0];
    assert_eq!((volume.above, volume.area), (24.0, 6.0));
}

#[test]
fn each_outline_has_a_base_of_its_own() {
    let (_folder, at) = folder();
    let file = at("steps.tif");
    // A block of 10 metres on the left, and one of 4 metres, 50 metres higher, on the right.
    write(&file, |x, y| {
        let in_block = |from: f64| (from..from + 20.0).contains(&x) && (50.0..80.0).contains(&y);
        match x < 100.0 {
            true => 10.0 + 10.0 * f64::from(in_block(30.0)),
            false => 60.0 + 4.0 * f64::from(in_block(140.0)),
        }
    });
    let around = |name: &str, from: f64| {
        let to = from + 40.0;
        outline(name, &[(from, 40.0), (to, 40.0), (to, 90.0), (from, 90.0)])
    };
    let outlines = all(vec![
        around("left", 20.0),
        around("right", 130.0),
        around("left, again", 20.0),
    ]);
    let found = measure(&file, Some(&outlines), &Base::Rim(Rim::Plane)).unwrap();
    let volumes: Vec<f64> = found.volumes.iter().map(|it| it.above).collect();
    for (found, expected) in volumes.iter().zip([6000.0, 2400.0, 6000.0]) {
        assert_close(*found, expected * GROUND, 0.5);
    }
    let csv = found.table().csv();
    let mut rows = csv.lines();
    let titles = "outline,above,below,net,area,area_without_data,base_lowest,base_highest";
    assert_eq!(rows.next(), Some(titles));
    assert!(rows.next().unwrap().starts_with("left,600"), "{csv}");
    assert!(rows.nth(1).unwrap().starts_with("\"left, again\",600"));
}

#[test]
fn gaps_in_the_data_are_named_and_not_counted() {
    let (_folder, at) = folder();
    let file = at("cone.tif");
    write(&file, |x, y| {
        // Not known in the left quarter, which holds half of the left side of the outline.
        match x < 50.0 {
            true => test_files::NODATA,
            false => slope(x, y),
        }
    });
    test_files::set_nodata(&file, test_files::NODATA);
    let square = |from: f64, to: f64| {
        all(vec![outline(
            "it",
            &[(from, 60.0), (to, 60.0), (to, 100.0), (from, 100.0)],
        )])
    };
    let volume = one(&file, Some(&square(30.0, 70.0)), &Base::Rim(Rim::Plane));
    assert_close(volume.area, 800.0 * GROUND, 1e-2);
    assert_close(volume.area_without_data, 800.0 * GROUND, 1e-2);
    // The right side, and half of the upper and the lower one.
    assert_close(volume.rim_with_data.unwrap(), 80.0 / 160.0, 0.01);
    assert_close(volume.above + volume.below, 0.0, 1e-3);

    // An outline that leaves the raster has no heights there either.
    let volume = one(&file, Some(&square(180.0, 220.0)), &Base::Rim(Rim::Plane));
    assert_close(volume.rim_with_data.unwrap(), 80.0 / 160.0, 1e-9);
    assert_close(volume.area, 800.0 * GROUND, 1e-2);
    assert_close(volume.area_without_data, 800.0 * GROUND, 1e-2);

    let error = measure(&file, Some(&square(10.0, 40.0)), &Base::Rim(Rim::Mean)).unwrap_err();
    assert!(
        error.contains("there are no heights along the outline"),
        "{error}"
    );
    // Only its right side has heights, and that is a line.
    let outlines = square(10.0, 50.25);
    let error = measure(&file, Some(&outlines), &Base::Rim(Rim::Plane)).unwrap_err();
    assert!(error.contains("lie in a line"), "{error}");
    assert!(measure(&file, Some(&outlines), &Base::Rim(Rim::Mean)).is_ok());
    // With several outlines, the error says which.
    let mut both = square(180.0, 190.0);
    both.list.extend(square(10.0, 40.0).list);
    both.list[1].name = "pit 7".into();
    let error = measure(&file, Some(&both), &Base::Rim(Rim::Lowest)).unwrap_err();
    assert!(error.contains("pit 7"), "{error}");
}

#[test]
fn a_map_in_degrees_gives_cubic_metres_too() {
    let (_folder, at) = folder();
    let file = at("world.tif");
    test_files::write_world(&file);
    // One degree square at the equator, 100 metres above the base.
    let corners = vec![(10.0, 0.0), (11.0, 0.0), (11.0, 1.0), (10.0, 1.0)];
    let outlines = Outlines::one(vec![corners], Some(Crs::from_epsg(4326).unwrap()));
    let volume = one(&file, Some(&outlines), &Base::Level(0.0));
    // Reference: pyproj 3.7.2, Geod(ellps="WGS84").polygon_area_perimeter: 12,308,778,361 square metres.
    assert_close(volume.area, 12_308_778_361.0, 2e6);
    assert_close(volume.above, volume.area * 100.0, 1.0);
}

#[test]
fn a_base_that_cannot_be_is_refused() {
    let (_folder, at) = folder();
    let file = at("cone.tif");
    write(&file, cone);
    let error = measure(&file, None, &Base::Rim(Rim::Plane)).unwrap_err();
    assert!(error.contains("takes an outline"), "{error}");
    for level in [f64::NAN, f64::INFINITY] {
        assert!(measure(&file, None, &Base::Level(level)).is_err());
    }
    let other = Raster::open(&file).unwrap();
    let base = Base::Raster {
        raster: &other,
        band: 2,
    };
    assert!(measure(&file, None, &base).is_err());
    // An outline without any width.
    let line = all(vec![outline(
        "line",
        &[(10.0, 10.0), (50.0, 10.0), (90.0, 10.0)],
    )]);
    assert!(measure(&file, Some(&line), &Base::Rim(Rim::Plane)).is_err());

    let raster = Raster::open(&file).unwrap();
    let outlines = around_cone();
    let mut calls = 0;
    let mut stop_later = |done: f64| {
        assert!((0.0..=1.0).contains(&done));
        calls += 1;
        match done > 0.5 {
            true => ControlFlow::Break(()),
            false => ControlFlow::Continue(()),
        }
    };
    let base = Base::Rim(Rim::Plane);
    let error = raster.volumes(1, Some(&outlines), &base, &mut stop_later);
    assert!(error.unwrap_err().is_cancelled());
    assert!(calls >= 2);
}

/// Its pixels cannot be kept, since the two are brought onto an upright grid.
#[test]
fn a_rotated_surface_can_be_measured_against_another() {
    let (_folder, at) = folder();
    let (file, ground) = (at("rotated.tif"), at("ground.tif"));
    let (sin, cos) = 30_f64.to_radians().sin_cos();
    let heights: Vec<f64> = (0..200 * 200)
        .map(|it| {
            let middle = |index: usize| (index as f64 + 0.5) * PIXEL;
            let (right, down) = (middle(it % 200), middle(it / 200));
            let x = 60.0 + right * cos + down * sin;
            slope(x, 20.0 - right * sin + down * cos) + 2.0
        })
        .collect();
    test_files::write_numbers(&file, (200, 200), &heights);
    let (x, y) = (CORNER.0 + 60.0, CORNER.1 - 20.0);
    let turned = [x, PIXEL * cos, PIXEL * sin, y, PIXEL * sin, -PIXEL * cos];
    test_files::lie_at(&file, 32631, &turned);
    write(&ground, slope);
    let raster = Raster::open(&ground).unwrap();
    let base = Base::Raster {
        raster: &raster,
        band: 1,
    };
    let corners = [(110.0, 30.0), (150.0, 30.0), (150.0, 50.0), (110.0, 50.0)];
    let outlines = all_of("inside", &corners);
    let volume = one(&file, Some(&outlines), &base);
    assert_close(volume.above, 2.0 * 800.0 * GROUND, 15.0);
    assert_close(volume.below, 0.0, 1e-6);
    let alone = one(
        &file,
        Some(&outlines),
        &Base::Level(slope(130.0, 40.0) - 18.0),
    );
    assert_close(alone.above, 20.0 * 800.0 * GROUND, 150.0);
}
