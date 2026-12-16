//! Histograms, counted values and profiles.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use geotiffy_core::{
    Crs, Finish, MOST_COUNTED, PlacedRaster, Profile, ProfilePoint, Range, Raster, Ruler,
};
use tempfile::TempDir;
use test_files::{HEIGHT, Hiding, WIDTH, hill};

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn file(write: impl FnOnce(&Path)) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.tif");
    write(&path);
    (folder, path)
}

fn aukerman(name: &str) -> Raster {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/aukerman");
    Raster::open(folder.join(name)).unwrap()
}

/// Reference: numpy 2.5.5, `histogram`, on the pixels rasterio 1.5.2 read where there is data and opacity is not 0.
#[test]
fn histograms_of_a_real_survey_match_numpy() {
    for (name, expected) in HISTOGRAMS {
        let raster = aukerman(name);
        let values = raster.statistics(1, &mut go_on).unwrap().values.unwrap();
        let range = Range::new(values.lowest, values.highest).unwrap();
        let found = raster.histogram(1, range, 10, &mut go_on).unwrap();
        assert_eq!(found.counts, expected, "{name}");
        assert_eq!(found.edge(0), values.lowest);
        assert_eq!(found.edge(10), values.highest);
        assert!(!found.is_estimate);
    }
}

const HISTOGRAMS: [(&str, [u64; 10]); 2] = [
    (
        "dsm.tif",
        [
            109_526, 8_894, 10_242, 13_066, 16_437, 13_736, 19_008, 34_358, 18_817, 2_265,
        ],
    ),
    (
        "orthophoto.tif",
        [
            699, 2_730, 7_065, 21_738, 63_715, 61_874, 34_510, 29_752, 19_971, 4_275,
        ],
    ),
];

#[test]
fn a_chart_of_whole_numbers_has_a_step_for_each_of_them() {
    let raster = aukerman("orthophoto.tif");
    let found = raster.quick_histogram(1, &Finish::default()).unwrap();
    let found = found.unwrap();
    // 4 to 255, of which 118 is the most frequent.
    assert_eq!(found.counts.len(), 252);
    assert_eq!((found.edge(0), found.edge(252)), (3.5, 255.5));
    assert_eq!(found.counts[118 - 4], 3_265);
    assert_eq!(found.counts.iter().sum::<u64>(), 246_329);

    // 60000 values in 256 steps of as many whole numbers each, so none stands out.
    let (_folder, path) = file(|path| {
        let values = (0..=255).flat_map(|high: u8| (0..=255).map(move |low: u8| (low, high)));
        let values: Vec<u16> = values
            .map(|(low, high)| u16::from_le_bytes([low, high]))
            .collect();
        test_files::write_numbers(path, (256, 256), &values);
    });
    let raster = Raster::open(&path).unwrap();
    let found = raster.quick_histogram(1, &Finish::default()).unwrap();
    assert_eq!(found.unwrap().counts, [256; 256]);
}

#[test]
fn a_chart_leaves_out_what_the_style_hides() {
    let (_folder, path) = file(|path| test_files::write_codes(path, WIDTH, HEIGHT));
    let raster = Raster::open(&path).unwrap();
    let finish = Finish {
        hidden: vec![Range::new(20.0, 100.0).unwrap()],
        ..Finish::default()
    };
    let found = raster.quick_histogram(1, &finish).unwrap().unwrap();
    assert_eq!(found.counts, [(WIDTH / 2 + 1) as u64 * HEIGHT as u64 - 1]);
    assert_eq!((found.edge(0), found.edge(1)), (9.5, 10.5));
}

#[test]
fn a_chart_of_a_large_raster_says_that_it_is_an_estimate() {
    let (_folder, path) = file(|path| test_files::write_codes(path, 3_000, 3_000));
    let raster = Raster::open(&path).unwrap();
    let found = raster.quick_histogram(1, &Finish::default()).unwrap();
    assert!(found.unwrap().is_estimate);
}

