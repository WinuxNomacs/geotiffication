//! Conversions that change what a file holds: its area, grid, bands or numbers.

use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use geotiffy_core::{
    Area, Compression, ConvertOptions, Crs, Cut, Fit, Layout, Numbers, Range, Raster, Resampling,
    Shape, Window, convert, convert_points, preview, transform_point,
};
use tempfile::TempDir;
use test_files::{HEIGHT, Hiding, NODATA, WIDTH, gdalwarp, value};

/// Where [`test_files::write`] puts the top left corner, and how large it makes pixels.
const WEST: f64 = 500_000.0;
const NORTH: f64 = 4_983_000.0;
const PIXEL: f64 = 10.0;

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn folder_with(write: impl Fn(&Path)) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.tif");
    write(&path);
    (folder, path)
}

fn heights() -> (TempDir, PathBuf) {
    folder_with(|path| test_files::write(path, "DEFLATE"))
}

/// A piece of a real photograph from a drone, with opacity.
fn photograph() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/aukerman/orthophoto.tif")
}

/// Converts, and checks that the result is one file and as large as was foretold.
fn export(source: &Path, options: &ConvertOptions) -> (TempDir, Raster) {
    let folder = tempfile::tempdir().unwrap();
    let result = folder.path().join("result.tif");
    let source = Raster::open(source).unwrap();
    let outlook = preview(&source, options).unwrap();
    convert(&source, &result, options, &mut go_on).unwrap();
    assert_eq!(names(folder.path()), ["result.tif"]);
    let result = Raster::open(&result).unwrap();
    let info = result.info();
    assert_eq!(
        (outlook.width, outlook.height, outlook.bands),
        (info.width, info.height, info.bands.len())
    );
    if let Some(placement) = info.placement {
        assert_close(outlook.pixel_width, placement.pixel_width, 1e-9);
        assert_close(outlook.pixel_height, placement.pixel_height, 1e-9);
    }
    (folder, result)
}

/// Why a conversion fails. It leaves nothing behind.
fn refusal(source: &Path, options: &ConvertOptions) -> String {
    let folder = tempfile::tempdir().unwrap();
    let source = Raster::open(source).unwrap();
    let result = folder.path().join("result.tif");
    let error = convert(&source, &result, options, &mut go_on).unwrap_err();
    assert!(names(folder.path()).is_empty());
    error.to_string()
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn read(raster: &Raster, band: usize) -> Vec<f64> {
    let (width, height) = (raster.info().width, raster.info().height);
    let everything = Window {
        x: 0,
        y: 0,
        width,
        height,
    };
    raster.read(band, everything, width, height).unwrap()
}

/// How opaque each pixel is drawn, from 0 to 255.
fn opacity(raster: &Raster) -> Vec<u8> {
    let picture = raster.picture(10_000).unwrap();
    picture.rgba.iter().skip(3).step_by(4).copied().collect()
}

#[track_caller]
fn assert_close(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} is not {expected}"
    );
}

fn area(west: f64, south: f64, east: f64, north: f64) -> Cut {
    let area = Area {
        west,
        south,
        east,
        north,
    };
    Cut {
        shape: Shape::Area(area),
        crs: None,
    }
}

/// The same as an outline in columns and rows of [`heights`].
fn polygon(corners: &[(f64, f64)]) -> Cut {
    let corner = |&(x, y): &(f64, f64)| (WEST + x * PIXEL, NORTH - y * PIXEL);
    Cut {
        shape: Shape::Polygons(vec![vec![corners.iter().map(corner).collect()]]),
        crs: None,
    }
}

const TRIANGLE: [(f64, f64); 3] = [(30.2, 20.1), (250.7, 60.4), (90.3, 180.9)];

#[test]
fn an_area_keeps_its_pixels_at_their_place() {
    let (_folder, path) = heights();
    for layout in [Layout::Tiles, Layout::Strips, Layout::CloudOptimized] {
        let options = ConvertOptions {
            // From the middle of column 20 to the edge after column 119, and from row 33 to the middle of row 150.
            cut: Some(area(500_205.0, 4_981_495.0, 501_200.0, 4_982_670.0)),
            layout,
            ..Default::default()
        };
        let (_result, result) = export(&path, &options);
        let info = result.info();
        assert_eq!((info.width, info.height), (100, 118), "{layout:?}");
        let placement = info.placement.unwrap();
        assert_eq!((placement.west, placement.north), (500_200.0, 4_982_670.0));
        let expected = (33..151).flat_map(|y| (20..120).map(move |x| f64::from(value(x, y))));
        assert!(read(&result, 1).into_iter().eq(expected), "{layout:?}");
        assert_eq!(info.bands[0].nodata, Some(NODATA));
    }
}

