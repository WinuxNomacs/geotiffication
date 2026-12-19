//! Layers of points, lines and polygons: opening them, their place on the map, projects and pictures.

use geotiffy_core::{LayerContent, MissingLook, Project, ProjectLayer, VectorStyle};

use super::*;

/// A square inside the raster that `test_files::write` makes, in degrees.
const SQUARE: &str = r#"{"type": "Polygon", "coordinates": [[[3.005, 44.985], [3.02, 44.985], [3.02, 44.995], [3.005, 44.995], [3.005, 44.985]]]}"#;
const LINE: &str = r#"{"type": "LineString", "coordinates": [[3.006, 44.986], [3.019, 44.994]]}"#;
const POINT: &str = r#"{"type": "Point", "coordinates": [3.01, 44.99]}"#;

fn write_geojson(path: &Path, geometries: &[&str]) {
    let features: Vec<String> = (geometries.iter())
        .map(|it| format!(r#"{{"type": "Feature", "properties": {{}}, "geometry": {it}}}"#))
        .collect();
    let all = features.join(", ");
    let text = format!(r#"{{"type": "FeatureCollection", "features": [{all}]}}"#);
    fs::write(path, text).unwrap();
}

fn vector(window: &mut Window, place: usize) -> LayerId {
    let layer = &app(window).map.layers()[place];
    assert!(matches!(layer.data, LayerData::Vector(_)), "not a vector");
    layer.id()
}

fn extent(window: &mut Window, place: usize) -> Area {
    let layer = vector(window, place);
    app(window).vector_extent(layer).expect("it has a place")
}

fn is_within(inner: &Area, outer: &Area) -> bool {
    inner.west >= outer.west
        && inner.east <= outer.east
        && inner.south >= outer.south
        && inner.north <= outer.north
}

#[test]
fn a_vector_file_alone_is_shown_whole_with_its_description() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("areas.geojson");
    write_geojson(&file, &[SQUARE, LINE, POINT]);
    let mut window = open(&[&file]);
    assert_eq!(layers(&mut window), ["areas"]);
    window
        .get_by_label("GeoJSON, 3 features, 1 with points, 1 with lines, 1 with polygons, WGS 84");
    let layer = vector(&mut window, 0);
    let app = app(&mut window);
    assert_eq!(app.map.crs().unwrap().epsg, Some(4326));
    // Drawn, and not only asked for.
    assert!(app.tiles.pictures(layer) > 0);
    assert!(app.vectors[&layer].problem.is_none());
    let view = app.view.unwrap().area(app.canvas);
    let all = app.everything().unwrap();
    assert!((all.west, all.north) == (3.005, 44.995), "{all:?}");
    assert!(is_within(&all, &view), "{view:?}");

    // Nothing that works on pixels is offered.
    click(&mut window, "More for areas");
    for missing in ["Export", "Style", "Edit", "Analyse"] {
        assert!(window.query_by_label(missing).is_none(), "{missing}");
    }
    window.get_by_label("Zoom to layer");
}

#[test]
fn a_single_point_gets_a_view_and_is_drawn() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("spot.geojson");
    write_geojson(&file, &[POINT]);
    let mut window = open(&[&file]);
    let app = app(&mut window);
    let view = app.view.unwrap();
    assert!(view.scale.is_finite() && view.scale > 0.0, "{view:?}");
    // Far closer than the whole earth, which a point without a size would give.
    assert!(view.area(app.canvas).width() < 0.01);
    let layer = app.map.layers()[0].id();
    assert!(app.tiles.pictures(layer) > 0);
}

#[test]
fn a_raster_gives_the_map_its_system_and_the_vector_layer_follows() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    write_geojson(&at("areas.geojson"), &[SQUARE]);
    test_files::write(&at("heights.tif"), "ZSTD");
    let mut window = open(&[&at("areas.geojson")]);
    assert_eq!(extent(&mut window, 0).west, 3.005);
    app(&mut window).waiting.push_back(at("heights.tif"));
    wait(&mut window, "the raster", is_quiet);

    assert_eq!(layers(&mut window), ["heights", "areas"]);
    assert_eq!(app(&mut window).map.crs().unwrap().epsg, Some(32631));
    // The square lies on the raster, in metres now.
    let square = extent(&mut window, 1);
    let raster = Area {
        west: 500_000.0,
        south: 4_981_000.0,
        east: 503_000.0,
        north: 4_983_000.0,
    };
    assert!(is_within(&square, &raster), "{square:?}");
    assert!(square.width() > 1000.0);
    let app = app(&mut window);
    // The view shows the same place as before, and the tiles follow the pixels of the raster.
    let view = app.view.unwrap().area(app.canvas);
    assert!(is_within(&square, &view), "{view:?}");
    let division = app.division.unwrap();
    assert_eq!(division.corner, (500_000.0, 4_983_000.0));
    assert_eq!(division.unit, 10.0);
    assert!(app.tiles.count() > 0);
}