#[test]
fn without_data_there_is_nothing_to_count() {
    let (_folder, path) = file(test_files::write_nothing);
    let raster = Raster::open(&path).unwrap();
    let chart = raster.quick_histogram(1, &Finish::default()).unwrap();
    assert_eq!(chart, None);
    let counted = raster.count_values(1, &mut go_on).unwrap();
    assert_eq!(counted.values, []);
}

/// Reference: pyproj 3.8.0 with PROJ 9.8.1, the sum of `polygon_area_perimeter` over the outlines of all pixels.
#[test]
fn counted_values_cover_as_much_as_they_do_on_the_earth() {
    let (_folder, path) = file(|path| test_files::write_codes(path, WIDTH, HEIGHT));
    for (epsg, transform, areas) in AREAS {
        test_files::lie_at(&path, epsg, &transform);
        let raster = Raster::open(&path).unwrap();
        let found = raster.count_values(1, &mut go_on).unwrap();
        assert!(found.in_metres);
        let pixels = [(10.0, 151 * 200 - 1), (30.0, 149 * 200), (77.0, 1)];
        assert_eq!(found.values.len(), 3);
        for ((found, (value, pixels)), area) in found.values.iter().zip(pixels).zip(areas) {
            assert_eq!((found.value, found.pixels), (value, pixels));
            let off = (found.area / area - 1.0).abs();
            assert!(off < 1e-4, "EPSG:{epsg}, {value}: {} {area}", found.area);
        }
    }
}

const AREAS: [(u32, [f64; 6], [f64; 3]); 4] = [
    (
        4326,
        [-30.0, 0.2, 0.0, 80.0, 0.0, -0.3],
        [
            13_777_981_138_271.79,
            13_595_621_430_849.99,
            131_855_408.405_845_64,
        ],
    ),
    (
        3857,
        [1e6, 2_000.0, 0.0, 9e6, 0.0, -5_000.0],
        [
            73_908_203_588.160_28,
            72_931_387_972.216_4,
            2_129_189.052_324_056_6,
        ],
    ),
    // Around the north pole, with a raster that is turned.
    (
        3413,
        [-1.5e6, 9_000.0, 3_000.0, 1.2e6, 2_500.0, -8_000.0],
        [
            2_518_901_937_069.745_6,
            2_454_169_410_459.385_3,
            80_635_221.178_646_09,
        ],
    ),
    // Pixels of 5 centimetres.
    (
        27700,
        [4e5, 0.05, 0.0, 3e5, 0.0, -0.05],
        [
            75.557_742_010_328_1,
            74.559_446_073_660_77,
            0.002_501_994_896_558_852,
        ],
    ),
];

#[test]
fn without_a_coordinate_system_areas_are_in_pixels() {
    let (_folder, path) = file(|path| test_files::write_half_hidden(path, Hiding::Mask));
    let raster = Raster::open(&path).unwrap();
    let found = raster.count_values(1, &mut go_on).unwrap();
    assert!(!found.in_metres);
    let found: Vec<_> = (found.values.iter())
        .map(|it| (it.value, it.pixels, it.area))
        .collect();
    // The left half is hidden.
    let others = WIDTH / 2 - 1;
    assert_eq!(
        found,
        [
            (100.0, 200, 200.0),
            (200.0, (others * HEIGHT) as u64, (others * HEIGHT) as f64)
        ]
    );
}

#[test]
fn too_many_different_values_are_an_error_and_not_a_full_memory() {
    let side = 400;
    let values: Vec<u32> = (0..(side * side) as u32).collect();
    assert!(values.len() > MOST_COUNTED);
    let (_folder, path) = file(|path| test_files::write_numbers(path, (side, side), &values));
    let raster = Raster::open(&path).unwrap();
    let error = raster.count_values(1, &mut go_on).unwrap_err();
    assert!(error.to_string().contains("more than 100000"), "{error}");
}

#[test]
fn whole_numbers_that_would_look_the_same_are_not_counted() {
    let large = [1_i64 << 53, (1 << 53) + 1];
    let (_folder, path) = file(|path| test_files::write_numbers(path, (2, 1), &large));
    let raster = Raster::open(&path).unwrap();
    let error = raster.count_values(1, &mut go_on).unwrap_err().to_string();
    assert!(error.contains("2^53"), "{error}");
}