#[test]
fn a_polygon_keeps_the_same_pixels_as_gdal_does() {
    let (folder, path) = heights();
    let outline = folder.path().join("outline.geojson");
    let corners = polygon(&TRIANGLE);
    let Shape::Polygons(polygons) = &corners.shape else {
        unreachable!()
    };
    let corner = |&(x, y): &(f64, f64)| format!("[{x}, {y}]");
    let ring = polygons[0][0].iter().chain(polygons[0][0].first());
    let ring: Vec<_> = ring.map(corner).collect();
    let text = format!(
        r#"{{"type": "FeatureCollection",
            "crs": {{"type": "name", "properties": {{"name": "urn:ogc:def:crs:EPSG::32631"}}}},
            "features": [{{"type": "Feature", "properties": {{}},
                "geometry": {{"type": "Polygon", "coordinates": [[{}]]}}}}]}}"#,
        ring.join(", ")
    );
    fs::write(&outline, text).unwrap();
    let gdal = gdalwarp(&path, &["-cutline", outline.to_str().unwrap()]);
    let gdal_at = |x: usize, y: usize| gdal.bands[0][y * WIDTH + x];

    for cut in [Cut::load(&outline).unwrap(), corners] {
        let options = ConvertOptions {
            cut: Some(cut),
            ..Default::default()
        };
        let (_result, result) = export(&path, &options);
        let (width, height) = (result.info().width, result.info().height);
        assert_eq!((width, height), (221, 161));
        let expected = (20..20 + height).flat_map(|y| (30..30 + width).map(move |x| gdal_at(x, y)));
        let values = read(&result, 1);
        assert!(values.contains(&NODATA) && values.iter().any(|&value| value != NODATA));
        assert!(values.into_iter().eq(expected));
    }
}

#[test]
fn a_polygon_hides_with_a_mask_where_no_value_means_no_data() {
    let (_folder, path) = folder_with(|path| test_files::write_codes(path, WIDTH, HEIGHT));
    let options = ConvertOptions {
        cut: Some(polygon(&TRIANGLE)),
        ..Default::default()
    };
    let (_result, result) = export(&path, &options);
    assert!(result.info().has_mask);
    assert_eq!(result.info().bands[0].nodata, None);
    let shown = opacity(&result);
    let values = read(&result, 1);
    let area = shown.iter().filter(|&&opacity| opacity == 255).count() as f64;
    // Half the product of two sides of the triangle.
    assert_close(area, 16_517.2, 20.0);
    for (&value, &opacity) in values.iter().zip(&shown) {
        assert_eq!(value == 0.0, opacity == 0);
    }
}

/// Turned by 30 degrees, the raster has no side along the axes of its coordinate system.
#[test]
fn a_polygon_on_a_turned_raster_moves_no_pixel() {
    let (_folder, path) = folder_with(|path| {
        test_files::write(path, "DEFLATE");
        test_files::turn(path);
    });
    let at = |x: f64, y: f64| {
        let (sin, cos) = 30_f64.to_radians().sin_cos();
        (
            WEST + PIXEL * (x * cos + y * sin),
            NORTH + PIXEL * (x * sin - y * cos),
        )
    };
    let square = vec![
        at(40.0, 50.0),
        at(90.0, 50.0),
        at(90.0, 80.0),
        at(40.0, 80.0),
    ];
    let options = ConvertOptions {
        cut: Some(Cut {
            shape: Shape::Polygons(vec![vec![square]]),
            crs: None,
        }),
        ..Default::default()
    };
    let (_result, result) = export(&path, &options);
    assert_eq!((result.info().width, result.info().height), (50, 30));
    let expected = (50..80).flat_map(|y| (40..90).map(move |x| f64::from(value(x, y))));
    assert!(read(&result, 1).into_iter().eq(expected));
}