#[test]
fn a_chosen_coordinate_system_moves_vector_layers_and_stays_when_a_raster_comes_with_its_tiles() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    write_geojson(&at("areas.geojson"), &[SQUARE]);
    test_files::write(&at("heights.tif"), "ZSTD");
    let mut window = open(&[&at("areas.geojson")]);
    let context = window.ctx.clone();
    let mercator = Crs::from_epsg(3857).unwrap();
    app(&mut window).change_crs(mercator.clone(), &context);
    wait(&mut window, "the places", is_quiet);
    let square = extent(&mut window, 0);
    // Three degrees east are some 334 kilometres there.
    assert!((square.west - 334_500.0).abs() < 1000.0, "{square:?}");
    assert!(app(&mut window).tiles.count() > 0);

    app(&mut window).waiting.push_back(at("heights.tif"));
    wait(&mut window, "the raster", is_quiet);
    assert_eq!(app(&mut window).map.crs(), Some(&mercator));
    assert_eq!(extent(&mut window, 1), square);
    // The tiles were laid out for the square alone. Now they begin where the raster does, to show its pixels as they are.
    let app = app(&mut window);
    let raster = app.position(app.map.layers()[0].id()).unwrap();
    let division = app.division.unwrap();
    assert_eq!(division.corner, (raster.extent.west, raster.extent.north));
    assert_eq!(division.unit, raster.pixel_size);
}

#[test]
fn a_vector_layer_is_zoomed_to_reloaded_and_removed() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    write_geojson(&at("areas.geojson"), &[SQUARE]);
    test_files::write(&at("heights.tif"), "ZSTD");
    let mut window = open(&[&at("heights.tif"), &at("areas.geojson")]);
    assert_eq!(layers(&mut window), ["areas", "heights"]);
    window.get_by_label("GeoJSON, 1 feature, polygons, WGS 84");

    click(&mut window, "More for areas");
    click(&mut window, "Zoom to layer");
    let square = extent(&mut window, 0);
    let state = app(&mut window);
    let view = state.view.unwrap().area(state.canvas);
    assert!(is_within(&square, &view), "{view:?}");
    assert!(view.width() < 2.0 * square.width().max(square.height()) * 1000.0 / 700.0);
    assert!(view.width() < 3000.0);

    write_geojson(&at("areas.geojson"), &[SQUARE, POINT]);
    click(&mut window, "More for areas");
    click(&mut window, "Reload");
    wait(&mut window, "the file", is_quiet);
    window.get_by_label("GeoJSON, 2 features, 1 with points, 1 with polygons, WGS 84");
    // A file that can no longer be read leaves what was shown, with the reason.
    fs::write(at("areas.geojson"), "{").unwrap();
    click(&mut window, "More for areas");
    click(&mut window, "Reload");
    wait(&mut window, "the file", is_quiet);
    let layer = vector(&mut window, 0);
    assert!(app(&mut window).vectors[&layer].problem.is_some());
    assert_eq!(extent(&mut window, 0), square);

    click(&mut window, "More for areas");
    click(&mut window, "Remove from the map");
    window.run_steps(2);
    assert_eq!(layers(&mut window), ["heights"]);
    assert!(app(&mut window).vectors.is_empty());
}

