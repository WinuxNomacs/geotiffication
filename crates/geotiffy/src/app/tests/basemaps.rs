//! Basemaps in the window, with a server of synthetic tiles on this computer.

use geotiffy_core::{BasemapLayer, LayerContent, Project, ProjectLayer, Service, convert_points};
use test_files::tile_server::{Reply, TileServer, tile_png};

use super::super::basemaps::mercator;
use super::super::settings::Settings;
use super::*;
use eframe::egui::Shape;

/// Has the listed services get their tiles from the server.
fn serve(window: &mut Window, server: &TileServer) {
    for service in &mut app(window).basemaps.listed {
        service.url = server.url();
    }
}

fn add(window: &mut Window, service: &str) {
    click(window, "More for the panel Layers");
    click(window, "Add a basemap");
    click(window, service);
    wait(window, "the basemap", is_quiet);
}

fn basemap(window: &mut Window) -> LayerId {
    let layers = app(window).map.layers().iter();
    let mut basemaps = layers.filter(|layer| matches!(layer.data, LayerData::Basemap(_)));
    basemaps.next().unwrap().id()
}

/// All tiles in view have arrived.
fn is_complete(window: &mut Window) -> bool {
    let layer = basemap(window);
    let (arrived, in_view) = app(window).basemaps.count(layer);
    in_view > 0 && arrived == in_view
}

const CREDIT: &str = "© OpenStreetMap contributors";

#[test]
fn a_basemap_lies_below_the_rasters_and_its_service_is_credited_while_it_shows() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let server = TileServer::of_tiles();
    let mut window = open(&[&path]);
    serve(&mut window, &server);
    let view = app(&mut window).view;
    window.run_steps(5);
    assert!(server.requests().is_empty());
    assert!(window.query_by_label(CREDIT).is_none());

    add(&mut window, "OpenStreetMap");
    assert_eq!(layers(&mut window), ["map", "OpenStreetMap"]);
    assert!(is_complete(&mut window));
    assert_eq!(app(&mut window).view, view);
    assert_eq!(app(&mut window).map.crs.as_ref().unwrap().epsg, Some(32631));
    window.get_by_label(CREDIT);
    window.get_by_label_contains("Map tiles of 127.0.0.1");
    // Only what is in view, and each tile once.
    let mut asked: Vec<_> = server.requests().iter().map(|it| it.path.clone()).collect();
    asked.sort();
    let count = asked.len();
    asked.dedup();
    let layer = basemap(&mut window);
    assert_eq!((asked.len(), count), {
        let (_, in_view) = app(&mut window).basemaps.count(layer);
        (in_view, in_view)
    });

    // A basemap has no file to style, export or edit.
    click(&mut window, "More for OpenStreetMap");
    assert!(window.query_by_label("Export").is_none());
    window.get_by_label("Remove from the map");
    window.key_press(Key::Escape);
    window.run_steps(2);

    click(&mut window, "Show OpenStreetMap");
    assert!(window.query_by_label(CREDIT).is_none());
}

#[test]
fn a_map_of_only_a_basemap_shows_the_world_until_a_raster_sets_its_system() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let server = TileServer::of_tiles();
    let mut window = window();
    serve(&mut window, &server);
    add(&mut window, "OpenStreetMap");
    assert!(is_complete(&mut window));
    let state = app(&mut window);
    assert_eq!(state.map.crs, None);
    assert_eq!(state.shown_crs(), mercator());
    let seen = state.view.unwrap().area(state.canvas);
    assert!(
        seen.width() > 4e7 && seen.height() > 4e7 && seen.height() < 5e7,
        "{seen:?}"
    );
    window.get_by_label("Coordinate system of the map");

    // Zooming in goes on to the finest tiles, and not further.
    let state = app(&mut window);
    let at = state.canvas.center();
    window.hover_at(at);
    for _ in 0..40 {
        window.key_press(Key::Plus);
        window.step();
    }
    let scale = app(&mut window).view.unwrap().scale;
    assert!((0.03..0.05).contains(&scale), "{scale}");

    app(&mut window).waiting.push_back(path);
    wait(&mut window, "the raster", is_quiet);
    let state = app(&mut window);
    assert_eq!(state.map.crs.as_ref().unwrap().epsg, Some(32631));
    let seen = state.view.unwrap().area(state.canvas);
    let extent = state.everything().unwrap();
    assert!(extent.width() < 5000.0);
    assert!(seen.west < extent.west && seen.east > extent.east && seen.width() < 20_000.0);
    assert_eq!(layers(&mut window), ["map", "OpenStreetMap"]);
    assert!(is_complete(&mut window));

    // Without the raster the same place stays in view, in the system of web maps again.
    let state = app(&mut window);
    let (view, crs) = (state.view.unwrap(), state.map.crs.clone().unwrap());
    click(&mut window, "More for map");
    click(&mut window, "Remove from the map");
    wait(&mut window, "the basemap", is_quiet);
    let state = app(&mut window);
    assert_eq!(state.map.crs, None);
    let expected = convert_points(&crs, mercator().unwrap(), &[view.centre]).unwrap()[0].unwrap();
    let centre = state.view.unwrap().centre;
    assert!((centre.0 - expected.0).hypot(centre.1 - expected.1) < 1.0);
    assert!(is_complete(&mut window));
}