#[test]
fn another_coordinate_system_shows_every_value_at_its_place() {
    let (_folder, path) = heights();
    let options = ConvertOptions {
        crs: Some(Crs::from_epsg(4326).unwrap()),
        ..Default::default()
    };
    let (_result, result) = export(&path, &options);
    let info = result.info();
    assert_eq!(info.crs.as_ref().unwrap().epsg, Some(4326));
    let place = info.placement.unwrap();
    let mut compared = 0;
    let values: Vec<(usize, f64)> = (read(&result, 1).into_iter().enumerate())
        .filter(|(_, value)| *value != NODATA)
        .collect();
    let middles: Vec<(f64, f64)> = (values.iter())
        .map(|(index, _)| {
            let (x, y) = ((index % info.width) as f64, (index / info.width) as f64);
            let longitude = place.west + (x + 0.5) * place.pixel_width;
            (longitude, place.north - (y + 0.5) * place.pixel_height)
        })
        .collect();
    let utm = Crs::from_epsg(32631).unwrap();
    let converted = convert_points(&Crs::from_epsg(4326).unwrap(), &utm, &middles).unwrap();
    for ((_, value), converted) in values.into_iter().zip(converted) {
        let (east, north) = converted.unwrap();
        let (x, y) = ((east - WEST) / PIXEL - 0.5, (NORTH - north) / PIXEL - 0.5);
        if x < 0.0 || y < 0.0 || x > WIDTH as f64 - 1.0 || y > HEIGHT as f64 - 1.0 {
            // Beyond the middle of the outermost pixels there is nothing to go between.
            continue;
        }
        // GDAL finds positions to an eighth of a pixel.
        assert_close(value, (3.0 * x + 7.0 * y) * 0.25, 10.0 * 0.25 * 0.125);
        compared += 1;
    }
    // Its pixels are as wide in degrees as they are high, so there are fewer of them.
    assert!(compared > 45_000, "{compared}");
}

#[test]
fn new_grids_are_those_of_gdal() {
    let (_folder, path) = heights();
    let web = Crs::from_epsg(3857).unwrap();
    for (crs, pixel_size, resampling, like) in [
        (Some(&web), None, None, "-t_srs EPSG:3857 -r bilinear"),
        (
            Some(&web),
            Some(60.0),
            None,
            "-t_srs EPSG:3857 -tr 60 60 -r average",
        ),
        (
            Some(&web),
            None,
            Some(Resampling::Cubic),
            "-t_srs EPSG:3857 -r cubic",
        ),
        (None, Some(7.0), None, "-tr 7 7 -r bilinear"),
        (
            None,
            Some(7.0),
            Some(Resampling::Nearest),
            "-tr 7 7 -r near",
        ),
        (
            None,
            Some(35.0),
            Some(Resampling::MostCommon),
            "-tr 35 35 -r mode",
        ),
    ] {
        let options = ConvertOptions {
            crs: crs.cloned(),
            pixel_size,
            resampling,
            ..Default::default()
        };
        let (_result, result) = export(&path, &options);
        let gdal = gdalwarp(&path, &like.split(' ').collect::<Vec<_>>());
        let place = result.info().placement.unwrap();
        assert_eq!(
            (result.info().width, result.info().height),
            gdal.size,
            "{like}"
        );
        assert_close(place.west, gdal.transform[0], 1e-6);
        assert_close(place.north, gdal.transform[3], 1e-6);
        assert!(read(&result, 1) == gdal.bands[0], "{like}");
    }
}

#[test]
fn part_of_a_new_grid_has_the_pixels_of_the_whole() {
    let (_folder, path) = heights();
    let options = ConvertOptions {
        crs: Some(Crs::from_epsg(3857).unwrap()),
        ..Default::default()
    };
    let (_whole, whole) = export(&path, &options);
    let corners = [(120.0, 30.0), (200.0, 40.0), (160.0, 120.0)];
    let part = ConvertOptions {
        cut: Some(Cut {
            crs: Some(Crs::from_epsg(32631).unwrap()),
            ..polygon(&corners)
        }),
        ..options
    };
    let (_part, part) = export(&path, &part);
    let (all, some) = (whole.info(), part.info());
    let (from, to) = (all.placement.unwrap(), some.placement.unwrap());
    let left = (to.west - from.west) / from.pixel_width;
    let top = (from.north - to.north) / from.pixel_height;
    assert_close(left, left.round(), 1e-6);
    assert_close(top, top.round(), 1e-6);
    let (left, top) = (left.round() as usize, top.round() as usize);
    assert!(left > 100 && top > 20 && some.width < 90 && some.height < 100);
    let values = read(&whole, 1);
    let mut kept = 0;
    for (index, value) in read(&part, 1).into_iter().enumerate() {
        if value != NODATA {
            let (x, y) = (index % some.width, index / some.width);
            assert_eq!(value, values[(top + y) * all.width + left + x]);
            kept += 1;
        }
    }
    // Half of 80 x 90 - 40 x 10 pixels.
    assert_close(f64::from(kept), 3400.0, 60.0);
}

