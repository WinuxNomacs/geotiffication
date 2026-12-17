use std::path::{Path, PathBuf};

use geotiffy_core::{Area, Crs, Drawn, Number, PlacedRaster, Raster, Ruler, draw_map};
use tempfile::TempDir;
use test_files::{HEIGHT, Hiding, WIDTH, value};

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

/// Reference values from pyproj 3.7.2 with PROJ 9.5.1: `line_length` and `polygon_area_perimeter` of the ellipsoid of each
/// system, and `always_xy=True`.
#[test]
fn lengths_and_areas_are_those_on_the_ellipsoid() {
    type Case = (u32, [(f64, f64); 4], f64, f64, (f64, f64));
    let cases: [Case; 4] = [
        (
            32631,
            [
                (500_000.0, 4_980_000.0),
                (501_000.0, 4_980_000.0),
                (501_000.0, 4_982_000.0),
                (500_500.0, 4_981_500.0),
            ],
            3_708.590_183,
            1_251_000.600,
            (3.0, 44.973_440_650_2),
        ),
        // Mercator's projection shows this place almost twice as long as it is.
        (
            3857,
            [
                (1_000_000.0, 8_000_000.0),
                (1_001_000.0, 8_000_000.0),
                (1_001_000.0, 8_002_000.0),
                (1_000_500.0, 8_001_500.0),
            ],
            1_958.126_091,
            348_942.900,
            (8.983_152_841_2, 58.155_242_094_7),
        ),
        (
            4326,
            [(3.0, 45.0), (4.0, 45.0), (4.0, 46.0), (3.5, 45.5)],
            257_825.866_842,
            4_357_563_644.887,
            (3.0, 45.0),
        ),
        // Another ellipsoid than that of WGS 84.
        (
            27700,
            [
                (400_000.0, 300_000.0),
                (410_000.0, 300_000.0),
                (410_000.0, 320_000.0),
                (405_000.0, 315_000.0),
            ],
            37_085.821_256,
            125_099_741.725,
            (-2.001_433_1, 52.597_792_4),
        ),
    ];
    for (epsg, places, length, area, first) in cases {
        let ruler = Ruler::new(Some(&Crs::from_epsg(epsg).unwrap())).unwrap();
        let measured = ruler.length(&places).unwrap();
        assert!(measured.in_metres);
        assert!(
            (measured.value - length).abs() < 1e-5 * length.sqrt(),
            "EPSG:{epsg}: {measured:?}"
        );
        let measured = ruler.area(&places).unwrap();
        assert!(
            (measured.value - area).abs() < 1e-8 * area,
            "EPSG:{epsg}: {measured:?}"
        );
        let (x, y) = ruler.longitude_latitude(places[0]).unwrap();
        // Systems on another ellipsoid are tied to WGS 84 with an accuracy of some metres.
        let tolerance = if epsg == 27700 { 5e-5 } else { 1e-9 };
        assert!(
            (x - first.0).abs() < tolerance && (y - first.1).abs() < tolerance,
            "EPSG:{epsg}: {x}, {y}"
        );
    }
}

#[test]
fn a_place_that_is_not_on_the_earth_has_no_length_and_no_longitude() {
    let ruler = Ruler::new(Some(&Crs::from_epsg(32631).unwrap())).unwrap();
    let nowhere = (1e30, 1e30);
    assert_eq!(ruler.longitude_latitude(nowhere), None);
    assert_eq!(ruler.length(&[(500_000.0, 0.0), nowhere]), None);
    assert_eq!(
        ruler.area(&[(500_000.0, 0.0), (500_001.0, 0.0), nowhere]),
        None
    );
    let degrees = Ruler::new(Some(&Crs::from_epsg(4326).unwrap())).unwrap();
    assert_eq!(degrees.longitude_latitude((3.0, 91.0)), None);
    assert_eq!(degrees.longitude_latitude((181.0, 0.0)), None);
}

#[test]
fn a_place_is_taken_back_to_the_pixel_that_is_shown_there() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let at = |raster: &PlacedRaster, place| {
        let pixel = raster.identify(place).unwrap()?;
        assert!(!pixel.is_hidden && !pixel.bands[0].is_missing);
        Some((pixel.column, pixel.row, pixel.bands[0].value))
    };
    let own = placed(&path, None);
    let expected = |x, y| Some((x, y, Number::Real(value(x, y).into())));
    assert_eq!(at(&own, (500_000.0, 4_983_000.0)), expected(0, 0));
    assert_eq!(at(&own, (501_239.9, 4_982_000.1)), expected(123, 99));
    for beside in [
        (499_999.9, 4_982_000.0),
        (501_000.0, 4_983_000.1),
        (503_000.0, 4_982_000.0),
        (f64::NAN, 0.0),
    ] {
        assert_eq!(at(&own, beside), None);
    }
    // The middle of pixel 123, 99 in longitude and latitude.
    let (x, y) = geotiffy_core::transform_point(32631, 4326, 501_235.0, 4_982_005.0).unwrap();
    assert_eq!(at(&placed(&path, Some(4326)), (x, y)), expected(123, 99));
}