#[test]
fn a_map_without_a_coordinate_system_says_why_its_basemap_does_not_show() {
    let (_folder, path) = file(test_files::write_satellite);
    let server = TileServer::of_tiles();
    let mut window = open(&[&path]);
    serve(&mut window, &server);
    add(&mut window, "OpenStreetMap");
    window.get_by_label_contains("the map has no coordinate system");
    assert!(window.query_by_label(CREDIT).is_none());
    assert!(server.requests().is_empty());
}

/// A raster and a basemap below it, saved as a project.
fn project_with(service: Service) -> (TempDir, PathBuf) {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let raster = geotiffy_core::Raster::open(&path).unwrap();
    let layer = |name: &str, content| ProjectLayer {
        name: name.into(),
        is_visible: true,
        opacity: 1.0,
        content,
    };
    let content = LayerContent::File {
        style: raster.first_style().unwrap(),
        file: path,
    };
    let project = Project {
        crs: raster.info().crs.clone(),
        view: None,
        layers: vec![
            layer("Heights", content),
            layer("Below", LayerContent::Basemap(service)),
        ],
    };
    let file = folder.path().join("survey.geotiffy");
    project.save(&file, false).unwrap();
    (folder, file)
}

#[test]
fn a_project_connects_to_a_listed_service_only_once_the_user_has_agreed() {
    let (_folder, project) = project_with(Service::find("openstreetmap").unwrap());
    let server = TileServer::of_tiles();
    let mut window = window();
    serve(&mut window, &server);
    app(&mut window).waiting.push_back(project.clone());
    wait(&mut window, "the project", is_quiet);
    window.get_by_label_contains("This project shows a basemap of OpenStreetMap");
    assert!(server.requests().is_empty());
    click(&mut window, "Leave it out");
    window.run_steps(5);
    assert!(server.requests().is_empty());
    assert!(window.query_by_label(CREDIT).is_none());
    window.get_by_label_contains("Not shown yet: OpenStreetMap");
    assert!(app(&mut window).settings().basemaps.is_empty());

    click(&mut window, "Show it");
    wait(&mut window, "the basemap", is_quiet);
    assert!(is_complete(&mut window));
    window.get_by_label(CREDIT);
    assert!(!app(&mut window).project_has_changes());
    let settings = app(&mut window).settings();
    assert_eq!(settings.basemaps, ["openstreetmap"]);

    // From then on it shows at once.
    let mut window = super::window();
    app(&mut window).use_settings(settings);
    serve(&mut window, &server);
    app(&mut window).waiting.push_back(project);
    wait(&mut window, "the project", is_quiet);
    assert!(
        window
            .query_by_label_contains("This project shows")
            .is_none()
    );
    assert!(is_complete(&mut window));
}