#[test]
fn larger_pixels_are_means_and_those_of_classes_are_not() {
    let (_folder, path) = heights();
    let options = ConvertOptions {
        pixel_size: Some(20.0),
        ..Default::default()
    };
    let (_result, result) = export(&path, &options);
    let expected = (0..HEIGHT / 2).flat_map(|y| {
        (0..WIDTH / 2).map(move |x| f64::from(value(2 * x, 2 * y)) + (3.0 + 7.0) * 0.25 / 2.0)
    });
    for (value, expected) in read(&result, 1).into_iter().zip(expected) {
        assert_close(value, expected, 1e-3);
    }

    let (_folder, path) = folder_with(|path| test_files::write_codes(path, WIDTH, HEIGHT));
    for layout in [Layout::Tiles, Layout::CloudOptimized] {
        let options = ConvertOptions {
            pixel_size: Some(40.0),
            layout,
            ..Default::default()
        };
        let source = Raster::open(&path).unwrap();
        let outlook = preview(&source, &options).unwrap();
        assert_eq!(outlook.resampling, Some(Resampling::Nearest));
        let (_result, result) = export(&path, &options);
        assert!(
            (read(&result, 1).iter()).all(|&value| [10.0, 30.0, 77.0].contains(&value)),
            "{layout:?}"
        );
    }
}

/// They can be old, or made in a way that does not suit.
#[test]
fn new_pixels_come_from_the_file_and_not_from_its_overviews() {
    let (_folder, path) = folder_with(|path| test_files::write_codes(path, 1500, 1200));
    let options = ConvertOptions {
        pixel_size: Some(80.0),
        resampling: Some(Resampling::Average),
        numbers: Some(Numbers::Float32),
        ..Default::default()
    };
    let (_result, before) = export(&path, &options);
    let overviews = (Raster::open(&path).unwrap()).build_overviews(false, &mut go_on);
    assert!(overviews.unwrap().install().unwrap().is_none());
    test_files::spoil_overviews(&path, 99.0);
    assert!(test_files::smallest_overview(&path).contains(&99.0));
    let (_result, after) = export(&path, &options);
    assert!(read(&before, 1) == read(&after, 1));
}

/// GDAL's own choice for such overviews would mix the classes.
#[test]
fn overviews_of_classes_hold_classes() {
    let (_folder, path) = folder_with(|path| test_files::write_codes(path, 1500, 1200));
    for numbers in [None, Some(Numbers::UInt16)] {
        let options = ConvertOptions {
            layout: Layout::CloudOptimized,
            numbers,
            ..Default::default()
        };
        let (folder, result) = export(&path, &options);
        assert!(result.info().bands[0].overviews > 0);
        let values = test_files::smallest_overview(&folder.path().join("result.tif"));
        assert!(
            (values.iter()).all(|value| [10.0, 30.0, 77.0].contains(value)),
            "{numbers:?}"
        );
    }
}

#[test]
fn bands_keep_what_they_mean_in_their_new_order() {
    let (_folder, path) = folder_with(test_files::write_satellite);
    for (numbers, data_type) in [(None, "UInt16"), (Some(Numbers::Float32), "Float32")] {
        let options = ConvertOptions {
            bands: vec![4, 3, 1],
            numbers,
            ..Default::default()
        };
        let (_result, result) = export(&path, &options);
        let roles: Vec<_> = (result.info().bands.iter())
            .map(|band| band.role.as_deref().unwrap())
            .collect();
        assert_eq!(roles, ["NIR", "Red", "Blue"], "{data_type}");
        for (index, number) in [4, 3, 1].into_iter().enumerate() {
            assert_eq!(result.info().bands[index].data_type, data_type);
            let expected = (0..HEIGHT).flat_map(|_| (0..WIDTH).map(|x| (1000 * number + x) as f64));
            assert!(read(&result, index + 1).into_iter().eq(expected));
        }
    }
}

