//! Lines of equal height.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use geotiffy_core::{
    Area, Contours, ConvertOptions, Crs, Cut, Levels, Raster, Resampling, Shape, convert_points,
    preview_contours, write_contours,
};
use tempfile::TempDir;
use test_files::{HEIGHT, Line, WIDTH};

const CORNER: (f64, f64) = (500_000.0, 4_983_000.0);
const PIXEL: f64 = 10.0;

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn every(interval: f64, base: f64) -> Levels {
    Levels::Every { interval, base }
}

fn folder() -> (TempDir, impl Fn(&str) -> PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_owned();
    (folder, move |name: &str| path.join(name))
}

fn write_hills(path: &Path) {
    test_files::write_hills(path, 32631, CORNER, (PIXEL, -PIXEL));
}

/// The names of what the result consists of, in a folder of its own.
fn attempt(
    file: &Path,
    levels: &Levels,
    name: &str,
    options: &ConvertOptions,
) -> Result<(TempDir, Contours, Vec<String>), String> {
    let folder = tempfile::tempdir().unwrap();
    let source = Raster::open(file).unwrap();
    let result = folder.path().join(name);
    let outcome = write_contours(&source, 1, levels, &result, options, &mut go_on);
    let mut names: Vec<_> = fs::read_dir(folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    match outcome {
        Ok(contours) => Ok((folder, contours, names)),
        Err(error) => {
            assert!(names.is_empty(), "{names:?}");
            Err(error.to_string())
        }
    }
}

fn convert(from: u32, to: u32, points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let [from, to] = [from, to].map(|code| Crs::from_epsg(code).unwrap());
    let points = convert_points(&from, &to, points).unwrap();
    points.into_iter().map(Option::unwrap).collect()
}

/// Where the lines lie, in pixels from the top left corner of [`write_hills`].
fn draw(file: &Path, levels: &Levels) -> Vec<Line> {
    let (folder, contours, _) =
        attempt(file, levels, "lines.shp", &ConvertOptions::default()).unwrap();
    let (lines, _) = test_files::read_lines(&folder.path().join("lines.shp"));
    assert_eq!(lines.len(), contours.lines);
    lines.into_iter().map(in_pixels).collect()
}

fn in_pixels(mut line: Line) -> Line {
    for point in &mut line.points {
        point.0 = (point.0 - CORNER.0) / PIXEL;
        point.1 = (CORNER.1 - point.1) / PIXEL;
    }
    line
}

/// Points and their heights, by the pixel that they lie in.
type Places = HashMap<(i64, i64), Vec<(f64, f64, f64)>>;

fn is_ring(line: &Line) -> bool {
    line.points.first() == line.points.last()
}

/// Reference: GDAL 3.13.4. Its lines cross the sides between the middles of pixels at the same places.
#[test]
fn the_lines_are_those_of_gdal() {
    let (_folder, at) = folder();
    let file = at("hills.tif");
    write_hills(&file);
    // No pixel has one of these heights, which GDAL changes by a millionth.
    for (levels, options) in [
        (
            every(7.0, 0.123),
            &["LEVEL_INTERVAL=7", "LEVEL_BASE=0.123"][..],
        ),
        (
            Levels::At(vec![30.123, -12.123, 30.123, 5.123]),
            &["FIXED_LEVELS=-12.123,5.123,30.123"],
        ),
    ] {
        let own = draw(&file, &levels);
        let reference: Vec<Line> = test_files::gdal_contours(&file, options)
            .into_iter()
            .map(in_pixels)
            .collect();
        // GDAL goes on to the edge of the raster.
        let is_inside = |&&(x, y, _): &&(f64, f64, f64)| {
            (0.6..WIDTH as f64 - 0.6).contains(&x) && (0.6..HEIGHT as f64 - 0.6).contains(&y)
        };
        let places = |lines: &[Line]| {
            let mut places = Places::new();
            for line in lines {
                let height = line.height.unwrap();
                for &(x, y, _) in line.points.iter().filter(is_inside) {
                    let cell = (x as i64, y as i64);
                    places.entry(cell).or_default().push((x, y, height));
                }
            }
            places
        };
        let (here, there) = (places(&own), places(&reference));
        let has_all = |one: &Places, other: &Places| {
            for (cell, points) in one {
                for &(x, y, height) in points {
                    let near = (-1..=1).flat_map(|row| (-1..=1).map(move |column| (column, row)));
                    let is_there = near
                        .filter_map(|(column, row)| other.get(&(cell.0 + column, cell.1 + row)))
                        .flatten()
                        .any(|&(a, b, c): &(f64, f64, f64)| {
                            (a - x).abs() < 1e-4 && (b - y).abs() < 1e-4 && c == height
                        });
                    assert!(is_there, "{x}, {y} at {height}");
                }
            }
        };
        assert!(here.len() > 500, "{}", here.len());
        has_all(&here, &there);
        has_all(&there, &here);
        let rings = |lines: &[Line]| {
            let is_whole = |line: &&Line| line.points.iter().all(|point| is_inside(&point));
            lines
                .iter()
                .filter(is_whole)
                .filter(|line| is_ring(line))
                .count()
        };
        assert_eq!(rings(&own), rings(&reference));
        assert!(rings(&own) > 5);
    }
}

/// On noise, where lines meet, part and run into each other everywhere.
#[test]
fn every_line_is_whole_and_crosses_each_side_once() {
    let (_folder, at) = folder();
    let file = at("noise.tif");
    let mut seed = 1_u32;
    let heights: Vec<f32> = (0..WIDTH * HEIGHT)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 1000.0
        })
        .collect();
    test_files::write_numbers(&file, (WIDTH, HEIGHT), &heights);
    test_files::lie_at(&file, 32631, &[CORNER.0, PIXEL, 0.0, CORNER.1, 0.0, -PIXEL]);
    let levels = [10.0005, 30.0005, 32.0005, 33.0005, 60.0005];
    let lines = draw(&file, &Levels::At(levels.to_vec()));
    let mut crossed = HashSet::new();
    for line in &lines {
        let height = line.height.unwrap();
        assert!(line.points.iter().all(|point| point.2 == height));
        let ends = [line.points[0], *line.points.last().unwrap()];
        for (x, y, _) in ends {
            // The middles of the outermost pixels.
            let is_at_edge = [x, y, WIDTH as f64 - x, HEIGHT as f64 - y]
                .iter()
                .any(|away| (away - 0.5).abs() < 1e-6);
            assert!(is_ring(line) || is_at_edge, "{x}, {y}");
        }
        for pair in line.points.windows(2) {
            let step = (pair[0].0 - pair[1].0).hypot(pair[0].1 - pair[1].1);
            assert!(step <= 2_f64.sqrt(), "{pair:?}");
        }
        let points = &line.points[usize::from(is_ring(line))..];
        for (x, y, _) in points {
            let place = ((x * 1e5).round() as i64, (y * 1e5).round() as i64);
            assert!(crossed.insert((place, height.to_bits())), "{x}, {y} twice");
        }
    }
    // One wherever a level lies between two neighbours.
    let at = |x: usize, y: usize| f64::from(heights[y * WIDTH + x]);
    let mut expected = 0;
    for level in levels {
        let parts = |one: f64, other: f64| usize::from((one < level) != (other < level));
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                if x + 1 < WIDTH {
                    expected += parts(at(x, y), at(x + 1, y));
                }
                if y + 1 < HEIGHT {
                    expected += parts(at(x, y), at(x, y + 1));
                }
            }
        }
    }
    assert_eq!(crossed.len(), expected);
}