#[test]
fn a_service_that_the_user_adds_is_kept_with_its_key_which_projects_leave_out() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let server = TileServer::of_tiles();
    let mut window = open(&[&path]);
    click(&mut window, "More for the panel Layers");
    click(&mut window, "Add a basemap");
    click(&mut window, "Another service...");
    write_in(&mut window, "Name:", "Town map");
    write_in(&mut window, "Address:", &server.address);
    click(&mut window, "Add the basemap");
    window.get_by_label_contains("Not added: the address of a service needs {z}");
    assert_eq!(layers(&mut window), ["map"]);
    let address = format!("{}?key=secret", server.url());
    write_in(&mut window, "Address:", &address);
    write_in(&mut window, "Credit:", "© the town");
    click(&mut window, "Add the basemap");
    wait(&mut window, "the basemap", is_quiet);
    assert_eq!(layers(&mut window), ["map", "Town map"]);
    assert!(is_complete(&mut window));
    window.get_by_label("© the town");
    let requests = server.requests();
    assert!(requests.iter().all(|it| it.path.ends_with("?key=secret")));

    let project = folder.path().join("town.geotiffy");
    let (context, chosen) = (window.ctx.clone(), project.clone());
    app(&mut window).save_project_with(None, &context, move || Ok(Some((chosen, false))));
    wait(&mut window, "the project", is_quiet);
    let written = fs::read_to_string(&project).unwrap();
    assert!(written.contains("Town map") && !written.contains("secret"));
    let settings = app(&mut window).settings();
    assert_eq!(settings.services[0].address, address);

    // This computer knows it.
    let open_with = |settings: Settings| {
        let mut window = super::window();
        app(&mut window).use_settings(settings);
        app(&mut window).waiting.push_back(project.clone());
        wait(&mut window, "the project", is_quiet);
        window
    };
    let mut window = open_with(settings);
    assert!(is_complete(&mut window));
    assert!(!app(&mut window).project_has_changes());

    // Another one does not, and connects only when its user adds it.
    let asked = server.requests().len();
    let mut window = open_with(Settings::default());
    window.run_steps(5);
    window.get_by_label_contains("this computer does not know it");
    assert_eq!(server.requests().len(), asked);
    click(&mut window, "Add this service");
    let name = window.get_by_role_and_label(egui::Role::TextInput, "Name:");
    assert_eq!(name.value().unwrap(), "Town map");
    let filled_in = window.get_by_role_and_label(egui::Role::TextInput, "Address:");
    assert_eq!(filled_in.value().unwrap(), server.url());
    write_in(&mut window, "Address:", &address);
    click(&mut window, "Add the basemap");
    wait(&mut window, "the basemap", is_quiet);
    assert_eq!(layers(&mut window), ["map", "Town map"]);
    assert!(is_complete(&mut window));
    assert!(!app(&mut window).project_has_changes());

    // Once it is removed from the list, nothing is asked of it any more.
    click(&mut window, "More for the panel Layers");
    click(&mut window, "Add a basemap");
    click(&mut window, "Another service...");
    click(&mut window, "Remove Town map");
    window.run_steps(2);
    window.get_by_label_contains("this computer does not know it");
    assert!(app(&mut window).settings().services.is_empty());
}

#[test]
fn tiles_that_cannot_be_had_are_named_and_not_asked_for_again_at_once() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let is_up = Arc::new(AtomicBool::new(false));
    let up = is_up.clone();
    let server = TileServer::start(move |request| {
        let (level, x, y) = request.tile().unwrap();
        match up.load(Ordering::SeqCst) {
            true => Reply::new(200, tile_png(level, x, y)),
            false => Reply::new(500, Vec::new()),
        }
    });
    let mut window = open(&[&path]);
    serve(&mut window, &server);
    add(&mut window, "OpenStreetMap");
    window.get_by_label_contains("Part of it is missing: cannot download tile");
    let asked = server.requests().len();
    for _ in 0..20 {
        window.step();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(server.requests().len(), asked);

    is_up.store(true, Ordering::SeqCst);
    click(&mut window, "Try again");
    wait(&mut window, "the basemap", is_quiet);
    assert!(is_complete(&mut window));
    assert!(
        window
            .query_by_label_contains("Part of it is missing")
            .is_none()
    );
}