#[test]
fn what_is_hidden_stays_hidden() {
    let (_folder, opaque) = folder_with(test_files::write_multispectral);
    let (_folder, both) = folder_with(|path| {
        test_files::write(path, "DEFLATE");
        test_files::make_holes(path, &[(200, 100)]);
        test_files::hide_left_half(path, false);
    });
    let (_folder, masked) = folder_with(|path| test_files::write_half_hidden(path, Hiding::Mask));
    let left_half = |index: usize, width: usize| index % width < width / 2;

    // Without its opacity band, with other numbers, on a new grid, and as a photograph.
    for options in [
        ConvertOptions {
            bands: vec![3, 1],
            ..Default::default()
        },
        ConvertOptions {
            numbers: Some(Numbers::Int16),
            ..Default::default()
        },
        ConvertOptions {
            bands: vec![1, 2, 3],
            compression: Compression::Jpeg { quality: 90 },
            ..Default::default()
        },
        ConvertOptions {
            bands: vec![1, 2, 3],
            compression: Compression::Jpeg { quality: 90 },
            layout: Layout::CloudOptimized,
            ..Default::default()
        },
        ConvertOptions {
            pixel_size: Some(2.0),
            ..Default::default()
        },
    ] {
        let (_result, result) = export(&opaque, &options);
        for (index, opacity) in opacity(&result).into_iter().enumerate() {
            let expected = if left_half(index, result.info().width) {
                0
            } else {
                255
            };
            assert_eq!(opacity, expected, "{options:?} {index}");
        }
    }
    for numbers in [None, Some(Numbers::Int32)] {
        for cut in [None, Some(area(0.0, -150.0, 300.0, 0.0))] {
            let options = ConvertOptions {
                numbers,
                cut,
                ..Default::default()
            };
            let (_result, result) = export(&masked, &options);
            let mut shown = opacity(&result).into_iter().enumerate();
            assert!(shown.all(|(index, opacity)| (opacity == 0) == left_half(index, WIDTH)));
        }
    }
    // One with a mask and a nodata value.
    for options in [
        ConvertOptions {
            numbers: Some(Numbers::Float64),
            ..Default::default()
        },
        ConvertOptions {
            pixel_size: Some(5.0),
            resampling: Some(Resampling::Nearest),
            ..Default::default()
        },
    ] {
        let (_result, result) = export(&both, &options);
        let width = result.info().width;
        let scale = width / WIDTH;
        for (index, opacity) in opacity(&result).into_iter().enumerate() {
            let (x, y) = (index % width / scale, index / width / scale);
            let is_hidden = x < WIDTH / 2 || (x, y) == (200, 100);
            assert_eq!(opacity == 0, is_hidden, "{options:?} {x} {y}");
        }
    }
}

#[test]
fn an_opacity_band_goes_along_with_its_colours() {
    let source = Raster::open(photograph()).unwrap();
    let options = ConvertOptions {
        pixel_size: Some(source.info().placement.unwrap().pixel_width * 2.0),
        ..Default::default()
    };
    let (_result, result) = export(&photograph(), &options);
    assert_eq!(result.info().opacity_band, Some(4));
    assert!(!result.info().has_mask);
    let hidden = |raster: &Raster| {
        let opacity = read(raster, 4);
        opacity.iter().filter(|&&value| value == 0.0).count() as f64 / opacity.len() as f64
    };
    assert_close(hidden(&result), hidden(&source), 0.01);
}

#[test]
fn values_that_do_not_fit_are_counted() {
    let (_folder, path) = heights();
    let options = ConvertOptions {
        numbers: Some(Numbers::UInt8),
        ..Default::default()
    };
    let all = (0..HEIGHT).flat_map(|y| (0..WIDTH).map(move |x| value(x, y)));
    let too_high = all.filter(|value| value.round() > 255.0).count();
    let highest = value(WIDTH - 1, HEIGHT - 1);
    let error = refusal(&path, &options);
    assert!(
        error.contains(&format!("{too_high} values do not fit"))
            && error.contains(&format!("to {highest}, and")),
        "{error}"
    );

    let options = ConvertOptions {
        fit: Fit::CutOff,
        ..options
    };
    let (_result, result) = export(&path, &options);
    let expected = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| f64::from(value(x, y)).round().min(255.0)));
    assert!(read(&result, 1).into_iter().eq(expected));
}

#[test]
fn stretched_values_can_be_read_back() {
    let (_folder, path) = heights();
    let highest = f64::from(value(WIDTH - 1, HEIGHT - 1));
    for (range, low, high) in [
        (None, 0.0, highest),
        (Range::new(100.0, 300.0), 100.0, 300.0),
    ] {
        let options = ConvertOptions {
            numbers: Some(Numbers::UInt8),
            fit: Fit::Stretch(range),
            ..Default::default()
        };
        let (folder, result) = export(&path, &options);
        let stored = read(&result, 1);
        assert_eq!(stored[0], 0.0);
        assert_eq!(stored[WIDTH * HEIGHT - 1], 255.0);
        let (scale, offset) = test_files::meaning(&folder.path().join("result.tif"), 1);
        for (index, stored) in stored.into_iter().enumerate() {
            let old = f64::from(value(index % WIDTH, index / WIDTH)).clamp(low, high);
            assert_close(stored * scale + offset, old, scale / 2.0 + 1e-9);
        }
    }
}