#[test]
fn a_saved_picture_holds_the_vector_layers_and_never_replaces_their_files() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    write_geojson(&at("areas.geojson"), &[SQUARE]);
    test_files::write(&at("heights.tif"), "ZSTD");
    let mut window = open(&[&at("heights.tif"), &at("areas.geojson")]);
    let order = app(&mut window).order(1.0).unwrap();
    assert_eq!(order.layers.len(), 2);
    assert!(matches!(
        order.layers[1].content,
        saving::Content::Vector(..)
    ));
    saving::save(&order, &at("map.png"), false).unwrap();
    let with_it = fs::read(at("map.png")).unwrap();
    // A screen with two pixels to a point has lines of twice as many pixels.
    let width = |order: &saving::Order| match &order.layers[1].content {
        saving::Content::Vector(_, style) => (style.width, style.size),
        _ => panic!("not a vector"),
    };
    let fine = app(&mut window).order(2.0).unwrap();
    assert_eq!(width(&fine), (2.0 * width(&order).0, 2.0 * width(&order).1));

    click(&mut window, "Show areas");
    let order = app(&mut window).order(1.0).unwrap();
    assert_eq!(order.layers.len(), 1);
    saving::save(&order, &at("map.png"), true).unwrap();
    assert!(fs::read(at("map.png")).unwrap() != with_it);
}

/// A project of hills and, on top, a Shapefile that names no coordinate system.
fn project(folder: &Path) -> (PathBuf, Project, VectorStyle) {
    const UTM: u32 = 32617;
    let (hills, areas) = (folder.join("hills.tif"), folder.join("areas.shp"));
    test_files::write_hills(&hills, UTM, (500_000.0, 4_500_000.0), (2.0, -2.0));
    let outline = [
        (500_100.0, 4_499_700.0),
        (500_300.0, 4_499_700.0),
        (500_300.0, 4_499_900.0),
    ];
    test_files::write_shapefile(&areas, &[&outline], None);
    let style = VectorStyle {
        colour: [10, 200, 30],
        width: 3.0,
        size: 9.0,
        fill: 0.5,
    };
    let crs = Crs::from_epsg(UTM).unwrap();
    let layers = vec![
        ProjectLayer {
            content: LayerContent::Vector {
                file: areas,
                style,
                assumed: Some(crs.clone()),
            },
            name: "Fields".into(),
            is_visible: true,
            opacity: 0.75,
        },
        ProjectLayer {
            content: LayerContent::File {
                style: geotiffy_core::Raster::open(&hills)
                    .unwrap()
                    .first_style()
                    .unwrap(),
                file: hills,
            },
            name: "Hills".into(),
            is_visible: true,
            opacity: 1.0,
        },
    ];
    let project = Project {
        crs: Some(crs),
        view: None,
        layers,
    };
    let file = folder.join("fields.geotiffy");
    project.save(&file, false).unwrap();
    (file, project, style)
}

#[test]
fn a_project_brings_its_vector_layers_back_as_they_looked() {
    let folder = tempfile::tempdir().unwrap();
    let (file, project, style) = project(folder.path());
    let mut window = window();
    app(&mut window).waiting.push_back(file);
    wait(&mut window, "the project", is_quiet);
    assert_eq!(layers(&mut window), ["Fields", "Hills"]);
    let layer = &app(&mut window).map.layers()[0];
    assert_eq!(layer.opacity, 0.75);
    let LayerData::Vector(data) = &layer.data else {
        panic!("not a vector")
    };
    assert_eq!(data.style, style);
    assert_eq!(data.assumed.as_ref().unwrap().epsg, Some(32617));
    // Placed by the system that the project says its numbers are in.
    assert_eq!(extent(&mut window, 0).west, 500_100.0);
    assert!(app(&mut window).messages.is_empty());
    assert!(!app(&mut window).project_has_changes());
    assert_eq!(app(&mut window).current_project().layers, project.layers);

    let id = vector(&mut window, 0);
    let state = app(&mut window);
    let Some(LayerData::Vector(data)) = state.map.layer_mut(id).map(|it| &mut it.data) else {
        panic!("not a vector")
    };
    data.style.width = 1.0;
    assert!(state.project_has_changes());
}