#[test]
fn counting_can_be_stopped_and_refuses_what_is_not_a_band_of_numbers() {
    let (_folder, path) = file(|path| test_files::write(path, "DEFLATE"));
    let raster = Raster::open(&path).unwrap();
    let range = Range::new(0.0, 1.0).unwrap();
    let stop = &mut |_| ControlFlow::Break(());
    assert!(raster.count_values(1, stop).unwrap_err().is_cancelled());
    let stopped = raster.histogram(1, range, 4, stop);
    assert!(stopped.unwrap_err().is_cancelled());
    for band in [0, 2, usize::MAX] {
        assert!(raster.count_values(band, &mut go_on).is_err());
        assert!(raster.histogram(band, range, 4, &mut go_on).is_err());
        assert!(raster.quick_histogram(band, &Finish::default()).is_err());
    }
    for steps in [0, usize::MAX] {
        assert!(raster.histogram(1, range, steps, &mut go_on).is_err());
    }
    let (_folder, path) = file(test_files::write_complex);
    let raster = Raster::open(&path).unwrap();
    assert!(raster.count_values(1, &mut go_on).is_err());
    assert!(raster.quick_histogram(1, &Finish::default()).is_err());
}

fn placed(path: &Path, map: u32) -> (PlacedRaster, Ruler) {
    let map = Crs::from_epsg(map).unwrap();
    let placed = PlacedRaster::new(Raster::open(path).unwrap(), Some(&map)).unwrap();
    (placed, Ruler::new(Some(&map)).unwrap())
}

fn profile(placed: &PlacedRaster, line: &[(f64, f64)], ruler: &Ruler) -> Profile {
    Profile::along(line, ruler, placed.shorter_side()).unwrap()
}

/// The corner of the hills, and the size of their pixels.
const CORNER: (f64, f64) = (500_000.0, 4_983_000.0);

#[test]
fn a_profile_holds_each_pixel_that_the_line_crosses() {
    let (_folder, path) = file(|path| test_files::write_hills(path, 32631, CORNER, (10.0, -10.0)));
    test_files::make_holes(&path, &[(40, 7), (41, 7)]);
    let (placed, ruler) = placed(&path, 32631);
    // From left of the raster along the middle of row 7, then down along column 99.
    let line = [
        (499_965.0, 4_982_925.0),
        (500_995.0, 4_982_925.0),
        (500_995.0, 4_982_725.0),
    ];
    let found = profile(&placed, &line, &ruler);
    assert!(found.in_metres);
    let values = placed.values_along(&found, 1).unwrap().values;
    let mut expected = vec![None; 4];
    let height = |x: usize, y: usize| Some(f64::from(hill(x, y)));
    expected.extend((0..=99).map(|x| height(x, 7).filter(|_| x != 40 && x != 41)));
    expected.extend((8..=27).map(|y| height(99, y)));
    assert_eq!(values, expected);
    let places: Vec<_> = found.points.iter().map(|point| point.place).collect();
    assert_eq!(
        (places[0], places[103], places[123]),
        (line[0], line[1], line[2])
    );
}

#[test]
fn a_profile_passes_over_no_pixel_that_is_not_square() {
    let (_folder, path) = file(|path| test_files::write_hills(path, 32631, CORNER, (10.0, -40.0)));
    let (placed, ruler) = placed(&path, 32631);
    let line = [(500_005.0, 4_982_980.0), (500_305.0, 4_982_980.0)];
    let found = profile(&placed, &line, &ruler);
    let values = placed.values_along(&found, 1).unwrap().values;
    let expected: Vec<_> = (0..=30).map(|x| Some(f64::from(hill(x, 0)))).collect();
    assert_eq!(values, expected);
}