#[test]
fn lines_end_where_the_data_ends() {
    let (_folder, at) = folder();
    let file = at("slope.tif");
    // Rises by 10 for each column, so each line goes from the top to the bottom.
    let heights: Vec<f32> = (0..8)
        .flat_map(|_| (0..6).map(|x| x as f32 * 10.0))
        .collect();
    test_files::write_numbers(&file, (6, 8), &heights);
    test_files::lie_at(&file, 32631, &[CORNER.0, PIXEL, 0.0, CORNER.1, 0.0, -PIXEL]);
    test_files::set_nodata(&file, test_files::NODATA);
    test_files::make_holes(&file, &[(2, 4)]);
    let lines = draw(&file, &Levels::At(vec![15.0, 35.0]));
    let mut found: Vec<_> = (lines.iter())
        .map(|line| {
            let mut rows: Vec<f64> = line.points.iter().map(|point| point.1).collect();
            rows.sort_by(f64::total_cmp);
            let x = line.points[0].0;
            assert!(line.points.iter().all(|point| (point.0 - x).abs() < 1e-9));
            (x, rows[0], rows[rows.len() - 1])
        })
        .collect();
    found.sort_by(|one, other| one.partial_cmp(other).unwrap());
    // The hole interrupts the line beside it.
    assert_eq!(found, [(2.0, 0.5, 3.5), (2.0, 5.5, 7.5), (4.0, 0.5, 7.5)]);
}