#[test]
fn a_vector_layer_whose_file_is_missing_keeps_its_look_until_the_file_is_found() {
    let folder = tempfile::tempdir().unwrap();
    let (file, project, style) = project(folder.path());
    let at = |name: &str| folder.path().join(name);
    for ending in ["shp", "shx", "dbf"] {
        let _ = fs::rename(
            at(&format!("areas.{ending}")),
            at(&format!("moved.{ending}")),
        );
    }
    let mut window = window();
    app(&mut window).waiting.push_back(file);
    wait(&mut window, "the project", is_quiet);
    assert_eq!(layers(&mut window), ["Fields", "Hills"]);
    let missing = app(&mut window).map.layers()[0].id();
    let LayerData::Missing(data) = &app(&mut window).map.layers()[0].data else {
        panic!("not missing");
    };
    assert_eq!(data.file, at("areas.shp"));
    let MissingLook::Vector { style: kept, .. } = &data.look else {
        panic!("not the look of a vector layer")
    };
    assert_eq!(*kept, style);
    // Saved again, the project names the file and its look as before.
    assert!(!app(&mut window).project_has_changes());
    assert_eq!(app(&mut window).current_project().layers, project.layers);

    let context = window.ctx.clone();
    let found = at("moved.shp");
    app(&mut window).find_file_with(missing, &context, move || Ok(Some(found)));
    wait(&mut window, "the file", is_quiet);
    assert_eq!(layers(&mut window), ["Fields", "Hills"]);
    let layer = &app(&mut window).map.layers()[0];
    let LayerData::Vector(data) = &layer.data else {
        panic!("still missing");
    };
    assert_eq!(
        (data.info.path.clone(), data.style),
        (at("moved.shp"), style)
    );
    assert_eq!(layer.opacity, 0.75);
    assert_eq!(extent(&mut window, 0).west, 500_100.0);
}

#[test]
fn a_tile_is_drawn_with_lines_as_wide_as_asked_in_the_middle_of_its_sizes() {
    let style = VectorStyle::nth(0);
    let drawn = crate::app::vectors::for_tiles(style, 2.0);
    // A tile is shown at between half its size and all of it.
    let (narrowest, widest) = (drawn.width * 0.5, drawn.width);
    let asked = style.width * 2.0;
    assert!((narrowest * widest - asked * asked).abs() < 1e-3);
    assert!((drawn.size / drawn.width - style.size / style.width).abs() < 1e-6);
    assert_eq!((drawn.colour, drawn.fill), (style.colour, style.fill));
}

#[test]
fn a_vector_file_that_cannot_be_read_is_a_message_and_no_layer() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("broken.geojson");
    fs::write(&file, "{").unwrap();
    let mut window = open(&[&file]);
    assert!(layers(&mut window).is_empty());
    window.get_by_label_contains("broken.geojson");
    let app = app(&mut window);
    assert_eq!(app.messages.len(), 1);
    assert!(app.recent.is_empty() && app.vectors.is_empty());
}

fn degrees() -> [(f64, f64); 3] {
    [(3.005, 44.985), (3.02, 44.985), (3.02, 44.995)]
}

#[test]
fn a_reloaded_file_that_names_a_coordinate_system_gives_it_to_the_map() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write_shapefile(&at("areas.shp"), &[&degrees()], None);
    test_files::write(&at("heights.tif"), "ZSTD");
    let mut window = open(&[&at("areas.shp")]);
    assert!(app(&mut window).map.crs().is_none());
    window.get_by_label_contains("no coordinate system");

    for ending in ["shp", "shx", "dbf"] {
        fs::remove_file(at(&format!("areas.{ending}"))).unwrap();
    }
    test_files::write_shapefile(&at("areas.shp"), &[&degrees()], Some(4326));
    click(&mut window, "More for areas");
    click(&mut window, "Reload");
    wait(&mut window, "the file", is_quiet);
    assert_eq!(app(&mut window).map.crs().unwrap().epsg, Some(4326));
    assert_eq!(extent(&mut window, 0).west, 3.005);

    // A raster takes the map over, and the layer follows to where its degrees are in metres.
    app(&mut window).waiting.push_back(at("heights.tif"));
    wait(&mut window, "the raster", is_quiet);
    assert_eq!(app(&mut window).map.crs().unwrap().epsg, Some(32631));
    let west = extent(&mut window, 1).west;
    assert!((500_000.0..503_000.0).contains(&west), "{west}");
}

