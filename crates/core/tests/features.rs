//! Reading points, lines and polygons.

use std::fs;
use std::ops::ControlFlow;
use std::path::Path;

use geotiffy_core::{
    ConvertOptions, Entry, Error, Features, Holds, Levels, Raster, ShapeKind, write_contours,
};

fn read(path: &Path) -> Result<Features, Error> {
    Features::open(path, &mut |_| ControlFlow::Continue(()))
}

fn read_text(name: &str, text: &str) -> Result<Features, Error> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    fs::write(&path, text).unwrap();
    read(&path)
}

fn collection(features: &[&str]) -> String {
    let all = features.join(",\n");
    format!(r#"{{"type": "FeatureCollection", "features": [{all}]}}"#)
}

fn feature(geometry: &str, properties: &str) -> String {
    format!(r#"{{"type": "Feature", "geometry": {geometry}, "properties": {properties}}}"#)
}

#[test]
fn points_lines_and_polygons_come_with_their_columns() {
    let hole = "[[1, 1], [2, 1], [2, 2], [1, 1]]";
    let outline = "[[0, 0], [4, 0], [4, 4], [0, 0]]";
    let all = [
        feature(
            r#"{"type": "Point", "coordinates": [3, 45, 12.5]}"#,
            r#"{"name": "P1", "count": 7, "depth": 1.5}"#,
        ),
        feature(
            r#"{"type": "LineString", "coordinates": [[0, 1], [2, 3]]}"#,
            r#"{"name": null, "depth": 2.5}"#,
        ),
        feature(
            &format!(r#"{{"type": "Polygon", "coordinates": [{outline}, {hole}]}}"#),
            r#"{"name": "field", "count": 0}"#,
        ),
        feature(
            r#"{"type": "GeometryCollection", "geometries": [
                {"type": "MultiPoint", "coordinates": [[5, 5], [6, 6]]},
                {"type": "LineString", "coordinates": [[5, 5], [9, -6]]}]}"#,
            "{}",
        ),
        feature("null", r#"{"name": "nowhere"}"#),
    ];
    let features = read_text(
        "all.geojson",
        &collection(&all.each_ref().map(String::as_str)),
    )
    .unwrap();

    let info = features.info();
    assert_eq!(info.format, "GeoJSON");
    assert_eq!((info.features, info.without_place), (5, 1));
    assert_eq!((info.points, info.lines, info.polygons), (2, 2, 1));
    assert_eq!(info.corners, 1 + 2 + 8 + 4);
    assert_eq!(info.heights, Some((12.5, 12.5)));
    let extent = info.extent.unwrap();
    assert_eq!(
        [extent.west, extent.south, extent.east, extent.north],
        [0.0, -6.0, 9.0, 45.0]
    );
    let columns: Vec<_> = (info.columns.iter())
        .map(|column| (column.name.as_str(), column.holds))
        .collect();
    assert_eq!(
        columns,
        [
            ("name", Holds::Text),
            ("count", Holds::Whole),
            ("depth", Holds::Number)
        ]
    );

    // What a feature does not say is missing, and not 0.
    let entries = |index| [0, 1, 2].map(|column| features.entry(index, column));
    assert_eq!(
        entries(0),
        [
            Some(Entry::Text("P1")),
            Some(Entry::Whole(7)),
            Some(Entry::Number(1.5))
        ]
    );
    assert_eq!(entries(1), [None, None, Some(Entry::Number(2.5))]);
    assert_eq!(
        entries(2),
        [Some(Entry::Text("field")), Some(Entry::Whole(0)), None]
    );

    let shapes = |index| -> Vec<(ShapeKind, Vec<usize>)> {
        (features.shapes(index))
            .map(|shape| (shape.kind, shape.rings().map(|ring| ring.0.len()).collect()))
            .collect()
    };
    assert_eq!(shapes(0), [(ShapeKind::Points, vec![1])]);
    assert_eq!(shapes(2), [(ShapeKind::Polygon, vec![4, 4])]);
    assert_eq!(
        shapes(3),
        [(ShapeKind::Points, vec![1, 1]), (ShapeKind::Line, vec![2])]
    );
    assert_eq!(shapes(4), []);
    let (corners, heights) = features.shapes(0).next().unwrap().rings().next().unwrap();
    assert_eq!((corners, heights), (&[(3.0, 45.0)][..], &[12.5][..]));
    // Those without a height beside others that have one.
    let (corners, heights) = features.shapes(1).next().unwrap().rings().next().unwrap();
    assert_eq!(corners, [(0.0, 1.0), (2.0, 3.0)]);
    assert!(heights.len() == 2 && heights.iter().all(|it| it.is_nan()));
}

#[test]
fn heights_belong_to_their_corners_also_when_the_first_feature_has_none() {
    let flat = feature(
        r#"{"type": "LineString", "coordinates": [[0, 1], [2, 3]]}"#,
        "{}",
    );
    let high = feature(r#"{"type": "Point", "coordinates": [3, 45, 12.5]}"#, "{}");
    let features = read_text("late.geojson", &collection(&[&flat, &high])).unwrap();
    let heights = |index| {
        let shape = features.shapes(index).next().unwrap();
        shape.rings().next().unwrap().1
    };
    assert!(heights(0).len() == 2 && heights(0).iter().all(|it| it.is_nan()));
    assert_eq!(heights(1), [12.5]);
}

#[test]
fn a_shapefile_need_not_say_its_coordinate_system() {
    let folder = tempfile::tempdir().unwrap();
    let outline = [(10.0, 10.0), (20.0, 10.0), (20.0, 30.0), (10.0, 10.0)];
    for epsg in [None, Some(32631_u32)] {
        let path = folder.path().join(format!("{epsg:?}.shp"));
        test_files::write_shapefile(&path, &[&outline], epsg);
        let features = read(&path).unwrap();
        let info = features.info();
        assert_eq!(
            info.crs.as_ref().and_then(|crs| crs.epsg),
            epsg.map(|code| code as i32)
        );
        assert_eq!((info.polygons, info.heights), (1, None));
        assert!(info.file_size > fs::metadata(&path).unwrap().len());
    }
}

#[test]
fn contours_can_be_read_back_from_every_kind_of_file() {
    let folder = tempfile::tempdir().unwrap();
    let hills = folder.path().join("hills.tif");
    test_files::write_hills(&hills, 32631, (500_000.0, 4_983_000.0), (10.0, -10.0));
    let raster = Raster::open(&hills).unwrap();
    let mut corners = Vec::new();
    for ending in ["geojson", "shp", "dxf"] {
        let path = folder.path().join(format!("lines.{ending}"));
        let levels = Levels::Every {
            interval: 50.0,
            base: 0.0,
        };
        let options = ConvertOptions::default();
        let go_on = &mut |_| ControlFlow::Continue(());
        let written = write_contours(&raster, 1, &levels, &path, &options, go_on);
        let written = written.unwrap().lines;
        let features = read(&path).unwrap();
        let info = features.info();
        assert_eq!((info.lines, info.features), (written, written), "{ending}");
        corners.push(info.corners);
        let (lowest, highest) = info.heights.expect(ending);
        assert!(lowest % 50.0 == 0.0 && highest > lowest, "{ending}");
    }
    assert!(
        corners.iter().all(|&count| count == corners[0]),
        "{corners:?}"
    );
}

#[test]
fn features_with_corners_that_are_not_numbers_have_no_place() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("odd.shp");
    let real = [(10.0, 10.0), (20.0, 10.0), (20.0, 30.0), (10.0, 10.0)];
    let mut odd = real;
    odd[1].0 = 77.25;
    test_files::write_shapefile(&path, &[&odd, &real], None);
    let mut bytes = fs::read(&path).unwrap();
    let (known, nan) = (77.25_f64.to_le_bytes(), f64::NAN.to_le_bytes());
    for start in 100..bytes.len() - 8 {
        if bytes[start..start + 8] == known {
            bytes[start..start + 8].copy_from_slice(&nan);
        }
    }
    fs::write(&path, bytes).unwrap();
    let features = read(&path).unwrap();
    let info = features.info();
    assert_eq!((info.features, info.without_place), (2, 1));
    assert_eq!(info.extent.unwrap().east, 20.0);
}

/// One such corner would make all of them together endless, which no view and no picture can show.
#[test]
fn features_with_corners_farther_away_than_any_map_reaches_have_no_place() {
    let far = feature(
        r#"{"type": "LineString", "coordinates": [[3.0, 4.0], [1e300, -1e300]]}"#,
        "{}",
    );
    let near = feature(
        r#"{"type": "LineString", "coordinates": [[3.0, 4.0], [5.0, 6.0]]}"#,
        "{}",
    );
    let features = read_text("far.geojson", &collection(&[&far, &near])).unwrap();
    let info = features.info();
    assert_eq!((info.features, info.without_place), (2, 1));
    let extent = info.extent.unwrap();
    assert_eq!(
        (extent.west, extent.south, extent.east, extent.north),
        (3.0, 4.0, 5.0, 6.0)
    );
}

fn drawing(blocks: &[(&str, &[&str])], entities: &[&str]) -> String {
    let start = ["0 SECTION", "2 HEADER", "0 ENDSEC", "0 SECTION", "2 BLOCKS"];
    let mut pairs = start.map(String::from).to_vec();
    for (name, content) in blocks {
        pairs.extend(["0 BLOCK".into(), format!("2 {name}"), "70 0".into()]);
        pairs.extend(content.iter().map(|&pair| pair.to_owned()));
        pairs.push("0 ENDBLK".into());
    }
    pairs.extend(["0 ENDSEC", "0 SECTION", "2 ENTITIES"].map(String::from));
    pairs.extend(entities.iter().map(|&pair| pair.to_owned()));
    pairs.extend(["0 ENDSEC", "0 EOF"].map(String::from));
    let lines = pairs.iter().map(|pair| pair.replacen(' ', "\n", 1) + "\n");
    lines.collect()
}

const POINT: [&str; 4] = ["0 POINT", "8 0", "10 1.0", "20 2.0"];

#[test]
fn the_blocks_of_a_drawing_are_drawn_where_they_are_inserted() {
    let row = [
        "0 INSERT", "8 0", "2 MARK", "10 100.0", "20 0.0", "70 3", "44 10.0",
    ];
    let features = read_text("row.dxf", &drawing(&[("MARK", &POINT)], &row)).unwrap();
    let places: Vec<_> = (0..features.info().features)
        .flat_map(|index| features.shapes(index))
        .flat_map(|shape| shape.rings().map(|ring| ring.0[0]).collect::<Vec<_>>())
        .collect();
    assert_eq!(places, [(101.0, 2.0), (111.0, 2.0), (121.0, 2.0)]);
}

/// A few lines can ask for more copies than any memory holds.
#[test]
fn a_drawing_that_multiplies_its_blocks_without_end_is_refused() {
    // 30 blocks, each of which holds the next one ten times.
    let names: Vec<String> = (0..=30).map(|number| format!("B{number}")).collect();
    let inserts: Vec<[String; 5]> = (names.iter())
        .map(|name| ["0 INSERT", "8 0", &format!("2 {name}"), "10 0.0", "20 0.0"].map(String::from))
        .collect();
    let contents: Vec<Vec<&str>> = (0..30)
        .map(|number| {
            let next = inserts[number + 1].iter().map(String::as_str);
            next.cycle().take(50).collect()
        })
        .chain([POINT.to_vec()])
        .collect();
    let blocks: Vec<(&str, &[&str])> = (names.iter().zip(&contents))
        .map(|(name, content)| (name.as_str(), content.as_slice()))
        .collect();
    let first: Vec<&str> = inserts[0].iter().map(String::as_str).collect();

    // Two thousand million columns and as many rows of something that cannot be seen.
    let unseen = ["0 ATTDEF", "8 0", "10 0.0", "20 0.0", "2 NAME", "1 text"];
    let many = [
        "0 INSERT",
        "8 0",
        "2 UNSEEN",
        "10 0.0",
        "20 0.0",
        "70 2000000000",
        "71 2000000000",
    ];
    for text in [
        drawing(&blocks, &first),
        drawing(&[("UNSEEN", &unseen)], &many),
    ] {
        let error = read_text("endless.dxf", &text).unwrap_err().to_string();
        assert!(error.contains("copies of its blocks"), "{error}");
    }
}

#[test]
fn damaged_and_foreign_files_are_errors() {
    let whole = collection(&[&feature(
        r#"{"type": "Point", "coordinates": [3, 45]}"#,
        "{}",
    )]);
    let cut = &whole[..whole.len() - 30];
    for (name, text) in [
        ("cut.geojson", cut),
        ("other.geojson", "name,x,y\n1,2,3\n"),
        ("empty.shp", ""),
        ("text.shp", "not a Shapefile"),
        ("text.dxf", "not a drawing"),
    ] {
        let error = read_text(name, text).unwrap_err().to_string();
        assert!(
            error.starts_with("cannot open ") && error.contains(name),
            "{error}"
        );
    }
    let error = read(Path::new("missing.shp")).unwrap_err().to_string();
    assert!(error.starts_with("cannot open missing.shp: "), "{error}");
}

#[test]
fn a_file_that_is_too_large_is_refused_also_for_what_lies_beside_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("small.shp");
    test_files::write_shapefile(&path, &[&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)]], None);
    let table = fs::OpenOptions::new()
        .write(true)
        .open(path.with_extension("dbf"))
        .unwrap();
    table.set_len(1024 * 1024 * 1024).unwrap();
    let error = read(&path).unwrap_err().to_string();
    assert!(error.contains("too large"), "{error}");
}