/// Whole numbers are often exactly as high as a line.
#[test]
fn a_height_that_is_exactly_that_of_pixels_gives_one_line() {
    let (_folder, at) = folder();
    let file = at("steps.tif");
    #[rustfmt::skip]
    let heights: [u8; 35] = [
        0, 0, 0, 0, 0, 0, 0,
        0, 5, 5, 5, 0, 0, 0,
        0, 5, 9, 5, 0, 5, 0,
        0, 5, 5, 5, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0,
    ];
    test_files::write_numbers(&file, (7, 5), &heights);
    test_files::lie_at(&file, 32631, &[CORNER.0, PIXEL, 0.0, CORNER.1, 0.0, -PIXEL]);
    // Around the block, through the middle of its pixels. The single pixel is a point, which is no line.
    let lines = draw(&file, &every(5.0, 0.0));
    assert_eq!(lines.len(), 1);
    assert!(is_ring(&lines[0]));
    let corners: HashSet<_> = (lines[0].points.iter())
        .map(|point| {
            (
                (point.0 * 10.0).round() as i32,
                (point.1 * 10.0).round() as i32,
            )
        })
        .collect();
    let sides = [
        (15, 15),
        (25, 15),
        (35, 15),
        (35, 25),
        (35, 35),
        (25, 35),
        (15, 35),
        (15, 25),
    ];
    assert_eq!(corners, HashSet::from(sides));

    // Nor are two of them side by side, from one to the other and back.
    test_files::write_numbers(&file, (4, 3), &[0_u8, 0, 0, 0, 0, 5, 5, 0, 0, 0, 0, 0]);
    let error = attempt(&file, &every(5.0, 0.0), "lines.shp", &Default::default()).unwrap_err();
    assert!(error.contains("no line"), "{error}");
}

/// Typed heights and equal steps are found in different ways.
#[test]
fn equal_steps_give_the_lines_of_the_same_heights_one_by_one() {
    let (_folder, at) = folder();
    let file = at("whole.tif");
    // Every height is exactly that of many pixels, side by side.
    let heights: Vec<i16> = (0..40 * 30)
        .map(|it| (it * 7919 % 101 % 7) as i16)
        .collect();
    test_files::write_numbers(&file, (40, 30), &heights);
    test_files::lie_at(&file, 32631, &[CORNER.0, PIXEL, 0.0, CORNER.1, 0.0, -PIXEL]);
    let all = Levels::At((0..7).map(f64::from).collect());
    let lines = |levels: &Levels| -> Vec<_> {
        let lines = draw(&file, levels).into_iter();
        lines.map(|line| (line.height, line.points)).collect()
    };
    let expected = lines(&all);
    assert!(expected.len() > 100);
    assert_eq!(lines(&every(1.0, 0.0)), expected);
    // In any order.
    let mixed = Levels::At([3, 0, 6, 1, 5, 4, 2].map(f64::from).to_vec());
    assert_eq!(lines(&mixed), expected);
}