#[test]
fn reading_a_file_again_and_placing_it_do_not_lose_each_other() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("areas.geojson");
    write_geojson(&file, &[SQUARE]);
    let mut window = open(&[&file]);
    let context = window.ctx.clone();
    let layer = vector(&mut window, 0);

    // Read again while the map changes: the file is read all the same, and placed.
    write_geojson(&file, &[SQUARE, POINT]);
    app(&mut window).reload_vector(layer, &context);
    app(&mut window).place_vectors_again(&context);
    wait(&mut window, "the file", is_quiet);
    let shown = &app(&mut window).vectors[&layer];
    assert_eq!(shown.features.info().features, 2);
    assert!(shown.placed.is_ok() && shown.problem.is_none());

    // Read again in vain while it is being placed: what is in memory gets its place, and the reason stays.
    fs::write(&file, "{").unwrap();
    app(&mut window).place_vectors_again(&context);
    app(&mut window).reload_vector(layer, &context);
    wait(&mut window, "the file", is_quiet);
    let shown = &app(&mut window).vectors[&layer];
    assert!(shown.placed.is_ok(), "it is still being placed");
    assert!(shown.problem.is_some());
    assert_eq!(shown.features.info().features, 2);
}

#[test]
fn a_file_placed_while_the_map_changes_ends_where_the_map_is() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("areas.geojson");
    write_geojson(&file, &[SQUARE]);
    let other = folder.path().join("first.geojson");
    write_geojson(&other, &[POINT]);
    let mut window = open(&[&other]);
    let context = window.ctx.clone();
    app(&mut window).open_vector(file, None, &context);
    app(&mut window).change_crs(Crs::from_epsg(3857).unwrap(), &context);
    wait(&mut window, "the places", is_quiet);
    assert_eq!(layers(&mut window), ["areas", "first"]);
    let square = extent(&mut window, 0);
    assert!((square.west - 334_500.0).abs() < 1000.0, "{square:?}");
}

#[test]
fn a_raster_without_a_coordinate_system_takes_the_tiles_over_too() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let outline = [(1.0, -1.0), (3.0, -1.0), (3.0, -3.0)];
    test_files::write_shapefile(&at("areas.shp"), &[&outline], None);
    test_files::write_numbers(&at("scan.tif"), (4, 4), &[7_u8; 16]);
    let mut window = open(&[&at("areas.shp")]);
    assert_eq!(app(&mut window).division.unwrap().corner, (1.0, -1.0));
    app(&mut window).waiting.push_back(at("scan.tif"));
    wait(&mut window, "the raster", is_quiet);
    let app = app(&mut window);
    assert!(app.map.crs().is_none());
    let division = app.division.unwrap();
    assert_eq!((division.corner, division.unit), ((0.0, 0.0), 1.0));
    let layer = app.map.layers()[1].id();
    assert!(app.tiles.pictures(layer) > 0);
}

#[test]
fn a_small_layer_far_from_another_can_be_seen_large() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let near = [
        (500_000.0, 4_000_000.0),
        (500_100.0, 4_000_000.0),
        (500_100.0, 4_000_100.0),
    ];
    let far = [
        (1_500_000.0, 4_000_000.0),
        (1_500_100.0, 4_000_000.0),
        (1_500_100.0, 4_000_100.0),
    ];
    test_files::write_shapefile(&at("near.shp"), &[&near], Some(32631));
    test_files::write_shapefile(&at("far.shp"), &[&far], Some(32631));
    let mut window = open(&[&at("near.shp"), &at("far.shp")]);
    let app = app(&mut window);
    let (finest, coarsest) = app.scales(app.canvas).unwrap();
    // A centimetre in a point, where a hundred metres are all there is to one of them.
    assert!(finest < 0.01, "{finest}");
    assert!(coarsest > 1000.0, "{coarsest}");
}

#[test]
fn a_project_without_a_coordinate_system_is_unchanged_once_a_raster_has_set_it() {
    let folder = tempfile::tempdir().unwrap();
    let (file, mut project, _) = project(folder.path());
    // The raster on top, so that the vector layer below is opened first and sets the system for a moment.
    project.layers.reverse();
    project.crs = None;
    let LayerContent::Vector {
        file: areas,
        assumed,
        ..
    } = &mut project.layers[1].content
    else {
        panic!("not a vector")
    };
    *assumed = None;
    test_files::write_shapefile(areas, &[&degrees()], Some(4326));
    project.save(&file, true).unwrap();
    let mut window = window();
    app(&mut window).waiting.push_back(file);
    wait(&mut window, "the project", is_quiet);
    assert_eq!(layers(&mut window), ["Hills", "Fields"]);
    assert_eq!(app(&mut window).map.crs().unwrap().epsg, Some(32617));
    assert!(!app(&mut window).project_has_changes());
}