#[test]
fn a_saved_picture_shows_the_basemap_at_the_level_of_the_window_with_its_credit() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let server = TileServer::of_tiles();
    let mut window = open(&[&path]);
    serve(&mut window, &server);
    let corner = |window: &mut Window, name: &str| {
        let order = app(window).order(1.0).unwrap();
        let picture = folder.path().join(name);
        let message = saving::save(&order, &picture, false).unwrap();
        let decoder = png::Decoder::new(std::io::BufReader::new(fs::File::open(picture).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        let credits = &reader.info().utf8_text;
        let credits: Vec<String> = (credits.iter())
            .map(|chunk| chunk.get_text().unwrap())
            .collect();
        (message, pixels[3], credits)
    };
    let (message, opacity, credits) = corner(&mut window, "without.png");
    assert!(!message.contains("credit") && credits.is_empty());
    assert_eq!(opacity, 0);

    add(&mut window, "OpenStreetMap");
    let level = |server: &TileServer| -> Vec<u8> {
        let requests = server.requests();
        let mut levels: Vec<u8> = requests.iter().map(|it| it.tile().unwrap().0).collect();
        levels.dedup();
        levels
    };
    let seen = level(&server);
    assert_eq!(seen.len(), 1);
    let (message, opacity, credits) = corner(&mut window, "with.png");
    assert!(
        message.contains(&format!("credit \"{CREDIT}\"")) && !message.contains("missing"),
        "{message}"
    );
    assert_eq!((opacity, credits), (255, vec![CREDIT.to_owned()]));
    assert_eq!(level(&server), seen);

    // A basemap that is not shown is not in the picture either.
    click(&mut window, "Show OpenStreetMap");
    let (_, opacity, credits) = corner(&mut window, "hidden.png");
    assert!(opacity == 0 && credits.is_empty());
}

#[test]
fn a_basemap_in_a_hidden_place_of_a_project_is_not_asked_about() {
    let service = Service::find("sentinel-2-cloudless").unwrap();
    let mut window = window();
    let project = |is_visible| Project {
        crs: None,
        view: None,
        layers: vec![ProjectLayer {
            name: "Below".into(),
            is_visible,
            opacity: 1.0,
            content: LayerContent::Basemap(service.clone()),
        }],
    };
    let is_asked = |window: &mut Window, project: &Project| {
        app(window).ask_about_basemaps_of(project);
        window.run_steps(3);
        let asked = window.query_by_label_contains("a basemap of Sentinel-2");
        asked.is_some()
    };
    assert!(!is_asked(&mut window, &project(false)));
    assert!(is_asked(&mut window, &project(true)));
    // The answer "no" of pressing Escape.
    window.key_press(Key::Escape);
    window.run_steps(3);
    assert!(app(&mut window).settings().basemaps.is_empty());
    assert!(
        window
            .query_by_label_contains("a basemap of Sentinel-2")
            .is_none()
    );
}

#[test]
fn a_project_is_named_after_its_lowest_raster_and_not_after_a_basemap() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    let service = Service::find("openstreetmap").unwrap();
    let state = app(&mut window);
    let data = LayerData::Basemap(Box::new(BasemapLayer { service }));
    let layer = state.map.add("OpenStreetMap", data);
    state.map.move_to(layer, 1);
    assert_eq!(state.suggested_project_name(), "map");
}

#[test]
fn a_basemap_is_drawn_at_its_place_between_the_rasters() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let server = TileServer::of_tiles();
    let mut window = open(&[&path]);
    serve(&mut window, &server);
    add(&mut window, "OpenStreetMap");
    // For each picture on the map, from the bottom up, whether it is a basemap.
    let drawn = |window: &mut Window| {
        window.run_steps(3);
        let clip = app(window).canvas;
        let shapes = window.output().shapes.iter();
        let mut kinds: Vec<bool> = shapes
            .filter(|it| it.clip_rect == clip)
            .filter_map(|it| match &it.shape {
                Shape::Vec(shapes) => {
                    (shapes.iter().any(|it| matches!(it, Shape::Mesh(_)))).then_some(true)
                }
                Shape::Mesh(_) => Some(false),
                Shape::Rect(rect) => rect.brush.is_some().then_some(false),
                _ => None,
            })
            .collect();
        kinds.dedup();
        kinds
    };
    assert_eq!(drawn(&mut window), [true, false]);
    click(&mut window, "More for OpenStreetMap");
    click(&mut window, "Move up");
    assert_eq!(drawn(&mut window), [false, true]);
}

#[test]
fn messages_do_not_cover_the_credit_of_a_basemap() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let server = TileServer::of_tiles();
    let mut window = open(&[&path]);
    serve(&mut window, &server);
    let credit = "Pictures by a town with a long name and many helpers. ".repeat(4);
    app(&mut window).basemaps.listed[0].credit = credit.clone();
    app(&mut window).messages.push("Saved the map.".repeat(20));
    add(&mut window, "OpenStreetMap");
    window.run_steps(3);
    let credit = window.get_by_label(&credit).rect();
    let message = window.get_by_label_contains("Saved the map.").rect();
    // Beside each other there is no room.
    assert!(credit.left() < message.right());
    assert!(message.bottom() < credit.top(), "{message:?} {credit:?}");
}