/// Two high corners face each other, and so do two low ones. The mean of all says which of them are joined.
#[test]
fn a_line_through_a_saddle_goes_round_the_corners_that_differ_from_its_middle() {
    let (_folder, at) = folder();
    let file = at("saddle.tif");
    test_files::write_numbers(&file, (2, 2), &[9_u8, 0, 0, 9]);
    test_files::lie_at(&file, 32631, &[CORNER.0, PIXEL, 0.0, CORNER.1, 0.0, -PIXEL]);
    // The middle is 4.5 high.
    for (height, has_low_corners) in [(4.0, true), (5.0, false)] {
        let lines = draw(&file, &Levels::At(vec![height]));
        assert_eq!(lines.len(), 2);
        for line in lines {
            let count = line.points.len() as f64;
            let x = line.points.iter().map(|point| point.0).sum::<f64>() / count;
            let y = line.points.iter().map(|point| point.1).sum::<f64>() / count;
            // The low corners are those at the top right and the bottom left.
            assert_eq!(
                (x > 1.0) != (y > 1.0),
                has_low_corners,
                "{height}: {x}, {y}"
            );
        }
    }
}

#[test]
fn each_kind_of_file_says_how_high_its_lines_are_and_where_they_lie() {
    let (_folder, at) = folder();
    let file = at("hills.tif");
    write_hills(&file);
    let levels = every(20.0, 5.0);
    let plain = ConvertOptions::default();
    let make = |name: &str| {
        let (folder, contours, names) = attempt(&file, &levels, name, &plain).unwrap();
        let read = test_files::read_lines(&folder.path().join(name));
        assert_eq!(read.0.len(), contours.lines);
        assert!(!contours.has_lost_degrees);
        (contours, names, read)
    };
    let (contours, names, (shapes, epsg)) = make("lines.shp");
    let files = ["dbf", "prj", "shp", "shx"].map(|ending| format!("lines.{ending}"));
    assert_eq!((names, epsg), (files.to_vec(), Some(32631)));
    let heights: Vec<f64> = shapes.iter().map(|line| line.height.unwrap()).collect();
    let (lowest, highest) = heights.iter().fold((f64::MAX, f64::MIN), |range, &height| {
        assert_eq!((height - 5.0) % 20.0, 0.0);
        (range.0.min(height), range.1.max(height))
    });
    assert_eq!((contours.lowest, contours.highest), (lowest, highest));
    assert!(lowest < highest);

    let (_, names, (drawing, epsg)) = make("lines.dxf");
    assert_eq!((names, epsg), (vec!["lines.dxf".to_owned()], None));
    // WGS 84 with heights.
    let (_, names, (web, epsg)) = make("lines.geojson");
    assert_eq!(
        (names, epsg),
        (vec!["lines.geojson".to_owned()], Some(4979))
    );
    for ((shape, drawn), web) in shapes.iter().zip(&drawing).zip(&web) {
        assert_eq!(drawn.layer.as_deref(), Some("CONTOURS"));
        assert_eq!(web.height, shape.height);
        let places: Vec<_> = shape.points.iter().map(|&(x, y, _)| (x, y)).collect();
        let degrees = convert(32631, 4326, &places);
        assert_eq!(shape.points.len(), drawn.points.len());
        assert_eq!(shape.points.len(), web.points.len());
        for (index, point) in shape.points.iter().enumerate() {
            assert_eq!(point.2, shape.height.unwrap());
            let (drawn, web) = (drawn.points[index], web.points[index]);
            assert!((point.0 - drawn.0).hypot(point.1 - drawn.1) < 1e-6);
            assert_eq!((drawn.2, web.2), (point.2, point.2));
            let (east, north) = degrees[index];
            assert!((east - web.0).abs() < 1e-9 && (north - web.1).abs() < 1e-9);
        }
    }
}