#[test]
fn a_file_of_the_wrong_kind_leaves_a_missing_layer_as_it_was() {
    let folder = tempfile::tempdir().unwrap();
    let (file, _, style) = project(folder.path());
    let at = |name: &str| folder.path().join(name);
    fs::remove_file(at("areas.shp")).unwrap();
    let mut window = window();
    app(&mut window).waiting.push_back(file);
    wait(&mut window, "the project", is_quiet);
    let missing = app(&mut window).map.layers()[0].id();
    let context = window.ctx.clone();
    // A raster, under a name that vector files have.
    fs::copy(at("hills.tif"), at("wrong.geojson")).unwrap();
    let found = at("wrong.geojson");
    app(&mut window).find_file_with(missing, &context, move || Ok(Some(found)));
    wait(&mut window, "the file", is_quiet);
    assert_eq!(layers(&mut window), ["Fields", "Hills"]);
    let LayerData::Missing(data) = &app(&mut window).map.layers()[0].data else {
        panic!("not missing");
    };
    assert_eq!(data.file, at("areas.shp"));
    let MissingLook::Vector {
        style: kept,
        assumed,
    } = &data.look
    else {
        panic!("not the look of a vector layer")
    };
    assert_eq!(
        (*kept, assumed.as_ref().unwrap().epsg),
        (style, Some(32617))
    );
    window.get_by_label_contains("wrong.geojson");
    assert!(!app(&mut window).project_has_changes());
}

#[test]
fn a_vector_layer_of_a_project_whose_reading_is_stopped_keeps_its_place() {
    let folder = tempfile::tempdir().unwrap();
    let (file, project, _) = project(folder.path());
    let mut window = window();
    let context = window.ctx.clone();
    app(&mut window).waiting.push_back(file);
    // Not `wait`, whose last step would take the file in.
    for _ in 0..2000 {
        if app(&mut window).opening_vector.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(5));
        window.step();
    }
    assert!(app(&mut window).opening_vector.is_some());
    app(&mut window).act(Action::GiveUpOpening, &context, None);
    wait(&mut window, "the project", is_quiet);
    assert_eq!(layers(&mut window), ["Fields", "Hills"]);
    let LayerData::Missing(data) = &app(&mut window).map.layers()[0].data else {
        panic!("not missing");
    };
    assert_eq!(data.reason, "Its opening was stopped.");
    assert_eq!(app(&mut window).current_project().layers, project.layers);
}

/// While the layers of such a project open, the map has the system of each in turn, which is no change. What the user
/// chooses meanwhile is one.
#[test]
fn a_coordinate_system_chosen_while_a_project_without_one_opens_is_a_change() {
    let folder = tempfile::tempdir().unwrap();
    let (file, mut project, _) = project(folder.path());
    project.crs = None;
    project.save(&file, true).unwrap();
    let mut window = window();
    app(&mut window).waiting.push_back(file);
    wait(&mut window, "the project to begin", |app| {
        app.project.is_some()
    });
    let context = window.ctx.clone();
    app(&mut window).change_crs(Crs::from_epsg(3857).unwrap(), &context);
    wait(&mut window, "the project", is_quiet);
    assert_eq!(app(&mut window).map.crs().unwrap().epsg, Some(3857));
    assert!(app(&mut window).project_has_changes());
}

#[test]
fn the_tiles_follow_the_vector_layers_once_the_last_raster_has_gone() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    write_geojson(&at("areas.geojson"), &[SQUARE]);
    test_files::write(&at("heights.tif"), "ZSTD");
    let mut window = open(&[&at("heights.tif"), &at("areas.geojson")]);
    assert_eq!(layers(&mut window), ["areas", "heights"]);
    assert!(!app(&mut window).division_is_of_vectors);
    let of_raster = app(&mut window).division.unwrap().corner;
    let raster = app(&mut window).map.layers()[1].id();
    app(&mut window).remove(raster);
    wait(&mut window, "the tiles", is_quiet);
    let square = extent(&mut window, 0);
    let app = app(&mut window);
    assert!(app.division_is_of_vectors);
    let corner = app.division.unwrap().corner;
    assert_ne!(corner, of_raster);
    assert_eq!(corner, (square.west, square.north));
    assert!(app.tiles.pictures(app.map.layers()[0].id()) > 0);
}