/// Reference: pyproj 3.8.0, `Geod.inv` over 20000 pieces of each side, at its middle and at its end.
#[test]
fn distances_along_a_profile_are_those_on_the_earth() {
    let (_folder, path) = file(test_files::write_world);
    for (map, line, expected) in DISTANCES {
        let (placed, ruler) = placed(&path, map);
        let found = profile(&placed, line, &ruler);
        assert!(found.in_metres);
        let middles = (line.windows(2))
            .map(|side| ((side[0].0 + side[1].0) / 2.0, (side[0].1 + side[1].1) / 2.0));
        let ends = line.iter().copied().skip(1);
        for ((middle, end), expected) in middles.zip(ends).zip(expected) {
            for (place, expected) in [(middle, expected.0), (end, expected.1)] {
                let away = |point: &&ProfilePoint| {
                    (point.place.0 - place.0).hypot(point.place.1 - place.1)
                };
                let point = (found.points.iter())
                    .min_by(|one, other| away(one).total_cmp(&away(other)))
                    .unwrap();
                // Half a pixel away at most, and the bend between two of the places that are measured.
                let tolerance = away(&point) * per_unit(map) + expected * 1e-4;
                let off = (point.distance - expected).abs();
                assert!(
                    off <= tolerance,
                    "EPSG:{map}: {} {expected}",
                    point.distance
                );
            }
        }
    }
}

/// At most this many metres for each unit of the map.
fn per_unit(map: u32) -> f64 {
    if map == 4326 { 112_000.0 } else { 1.0 }
}

type Distances = (u32, &'static [(f64, f64)], &'static [(f64, f64)]);

const DISTANCES: [Distances; 2] = [
    (
        3857,
        &[(0.0, 5e6), (2e6, 9e6), (5e6, 9e6)],
        &[
            (1_514_280.076_770_365_5, 2_697_228.933_538_346),
            (3_389_629.861_118_874_5, 4_082_030.788_699_246_5),
        ],
    ),
    (
        4326,
        &[(-120.0, 10.0), (100.0, 60.0)],
        &[(11_566_470.259_058_462, 20_253_346.796_458_244)],
    ),
];

#[test]
fn a_profile_on_a_map_in_another_system_shows_what_a_click_there_does() {
    let (_folder, path) = file(|path| test_files::write_hills(path, 32631, CORNER, (10.0, -10.0)));
    test_files::describe_band(&path);
    let (placed, ruler) = placed(&path, 3857);
    let extent = placed.extent();
    let line = [
        (extent.west - 50.0, extent.south + 100.0),
        (extent.east + 50.0, extent.north - 100.0),
    ];
    let found = profile(&placed, &line, &ruler);
    assert!(found.points.len() > 300);
    let mut inside = 0;
    let values = placed.values_along(&found, 1).unwrap();
    for (point, value) in found.points.iter().zip(values.values) {
        let clicked = placed.identify(point.place).unwrap();
        let clicked = clicked.map(|pixel| pixel.bands[0].converted.unwrap());
        assert_eq!(value, clicked, "{:?}", point.place);
        inside += usize::from(clicked.is_some());
    }
    assert!((250..found.points.len()).contains(&inside), "{inside}");
}

#[test]
fn a_line_that_is_none_is_an_error() {
    let (_folder, path) = file(|path| test_files::write(path, "DEFLATE"));
    let (placed, ruler) = placed(&path, 32631);
    let place = CORNER;
    for line in [
        &[][..],
        &[place],
        &[place, place],
        &[place, (f64::NAN, 0.0)],
        &[place, (1e300, 1e300)],
    ] {
        assert!(Profile::along(line, &ruler, 10.0).is_err(), "{line:?}");
    }
    let line = [place, (CORNER.0 + 100.0, CORNER.1)];
    for step in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(Profile::along(&line, &ruler, step).is_err());
    }
    let found = profile(&placed, &line, &ruler);
    assert!(placed.values_along(&found, 2).is_err());
}