/// The hills lie where the longitude goes from 180 to -180. A line that jumps between the two would cross the whole map.
#[test]
fn lines_in_degrees_are_cut_at_the_edge_of_the_map() {
    let (_folder, at) = folder();
    let file = at("hills.tif");
    let corner = (262_000.0, 4_987_000.0);
    test_files::write_hills(&file, 32601, corner, (PIXEL, -PIXEL));
    let options = ConvertOptions::default();
    let (folder, ..) = attempt(&file, &every(20.0, 0.0), "lines.geojson", &options).unwrap();
    let text = fs::read_to_string(folder.path().join("lines.geojson")).unwrap();
    let (mut sides, mut cuts) = ([0, 0], 0);
    for line in text.split("\"coordinates\":[").skip(1) {
        // Each part of a line that was cut stands in brackets of its own.
        for part in line.split("]]") {
            let points = part.split('[').filter(|point| point.contains(','));
            let longitudes: Vec<f64> = points
                .filter_map(|point| point.split(',').next()?.parse().ok())
                .collect();
            for pair in longitudes.windows(2) {
                assert!((pair[0] - pair[1]).abs() < 0.01, "{pair:?}");
            }
            for longitude in &longitudes {
                sides[usize::from(*longitude > 0.0)] += 1;
                cuts += usize::from(longitude.abs() == 180.0);
            }
        }
    }
    assert!(
        sides[0] > 100 && sides[1] > 100 && cuts > 1,
        "{sides:?} {cuts}"
    );
}

/// `$INSUNITS` of a drawing: 6 for metres, 21 for US survey feet, 0 for none.
#[test]
fn a_drawing_says_what_its_units_are() {
    let (_folder, at) = folder();
    let file = at("hills.tif");
    for (epsg, corner, pixel, unit, in_degrees) in [
        (32631, CORNER, 10.0, "6", false),
        (2229, (6_500_000.0, 1_800_000.0), 10.0, "21", false),
        (4326, (7.0, 60.0), 0.001, "0", true),
    ] {
        test_files::write_hills(&file, epsg, corner, (pixel, -pixel));
        let levels = every(20.0, 0.0);
        let (folder, contours, _) =
            attempt(&file, &levels, "lines.dxf", &ConvertOptions::default()).unwrap();
        assert_eq!(contours.has_lost_degrees, in_degrees);
        let text = fs::read_to_string(folder.path().join("lines.dxf")).unwrap();
        let mut lines = text.lines().skip_while(|line| *line != "$INSUNITS");
        assert_eq!(lines.nth(2).unwrap().trim(), unit);
    }
}

/// The values in a drawing that come after this code, as the lines of text they are.
fn coded<'a>(drawing: &'a str, code: &str) -> Vec<&'a str> {
    let lines: Vec<&str> = drawing.lines().map(str::trim).collect();
    let pairs = lines.as_chunks::<2>().0.iter();
    let found = pairs.filter(|pair| pair[0] == code);
    found.map(|pair| pair[1]).collect()
}

#[test]
fn a_drawing_numbers_its_parts_once_and_closes_its_rings() {
    let (_folder, at) = folder();
    let file = at("hills.tif");
    write_hills(&file);
    let options = ConvertOptions::default();
    let levels = Levels::At(vec![0.1 + 0.2, 50.0]);
    let (folder, contours, _) = attempt(&file, &levels, "lines.dxf", &options).unwrap();
    let drawing = folder.path().join("lines.dxf");
    let text = fs::read_to_string(&drawing).unwrap();

    let handles: Vec<u32> = (coded(&text, "5").iter().chain(&coded(&text, "105")))
        .filter_map(|handle| u32::from_str_radix(handle, 16).ok())
        .collect();
    let unique: HashSet<u32> = handles.iter().copied().collect();
    let seed = text.lines().skip_while(|line| *line != "$HANDSEED").nth(2);
    let seed = u32::from_str_radix(seed.unwrap(), 16).unwrap();
    // The seed itself is the one that is there once more, or not among them.
    assert!(handles.len() > contours.lines && unique.len() == handles.len());
    assert_eq!(handles.iter().filter(|handle| **handle >= seed).count(), 1);

    let (lines, _) = test_files::read_lines(&drawing);
    let rings = lines.iter().filter(|line| is_ring(line)).count();
    assert!(rings > 0 && rings < lines.len());
    let shapes = text.split("LWPOLYLINE").skip(1);
    let closed = shapes.filter(|shape| coded(shape.trim_start(), "70")[0] == "1");
    assert_eq!(closed.count(), rings);
    let heights: HashSet<&str> = coded(&text, "38").into_iter().collect();
    assert_eq!(heights, HashSet::from(["0.3", "50"]));

    // All of it lies within what the drawing says about its extent.
    let corner = |name: &str| {
        let mut lines = text.lines().skip_while(|line| *line != name).skip(2);
        let x: f64 = lines.next().unwrap().parse().unwrap();
        (x, lines.nth(1).unwrap().parse::<f64>().unwrap())
    };
    let (low, high) = (corner("$EXTMIN"), corner("$EXTMAX"));
    let points = || lines.iter().flat_map(|line| &line.points);
    let west = points().map(|it| it.0).fold(f64::INFINITY, f64::min);
    let north = points().map(|it| it.1).fold(f64::NEG_INFINITY, f64::max);
    assert!((low.0 - west).abs() < 1e-5 && (high.1 - north).abs() < 1e-5);
}