#[test]
fn numbers_are_shown_as_they_were_written() {
    let shown = |write: &dyn Fn(&Path)| {
        let (_folder, path) = file(write);
        let pixel = placed(&path, None).identify((0.5, -0.5)).unwrap().unwrap();
        pixel
            .bands
            .iter()
            .map(|band| band.value.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        shown(&|path| test_files::write_pixel(path, 3, 200_u8)),
        ["200"; 3]
    );
    assert_eq!(
        shown(&|path| test_files::write_pixel(path, 1, -7_i16)),
        ["-7"]
    );
    assert_eq!(
        shown(&|path| test_files::write_pixel(path, 1, 0.1_f32)),
        ["0.1"]
    );
    assert_eq!(
        shown(&|path| test_files::write_pixel(path, 1, 0.1_f64)),
        ["0.1"]
    );
    // Larger than the numbers that 64-bit floating point holds exactly.
    assert_eq!(
        shown(&|path| test_files::write_pixel(path, 1, i64::MIN + 1)),
        ["-9223372036854775807"]
    );
    assert_eq!(
        shown(&|path| test_files::write_pixel(path, 1, u64::MAX)),
        ["18446744073709551615"]
    );
}

#[test]
fn a_value_is_explained_as_far_as_the_file_does() {
    let (_folder, path) = file(|path| test_files::write_pixel(path, 2, 215_i16));
    test_files::describe_band(&path);
    let pixel = placed(&path, None).identify((0.5, -0.5)).unwrap().unwrap();
    let [first, second] = &pixel.bands[..] else {
        panic!("{pixel:?}");
    };
    assert_eq!(first.value, Number::Integer(215));
    assert!((first.converted.unwrap() - 1.5).abs() < 1e-12);
    assert_eq!(first.name.as_deref(), Some("warmth"));
    assert_eq!((second.converted, &second.name), (None, &None));
}

#[test]
fn hidden_pixels_and_those_without_data_are_told_apart() {
    for hiding in [Hiding::Mask, Hiding::Opacity] {
        let (_folder, path) = file(|path| test_files::write_half_hidden(path, hiding));
        let raster = placed(&path, None);
        let pixel = |x: f64| raster.identify((x, -5.5)).unwrap().unwrap();
        assert!(pixel(0.5).is_hidden && !pixel(WIDTH as f64 - 1.5).is_hidden);
        assert_eq!(pixel(0.5).bands[0].value, Number::Integer(60000));
    }
    let (_folder, path) = file(|path| test_files::write_pixel(path, 1, f32::NAN));
    let pixel = placed(&path, None).identify((0.5, -0.5)).unwrap().unwrap();
    assert!(pixel.bands[0].is_missing && !pixel.is_hidden);
}

#[test]
fn a_damaged_pixel_is_an_error_and_the_others_can_be_read() {
    let (_folder, path) = file(|path| test_files::write(path, "DEFLATE"));
    test_files::damage_pixels(&path);
    let raster = placed(&path, None);
    let outcomes: Vec<_> = (0..6)
        .map(|block| {
            let (x, y) = (block % 3 * 128 + 5, block / 3 * 128 + 5);
            raster
                .identify((500_005.0 + 10.0 * x as f64, 4_982_995.0 - 10.0 * y as f64))
                .is_ok()
        })
        .collect();
    assert_eq!(outcomes.iter().filter(|is_ok| !**is_ok).count(), 1);
}

/// A picture of more than 4 million pixels is drawn in strips.
#[test]
fn a_large_picture_of_the_map_has_no_seams() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let raster = placed(&path, None);
    let style = raster.raster().first_style().unwrap();
    let area = raster.extent();
    let layers = [Drawn::Raster {
        raster: &raster,
        style: &style,
        opacity: 1.0,
    }];
    let (width, height) = (WIDTH * 10, HEIGHT * 10);
    let picture = draw_map(&layers, area, width, height).unwrap().picture;
    assert!(picture == raster.draw(&style, area, width, height).unwrap().picture);
}