/// A line around the earth over pixels of a tenth of a metre would take billions of places.
#[test]
fn a_long_line_is_looked_at_in_fewer_places() {
    let (_folder, path) = file(|path| test_files::write_hills(path, 3857, (0.0, 0.0), (0.1, -0.1)));
    let (placed, ruler) = placed(&path, 3857);
    let line = [(-1e7, 0.0), (1e7, -5.0)];
    let found = profile(&placed, &line, &ruler);
    assert!((99_000..=100_002).contains(&found.points.len()));
}

#[test]
fn numbers_are_written_as_they_were_meant() {
    let (_folder, path) =
        file(|path| test_files::write_numbers(path, (3, 1), &[0.1_f32, 0.1, 7.25]));
    let raster = Raster::open(&path).unwrap();
    let counted = raster.count_values(1, &mut go_on).unwrap();
    let expected = "value,pixels,square units\n0.1,2,2\n7.25,1,1\n";
    assert_eq!(counted.table().csv(), expected);

    let placed = PlacedRaster::new(raster, None).unwrap();
    let line = [(0.5, -0.5), (3.5, -0.5)];
    let found = profile(&placed, &line, &Ruler::new(None).unwrap());
    assert!(!found.in_metres);
    let values = placed.values_along(&found, 1).unwrap().values;
    let expected =
        "distance,x,y,a b\n0,0.5,-0.5,0.1\n1,1.5,-0.5,0.1\n2,2.5,-0.5,7.25\n3,3.5,-0.5,\n";
    assert_eq!(found.table(&[("a b", &values)]).csv(), expected);

    let range = Range::new(0.0, 8.0).unwrap();
    let histogram = placed.raster().histogram(1, range, 2, &mut go_on).unwrap();
    assert_eq!(histogram.table().csv(), "from,to,pixels\n0,4,2\n4,8,1\n");
}

#[test]
fn counts_can_be_in_what_the_values_stand_for() {
    let (_folder, path) =
        file(|path| test_files::write_numbers(path, (4, 1), &[10_u8, 10, 12, 13]));
    let raster = Raster::open(&path).unwrap();
    let chart = raster
        .quick_histogram(1, &Finish::default())
        .unwrap()
        .unwrap();
    let counted = raster.count_values(1, &mut go_on).unwrap();
    let edges = |scale, offset| {
        let chart = chart.clone().converted((scale, offset));
        (chart.edge(0), chart.edge(4), chart.counts)
    };
    assert_eq!(edges(2.0, 1.0), (20.0, 28.0, vec![2, 0, 1, 1]));
    assert_eq!(edges(-2.0, 0.0), (-27.0, -19.0, vec![1, 1, 0, 2]));
    let values = |scale, offset| {
        let counted = counted.clone().converted((scale, offset)).values;
        counted
            .iter()
            .map(|it| (it.value, it.pixels))
            .collect::<Vec<_>>()
    };
    assert_eq!(values(2.0, 1.0), [(21.0, 2), (25.0, 1), (27.0, 1)]);
    assert_eq!(values(-2.0, 0.0), [(-26.0, 1), (-24.0, 1), (-20.0, 2)]);
    for nonsense in [(0.0, 1.0), (f64::NAN, 0.0), (f64::INFINITY, 0.0)] {
        assert_eq!(chart.clone().converted(nonsense), chart);
        assert_eq!(counted.clone().converted(nonsense), counted);
    }
}

#[test]
fn a_table_never_replaces_the_raster_or_a_file_without_being_told() {
    let (folder, path) = file(|path| test_files::write_numbers(path, (2, 1), &[1_u8, 2]));
    let raster = Raster::open(&path).unwrap();
    let table = raster.count_values(1, &mut go_on).unwrap().table();
    let error = table.save(&path, &[&path], true).unwrap_err();
    assert!(error.to_string().contains("the file being read"), "{error}");
    let result = folder.path().join("values.csv");
    table.save(&result, &[&path], false).unwrap();
    assert!(table.save(&result, &[&path], false).is_err());
    table.save(&result, &[&path], true).unwrap();
    let written = std::fs::read_to_string(&result).unwrap();
    assert_eq!(written, format!("\u{feff}{}", table.csv()));
}