#[test]
fn lines_can_be_smoother_and_lie_elsewhere() {
    let (_folder, at) = folder();
    let file = at("hills.tif");
    write_hills(&file);
    let options = ConvertOptions {
        cut: Some(Cut {
            shape: Shape::Area(Area {
                west: CORNER.0 + 500.0,
                south: CORNER.1 - 1500.0,
                east: CORNER.0 + 2000.0,
                north: CORNER.1 - 300.0,
            }),
            crs: Some(Crs::from_epsg(32631).unwrap()),
        }),
        crs: Some(Crs::from_epsg(32632).unwrap()),
        pixel_size: Some(50.0),
        resampling: Some(Resampling::Average),
        ..Default::default()
    };
    let levels = every(10.0, 0.0);
    let (folder, _, _) = attempt(&file, &levels, "lines.shp", &options).unwrap();
    let (lines, epsg) = test_files::read_lines(&folder.path().join("lines.shp"));
    assert_eq!(epsg, Some(32632));
    let points: Vec<_> = (lines.iter().flat_map(|line| &line.points))
        .map(|&(x, y, _)| (x, y))
        .collect();
    assert!(points.len() > 100);
    for (x, y) in convert(32632, 32631, &points) {
        let (x, y) = (x - CORNER.0, CORNER.1 - y);
        assert!(
            (350.0..2150.0).contains(&x) && (150.0..1650.0).contains(&y),
            "{x}, {y}"
        );
    }
    let outlook = preview_contours(&Raster::open(&file).unwrap(), 1, &options).unwrap();
    assert_eq!((outlook.pixel_width, outlook.pixel_height), (50.0, 50.0));
}

#[test]
fn what_gives_no_lines_is_refused() {
    let (_folder, at) = folder();
    let (file, unplaced) = (at("hills.tif"), at("numbers.tif"));
    write_hills(&file);
    test_files::write_numbers(&unplaced, (2, 2), &[1.0_f32, 2.0, 3.0, 4.0]);
    let plain = ConvertOptions::default();
    let refusal =
        |file: &Path, levels: &Levels, name: &str| match attempt(file, levels, name, &plain) {
            Ok(_) => panic!("it is not refused"),
            Err(error) => error,
        };
    for (levels, problem) in [
        (every(0.0, 0.0), "more than 0"),
        (every(f64::NAN, 0.0), "more than 0"),
        (every(1.0, f64::INFINITY), "a number"),
        (every(1e-3, 0.0), "more than 10000 heights"),
        (every(1e-300, 0.0), "more than 10000 heights"),
        (every(1.0, 1e18), "more than 10000 heights"),
        (Levels::At(vec![]), "at least one"),
        (Levels::At(vec![1.0, f64::NAN]), "must be a number"),
        (Levels::At(vec![1e9]), "the values go from"),
    ] {
        let error = refusal(&file, &levels, "lines.shp");
        assert!(error.contains(problem), "{error}");
    }
    // GDAL does not open a drawing that holds no line.
    let error = refusal(&file, &Levels::At(vec![1e9]), "lines.dxf");
    assert!(error.contains("the values go from"), "{error}");
    let (narrow, wide) = (at("narrow.tif"), at("wide.tif"));
    test_files::write_numbers(&narrow, (1, 4), &[1.0_f32, 2.0, 3.0, 4.0]);
    test_files::write_empty(&wide, (17_000_000, 2));
    let some = every(1.0, 0.5);
    let error = refusal(&narrow, &some, "lines.shp");
    assert!(error.contains("two rows and two columns"), "{error}");
    let error = refusal(&wide, &some, "lines.shp");
    assert!(error.contains("its rows have 17000000 pixels"), "{error}");
    assert!(refusal(&file, &some, "lines.kml").contains(".geojson, .shp or .dxf"));
    assert!(refusal(&unplaced, &some, "lines.geojson").contains("longitudes"));
    attempt(&unplaced, &some, "lines.dxf", &plain).unwrap();
}