#[test]
fn a_picture_of_the_map_holds_its_layers_and_is_see_through_elsewhere() {
    let (_folder, path) = file(test_files::write_world);
    let (_other, hills) = file(|path| test_files::write(path, "ZSTD"));
    let (world, hills) = (placed(&path, Some(32631)), placed(&hills, None));
    let styles = [
        world.raster().first_style().unwrap(),
        hills.raster().first_style().unwrap(),
    ];
    let extent = hills.extent();
    let area = Area {
        west: extent.west - extent.width(),
        ..extent
    };
    let draw = |layers: &[Drawn]| draw_map(layers, area, 2 * WIDTH, HEIGHT).unwrap().picture;
    let below = Drawn::Raster {
        raster: &world,
        style: &styles[0],
        opacity: 1.0,
    };
    let above = |opacity| Drawn::Raster {
        raster: &hills,
        style: &styles[1],
        opacity,
    };
    let pixel = |picture: &geotiffy_core::Picture, x: usize| {
        let start = (10 * picture.width + x) * 4;
        <[u8; 4]>::try_from(&picture.rgba[start..start + 4]).unwrap()
    };

    let alone = draw(&[above(1.0)]);
    assert_eq!(pixel(&alone, 5), [0; 4]);
    let hill = pixel(&alone, WIDTH + 200);
    assert_eq!(hill[3], 255);
    let both = draw(&[below, above(0.5)]);
    assert_eq!(pixel(&both, 5), [128, 128, 128, 255]);
    let mixed = (f32::from(hill[0]) / 2.0 + 64.0).round() as u8;
    assert!(pixel(&both, WIDTH + 200)[0].abs_diff(mixed) <= 1);
    assert!(draw_map(&[], area, 0, 10).is_err());
    assert!(draw_map(&[], area, usize::MAX, 2).is_err());
    assert!(draw_map(&[], area, 1_000_000, 1_000_000).is_err());
}

/// The parts meet in the middle of a pixel and between two, and the picture is drawn in strips.
#[test]
fn parts_side_by_side_make_up_the_whole_layer() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let raster = placed(&path, None);
    let style = raster.raster().first_style().unwrap();
    let area = raster.extent();
    let layer = Drawn::Raster {
        raster: &raster,
        style: &style,
        opacity: 0.5,
    };
    let (width, height) = (WIDTH * 10, HEIGHT * 10);
    let draw = |layers: &[Drawn]| draw_map(layers, area, width, height).unwrap().picture;
    let whole = draw(&[layer]);
    for (column, row) in [(700.0, 1300.0), (700.5, 1300.5)] {
        let x = area.west + area.width() * column / width as f64;
        let y = area.north - area.height() * row / height as f64;
        let part = |within| Drawn::Part { of: &layer, within };
        let parts = [
            part(Area { east: x, ..area }),
            part(Area {
                west: x,
                south: y,
                ..area
            }),
            part(Area {
                west: x,
                north: y,
                ..area
            }),
        ];
        assert!(draw(&parts) == whole, "{column}");
        let left = draw(&parts[..1]);
        for (index, pixel) in left.rgba.as_chunks::<4>().0.iter().enumerate() {
            let is_left = index % width < 700;
            assert_eq!(pixel[3] > 0, is_left, "{index}");
        }
    }
}

#[test]
fn a_saved_picture_reads_back_and_replaces_nothing_unasked() {
    let (folder, path) = file(|path| test_files::write_half_hidden(path, Hiding::Opacity));
    let picture = Raster::open(&path).unwrap().picture(300).unwrap();
    let result = folder.path().join("map.png");
    picture.save_png(&result, &[&path], false).unwrap();
    let decoder = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(&result).unwrap(),
    ));
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(
        (info.width as usize, info.height as usize),
        (picture.width, picture.height)
    );
    assert!(pixels == picture.rgba);

    let before = std::fs::read(&path).unwrap();
    assert!(
        picture
            .save_png(&result, &[], false)
            .unwrap_err()
            .to_string()
            .contains("exists already")
    );
    picture.save_png(&result, &[], true).unwrap();
    assert!(picture.save_png(&path, &[&path], true).is_err());
    let error = picture.save_png(&result, &[&result], true).unwrap_err();
    assert!(error.to_string().contains("being read"), "{error}");
    let error = picture.save_png(&path, &[], true).unwrap_err();
    assert!(error.to_string().contains("must end in .png"), "{error}");
    assert!(
        picture
            .save_png(&folder.path().join("no/map.png"), &[], false)
            .is_err()
    );
    assert!(std::fs::read(&path).unwrap() == before);
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
}