/// A file can say already that its values mean something else.
#[test]
fn a_stretch_builds_on_the_scale_of_the_file() {
    let (_folder, path) = folder_with(|path| {
        test_files::write(path, "DEFLATE");
        test_files::describe_band(path);
    });
    for (numbers, fit) in [
        (Numbers::UInt16, Fit::Stretch(None)),
        (Numbers::Float64, Fit::Refuse),
    ] {
        let options = ConvertOptions {
            numbers: Some(numbers),
            fit,
            ..Default::default()
        };
        let (folder, result) = export(&path, &options);
        assert_eq!(result.info().bands[0].name.as_deref(), Some("warmth"));
        let (scale, offset) = test_files::meaning(&folder.path().join("result.tif"), 1);
        let stored = read(&result, 1);
        let meant = f64::from(value(123, 45)) * 0.1 - 20.0;
        assert_close(stored[45 * WIDTH + 123] * scale + offset, meant, 1e-3);
    }
}

#[test]
fn missing_pixels_stay_missing_and_no_others_join_them() {
    // Where every value is tried, also the one that marks no data.
    let (_folder, path) = folder_with(|path| {
        test_files::write(path, "DEFLATE");
        test_files::make_holes(path, &[(7, 5), (299, 199)]);
    });
    let holes = [5 * WIDTH + 7, WIDTH * HEIGHT - 1];
    for (numbers, fit, has_mask) in [
        (Numbers::Int16, Fit::Refuse, false),
        (Numbers::Float64, Fit::Refuse, false),
        (Numbers::UInt16, Fit::Refuse, true),
        (Numbers::UInt8, Fit::Stretch(None), true),
    ] {
        let options = ConvertOptions {
            numbers: Some(numbers),
            fit,
            ..Default::default()
        };
        let (_result, result) = export(&path, &options);
        assert_eq!(result.info().has_mask, has_mask, "{numbers:?}");
        let hidden: Vec<_> = (opacity(&result).iter().enumerate())
            .filter(|(_, opacity)| **opacity == 0)
            .map(|(index, _)| index)
            .collect();
        assert_eq!(hidden, holes, "{numbers:?}");
    }
}

#[test]
fn a_value_that_becomes_the_nodata_value_is_moved_beside_it() {
    let (_folder, path) = folder_with(|path| test_files::write_pixel(path, 1, -9998.7_f32));
    test_files::set_nodata(&path, NODATA);
    let options = ConvertOptions {
        numbers: Some(Numbers::Int16),
        ..Default::default()
    };
    let (_result, result) = export(&path, &options);
    assert_eq!(result.info().bands[0].nodata, Some(NODATA));
    assert_eq!(read(&result, 1), [NODATA + 1.0]);
}

#[test]
fn jpeg_changes_colours_a_little_and_rounding_no_more_than_allowed() {
    let source = Raster::open(photograph()).unwrap();
    for layout in [Layout::Tiles, Layout::Strips, Layout::CloudOptimized] {
        let options = ConvertOptions {
            compression: Compression::Jpeg { quality: 90 },
            layout,
            ..Default::default()
        };
        let (_result, result) = export(&photograph(), &options);
        assert!(
            (result.info().compression.as_deref()).is_some_and(|name| name.contains("JPEG")),
            "{layout:?}"
        );
        assert!(result.info().has_mask && result.info().bands.len() == 3);
        assert!(result.info().file_size < 130_000);
        let shown = opacity(&result);
        let expected = read(&source, 4);
        let mut off = 0.0;
        for band in 1..=3 {
            let pixels = read(&source, band).into_iter().zip(read(&result, band));
            for (index, (old, new)) in pixels.enumerate() {
                assert_eq!(shown[index] == 0, expected[index] == 0.0);
                if shown[index] > 0 {
                    off += (old - new).abs();
                }
            }
        }
        let mean = off / (3.0 * shown.iter().filter(|&&opacity| opacity > 0).count() as f64);
        assert!(mean > 0.1 && mean < 3.0, "{layout:?}: {mean}");
    }

    let path = photograph().with_file_name("dsm.tif");
    let source = Raster::open(&path).unwrap();
    for layout in [Layout::Tiles, Layout::CloudOptimized] {
        let options = ConvertOptions {
            compression: Compression::Rounded { tolerance: 0.01 },
            layout,
            ..Default::default()
        };
        let (_result, result) = export(&path, &options);
        assert!(result.info().file_size * 2 < source.info().file_size);
        let about = &source.info().bands[0];
        let mut changed = 0;
        for (old, new) in read(&source, 1).into_iter().zip(read(&result, 1)) {
            if about.is_missing(old) {
                assert!(result.info().bands[0].is_missing(new));
            } else {
                assert_close(new, old, 0.01 + 1e-4);
                changed += usize::from(old != new);
            }
        }
        assert!(changed > 1000, "{changed}");
    }
}