#[test]
fn lines_never_replace_the_file_with_the_polygons_they_are_cut_to() {
    let (_folder, at) = folder();
    let (file, polygons) = (at("hills.tif"), at("area.geojson"));
    write_hills(&file);
    fs::write(&polygons, "an area").unwrap();
    let options = ConvertOptions {
        overwrite: true,
        made_from: vec![polygons.clone()],
        ..Default::default()
    };
    let source = Raster::open(&file).unwrap();
    let outcome = write_contours(
        &source,
        1,
        &every(10.0, 0.0),
        &polygons,
        &options,
        &mut go_on,
    );
    let error = outcome.unwrap_err().to_string();
    assert!(error.contains("is the file being read"), "{error}");
    assert_eq!(fs::read(&polygons).unwrap(), b"an area");
}

/// All rows of a small file are read at once, and the lines in them can still take long.
#[test]
fn drawing_can_be_stopped_between_two_parts_that_are_read() {
    let (_folder, at) = folder();
    let file = at("hills.tif");
    write_hills(&file);
    let source = Raster::open(&file).unwrap();
    let draw = |levels: &Levels, name: &str| {
        let mut asked = 0;
        let outcome = write_contours(
            &source,
            1,
            levels,
            &at(name),
            &Default::default(),
            &mut |_| {
                asked += 1;
                ControlFlow::Continue(())
            },
        );
        (asked, outcome.unwrap().lines)
    };
    // What reads asks at its begin and its end, and all 200 rows are read at once.
    let (for_rows, lines) = draw(&Levels::At(vec![50.0]), "one.shp");
    assert!(for_rows >= 2 + 4, "{for_rows} for {lines} lines");
    // It also asks while there are many lines, and for each thousand of them when they are read back.
    let (asked, lines) = draw(&every(0.05, 0.0), "many.shp");
    assert!(
        asked > for_rows + lines / 1000 + 10,
        "{asked} for {lines} lines"
    );
}

#[test]
fn old_files_stay_until_new_ones_are_complete() {
    let (folder, at) = folder();
    let (file, result) = (at("hills.tif"), at("lines.shp"));
    write_hills(&file);
    let source = Raster::open(&file).unwrap();
    let levels = every(10.0, 0.0);
    let may = ConvertOptions {
        overwrite: true,
        ..Default::default()
    };
    fs::write(&result, "old").unwrap();
    fs::write(result.with_extension("dbf"), "old").unwrap();
    let error = write_contours(
        &source,
        1,
        &levels,
        &result,
        &Default::default(),
        &mut go_on,
    );
    assert!(error.unwrap_err().to_string().contains("exists already"));
    let stopped = write_contours(&source, 1, &levels, &result, &may, &mut |_| {
        ControlFlow::Break(())
    });
    assert!(stopped.unwrap_err().is_cancelled());
    for ending in ["shp", "dbf"] {
        assert_eq!(fs::read(result.with_extension(ending)).unwrap(), b"old");
    }
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 3);
    write_contours(&source, 1, &levels, &result, &may, &mut go_on).unwrap();
    assert!(test_files::read_lines(&result).0.len() > 5);
}