#[test]
fn reading_can_be_stopped_and_reports_how_far_it_is() {
    let point = feature(r#"{"type": "Point", "coordinates": [3, 45]}"#, "{}");
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("many.geojson");
    fs::write(&path, collection(&vec![point.as_str(); 5000])).unwrap();
    let mut reported = Vec::new();
    Features::open(&path, &mut |done| {
        reported.push(done);
        ControlFlow::Continue(())
    })
    .unwrap();
    assert!(reported.len() > 4 && reported.is_sorted(), "{reported:?}");
    assert_eq!(reported.last(), Some(&1.0));
    let stopped = Features::open(&path, &mut |done| match done > 0.3 {
        true => ControlFlow::Break(()),
        false => ControlFlow::Continue(()),
    });
    assert!(stopped.unwrap_err().is_cancelled());
}

/// GDAL lets such a file pass with a warning, and what fills an outline counts on its end.
#[test]
fn an_outline_that_does_not_end_where_it_begins_is_closed() {
    let open = feature(
        r#"{"type": "Polygon", "coordinates": [[[10, 10, 1], [20, 10, 2], [20, 20, 3]], [[14, 11], [18, 11], [18, 14], [14, 11]]]}"#,
        "{}",
    );
    let features = read_text("open.geojson", &collection(&[&open])).unwrap();
    assert_eq!(features.info().corners, 4 + 4);
    let shape = features.shapes(0).next().unwrap();
    assert_eq!(shape.kind, ShapeKind::Polygon);
    let rings: Vec<_> = shape.rings().collect();
    assert_eq!(
        rings[0].0,
        [(10.0, 10.0), (20.0, 10.0), (20.0, 20.0), (10.0, 10.0)]
    );
    assert_eq!(rings[0].1[3], 1.0);
    assert_eq!(rings[1].0.len(), 4, "closed already");
}