#[test]
fn a_file_without_a_position_is_cut_by_its_pixels() {
    let (_folder, path) = folder_with(test_files::write_classes);
    let options = ConvertOptions {
        cut: Some(area(10.0, -60.0, 50.0, -20.0)),
        pixel_size: Some(0.5),
        ..Default::default()
    };
    let (_result, result) = export(&path, &options);
    let info = result.info();
    assert_eq!((info.width, info.height), (80, 80));
    assert!(info.placement.is_none() && info.bands[0].palette.is_some());
    assert_eq!(read(&result, 1)[..4], [10.0, 10.0, 90.0, 90.0]);
}

#[test]
fn shapefiles_say_where_their_polygons_lie() {
    let (folder, path) = heights();
    let corner =
        |x: f64, y: f64| transform_point(32631, 4326, WEST + x * PIXEL, NORTH - y * PIXEL).unwrap();
    let square = |x: f64, y: f64| {
        [
            corner(x, y),
            corner(x + 20.0, y),
            corner(x + 20.0, y + 20.0),
            corner(x, y + 20.0),
        ]
    };
    let shapes = folder.path().join("areas.shp");
    // The second one covers part of the first.
    test_files::write_shapefile(
        &shapes,
        &[&square(40.0, 40.0), &square(50.0, 50.0)],
        Some(4326),
    );
    let options = ConvertOptions {
        cut: Some(Cut::load(&shapes).unwrap()),
        ..Default::default()
    };
    let (_result, result) = export(&path, &options);
    let kept = read(&result, 1)
        .iter()
        .filter(|&&value| value != NODATA)
        .count();
    assert_eq!(kept, 2 * 400 - 100);

    let nowhere = folder.path().join("nowhere.shp");
    test_files::write_shapefile(&nowhere, &[&square(40.0, 40.0)], None);
    let error = Cut::load(&nowhere).unwrap_err().to_string();
    assert!(error.contains("which coordinate system"), "{error}");
}

#[test]
fn a_file_without_usable_polygons_is_an_error_that_names_it() {
    let folder = tempfile::tempdir().unwrap();
    let geometry =
        |kind: &str, corners: &str| format!(r#"{{"type": "{kind}", "coordinates": {corners}}}"#);
    let many: Vec<String> = (0..2_000_001).map(|x| format!("[{x},{}]", x % 2)).collect();
    for (text, reason) in [
        (String::new(), "neither GeoJSON nor"),
        ("not polygons at all".into(), "neither GeoJSON nor"),
        (geometry("Polygon", "[[[0, 0], [1, 0"), "polygons.geojson"),
        (geometry("Polygon", "[]"), "no polygons"),
        (geometry("Point", "[1, 2]"), "only polygons"),
        (geometry("LineString", "[[1, 2], [3, 4]]"), "only polygons"),
        (
            geometry("Polygon", &format!("[[{}]]", many.join(","))),
            "more than 2000000 corners",
        ),
    ] {
        let file = folder.path().join("polygons.geojson");
        fs::write(&file, &text).unwrap();
        let error = Cut::load(&file).unwrap_err().to_string();
        let start: String = text.chars().take(60).collect();
        assert!(
            error.contains(reason) && error.contains("polygons.geojson"),
            "{start}: {error}"
        );
    }
    let large = folder.path().join("large.geojson");
    fs::File::create(&large).unwrap().set_len(1 << 30).unwrap();
    let error = Cut::load(&large).unwrap_err().to_string();
    assert!(error.contains("too large"), "{error}");
    assert!(Cut::load(&folder.path().join("missing.shp")).is_err());
}

#[test]
fn what_cannot_be_done_is_refused_with_the_reason() {
    let (_folder, heights) = heights();
    let (_folder, unplaced) = folder_with(test_files::write_classes);
    let (_folder, complex) = folder_with(test_files::write_complex);
    let (_folder, satellite) = folder_with(test_files::write_satellite);
    let (_folder, large) = folder_with(|path| test_files::write_pixel(path, 1, 1_u64 << 60));
    let web = Crs::from_epsg(3857).unwrap();
    let nothing = ConvertOptions::default;
    let with_cut = |cut: Cut| ConvertOptions {
        cut: Some(cut),
        ..nothing()
    };
    let numbers = |numbers| ConvertOptions {
        numbers: Some(numbers),
        ..nothing()
    };
    let compressed = |compression| ConvertOptions {
        compression,
        ..nothing()
    };
    let resized = |size| ConvertOptions {
        pixel_size: Some(size),
        ..nothing()
    };
    let picked = |bands: &[usize]| ConvertOptions {
        bands: bands.to_vec(),
        ..nothing()
    };
    let reprojected = ConvertOptions {
        crs: Some(web),
        ..nothing()
    };
    let jpeg = |quality| compressed(Compression::Jpeg { quality });
    let rounded = |tolerance| compressed(Compression::Rounded { tolerance });
    let far = [(900.0, 900.0), (950.0, 900.0), (950.0, 950.0)];
    let tiny = [(50.6, 50.6), (50.8, 50.6), (50.7, 50.8)];
    for (file, options, reason) in [
        (
            &heights,
            with_cut(area(0.0, 0.0, 10.0, 10.0)),
            "outside the file",
        ),
        (&heights, with_cut(polygon(&far)), "outside the file"),
        (&heights, with_cut(polygon(&tiny)), "holds no data"),
        (&heights, with_cut(area(9.0, 0.0, 5.0, 10.0)), "is empty"),
        (
            &heights,
            with_cut(area(f64::NAN, 0.0, 5.0, 10.0)),
            "is empty",
        ),
        (&heights, resized(0.0), "more than 0"),
        (&heights, resized(f64::NAN), "more than 0"),
        (&heights, resized(0.000_1), "more than fits on the disk"),
        (&heights, resized(1e-12), "cannot convert"),
        (&heights, jpeg(90), "8 bits"),
        (&heights, rounded(0.0), "more than 0"),
        (&heights, picked(&[2]), "no band 2"),
        (&satellite, picked(&[0]), "no band 0"),
        (&satellite, picked(&[2, 2]), "named twice"),
        (&satellite, rounded(0.1), "only fractions"),
        (
            &satellite,
            ConvertOptions {
                fit: Fit::CutOff,
                compression: Compression::Jpeg { quality: 90 },
                ..numbers(Numbers::UInt8)
            },
            "one or three bands",
        ),
        (&unplaced, jpeg(0), "from 1 to 100"),
        (&unplaced, jpeg(80), "palette"),
        (&unplaced, reprojected.clone(), "no coordinate system"),
        (
            &unplaced,
            ConvertOptions {
                resampling: Some(Resampling::Cubic),
                ..resized(2.0)
            },
            "cannot be mixed",
        ),
        (&complex, numbers(Numbers::Float32), "complex numbers"),
        (&large, numbers(Numbers::Float64), "2^53"),
        (
            &heights,
            ConvertOptions {
                fit: Fit::Stretch(None),
                ..nothing()
            },
            "whole number",
        ),
    ] {
        let error = refusal(file, &options);
        assert!(error.contains(reason), "{options:?}: {error}");
    }
    // The same numbers, only stored in another way, are no problem.
    export(&complex, &nothing());
    export(&large, &nothing());
}

#[test]
fn damage_found_halfway_stops_every_kind_of_conversion() {
    let (_folder, path) = heights();
    test_files::damage_pixels(&path);
    for options in [
        ConvertOptions {
            crs: Some(Crs::from_epsg(3857).unwrap()),
            ..Default::default()
        },
        ConvertOptions {
            numbers: Some(Numbers::Float64),
            ..Default::default()
        },
        ConvertOptions {
            numbers: Some(Numbers::UInt8),
            fit: Fit::Stretch(None),
            layout: Layout::CloudOptimized,
            ..Default::default()
        },
    ] {
        let error = refusal(&path, &options);
        assert!(error.contains("sample.tif"), "{options:?}: {error}");
    }
}

#[test]
fn a_computed_result_can_be_stopped_at_any_point() {
    // Large enough for GDAL to say more than once how far it is.
    let (_folder, path) = folder_with(|path| test_files::write_codes(path, 1500, 1200));
    let layouts = [Layout::Tiles, Layout::CloudOptimized];
    let cases: Vec<(Layout, f64)> = (layouts.into_iter())
        .flat_map(|layout| [0.0, 0.2, 0.4, 0.6, 0.8, 1.0].map(|point| (layout, point)))
        .collect();
    test_files::in_parallel(&cases, |_, &(layout, point)| {
        let source = Raster::open(&path).unwrap();
        let options = ConvertOptions {
            crs: Some(Crs::from_epsg(3857).unwrap()),
            numbers: Some(Numbers::UInt16),
            fit: Fit::Stretch(None),
            layout,
            ..Default::default()
        };
        let folder = tempfile::tempdir().unwrap();
        let result = folder.path().join("result.tif");
        let mut last = 0.0;
        let error = convert(&source, &result, &options, &mut |done| {
            assert!(done >= last, "{layout:?}: from {last} back to {done}");
            last = done;
            match done >= point {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            }
        })
        .unwrap_err();
        assert!(error.is_cancelled(), "{layout:?} at {point}: {error}");
        assert!(names(folder.path()).is_empty());
    });
}
