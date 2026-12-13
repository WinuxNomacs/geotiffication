use std::fs;
use std::sync::Arc;
use std::thread;
use std::time::{Instant, SystemTime};

use eframe::egui::{Modifiers, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use tempfile::TempDir;

use super::panels::Place;
use super::*;

/// The app is made in the first frame, since its threads need the context of the window.
type Window = Harness<'static, Option<App>>;

fn window() -> Window {
    let mut window = Harness::builder()
        .with_size([1000.0, 700.0])
        .build_ui_state(
            |ui, app: &mut Option<App>| {
                let context = ui.ctx().clone();
                app.get_or_insert_with(|| App::new(&context)).show(ui, None);
            },
            None,
        );
    window.step();
    window
}

fn app(window: &mut Window) -> &mut App {
    window.state_mut().as_mut().unwrap()
}

/// Runs the window until something has come about.
fn wait(window: &mut Window, what: &str, is_done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        window.step();
        if is_done(window.state().as_ref().unwrap()) {
            window.step();
            return;
        }
        assert!(Instant::now() < deadline, "still waiting for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn is_quiet(app: &App) -> bool {
    app.opening.is_none()
        && app.waiting.is_empty()
        && app.reloading.is_empty()
        && app.moving.is_none()
        && app.building.is_none()
        && app.to_build.is_empty()
        && app.reader.is_idle()
}

fn open(files: &[&Path]) -> Window {
    let mut window = window();
    let files = files.iter().map(|file| file.to_path_buf());
    app(&mut window).waiting.extend(files);
    wait(&mut window, "the files", is_quiet);
    window
}

fn file(write: impl FnOnce(&Path)) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("map.tif");
    write(&path);
    (folder, path)
}

fn names(folder: &TempDir) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn layers(window: &mut Window) -> Vec<String> {
    let layers = app(window).map.layers().iter();
    layers.map(|layer| layer.name.clone()).collect()
}

fn click(window: &mut Window, label: &str) {
    window.get_by_label(label).click();
    // A menu shows only in the frame after the one it is measured in.
    window.run_steps(4);
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        Err("the app reads files by their path".into())
    }
}

#[test]
fn an_empty_window_says_what_to_do() {
    let window = window();
    window.get_by_label("Drop GeoTIFF files here, or choose Open");
    window.get_by_label("No layers yet.");
}

#[test]
fn an_opened_file_is_shown_whole_with_its_description() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    window.get_by_label("300 x 200 pixels, 1 band, WGS 84 / UTM zone 31N");
    let app = app(&mut window);
    assert!(app.tiles.count() > 0);
    let view = app.view.unwrap().area(app.canvas);
    let extent = app.everything().unwrap();
    assert!(view.west < extent.west && view.east > extent.east);
    assert!(view.south < extent.south && view.north > extent.north);
}

#[test]
fn every_dropped_file_becomes_a_layer_on_top() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write(&at("heights.tif"), "ZSTD");
    test_files::write_world(&at("world.tif"));
    let mut window = open(&[&at("heights.tif")]);
    let view = app(&mut window).view;
    for name in ["missing.tif", "world.tif"] {
        let file = Arc::new(Dropped(at(name)));
        window.input_mut().dropped_files.push(file);
    }
    wait(&mut window, "the dropped files", is_quiet);
    assert_eq!(layers(&mut window), ["world", "heights"]);
    window.get_by_label_contains("missing.tif");
    let app = app(&mut window);
    assert_eq!(app.map.crs.as_ref().unwrap().epsg, Some(32631));
    assert_eq!(app.view, view);
    click(&mut window, "Close");
    assert!(window.query_by_label_contains("missing.tif").is_none());
}

#[test]
fn a_thread_that_dies_is_reported_instead_of_loading_for_ever() {
    let mut window = window();
    let context = window.ctx.clone();
    let job = Job::start(&context, || panic!("on purpose"));
    app(&mut window).opening = Some(("lost.tif".into(), job));
    wait(&mut window, "the message", |app| !app.messages.is_empty());
    window.get_by_label("Opening lost.tif stopped unexpectedly");
}

#[test]
fn a_damaged_part_is_marked_and_explained_while_the_rest_is_shown() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write(&at("good.tif"), "DEFLATE");
    test_files::write(&at("bad.tif"), "DEFLATE");
    test_files::damage_pixels(&at("bad.tif"));
    let mut window = open(&[&at("bad.tif"), &at("good.tif")]);
    window.get_by_label_contains("Part of it cannot be read");
    assert_eq!(layers(&mut window), ["good", "bad"]);

    test_files::write(&at("repaired.tif"), "DEFLATE");
    let bad = app(&mut window).map.layers()[1].id();
    app(&mut window).reader.set_source(bad, None);
    wait(&mut window, "the file to be closed", |app| {
        app.reader.closer().close(bad, Duration::ZERO)
    });
    fs::rename(at("repaired.tif"), at("bad.tif")).unwrap();
    click(&mut window, "Reload");
    wait(&mut window, "the repaired file", is_quiet);
    assert!(window.query_by_label_contains("cannot be read").is_none());
}

#[test]
fn a_file_that_disappears_leaves_the_other_layers() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write(&at("stays.tif"), "ZSTD");
    test_files::write(&at("goes.tif"), "ZSTD");
    let mut window = open(&[&at("stays.tif"), &at("goes.tif")]);
    let goes = app(&mut window).map.layers()[0].id();
    app(&mut window).reader.set_source(goes, None);
    wait(&mut window, "the file to be closed", |app| {
        app.reader.closer().close(goes, Duration::ZERO)
    });
    fs::remove_file(at("goes.tif")).unwrap();
    app(&mut window).tiles.clear();
    app(&mut window).read_anew(goes);
    wait(&mut window, "the problem", |app| {
        app.shown[&goes].problem.is_some() && is_quiet(app)
    });
    window.get_by_label_contains("cannot open");
    assert!(app(&mut window).tiles.count() > 0);
    click(&mut window, "Reload");
    wait(&mut window, "the answer", is_quiet);
    window.get_by_label_contains("cannot open");
}

#[test]
fn a_large_file_gets_overviews_without_being_asked_for_them() {
    let (folder, path) = file(test_files::write_survey);
    let mut window = open(&[&path]);
    assert_eq!(names(&folder), ["map.tif", "map.tif.ovr"]);
    let app = app(&mut window);
    let shown = app.shown.values().next().unwrap();
    assert!(matches!(shown.overviews, Overviews::Fine));
    assert!(app.messages.is_empty() && shown.problem.is_none());
}

#[test]
fn closing_the_window_while_overviews_are_built_leaves_no_trace() {
    let (folder, path) = file(test_files::write_survey);
    let mut window = window();
    app(&mut window).waiting.push_back(path);
    wait(&mut window, "the first overviews", |app| {
        app.building
            .as_ref()
            .is_some_and(|build| build.progress() > 0.0)
    });
    app(&mut window).close();
    assert_eq!(names(&folder), ["map.tif"]);
}

#[test]
fn stopped_overviews_can_be_built_after_all() {
    let (folder, path) = file(test_files::write_survey);
    let mut window = window();
    app(&mut window).waiting.push_back(path);
    wait(&mut window, "the first overviews", |app| {
        app.building.is_some()
    });
    click(&mut window, "Stop");
    wait(&mut window, "the end", is_quiet);
    window.get_by_label_contains("building them was stopped");
    assert_eq!(names(&folder), ["map.tif"]);
    click(&mut window, "Build overviews");
    wait(&mut window, "the overviews", is_quiet);
    assert_eq!(names(&folder), ["map.tif", "map.tif.ovr"]);
    assert!(window.query_by_label_contains("overviews").is_none());
}

/// Windows refuses to replace a file that is open, so the threads have to let go of it first.
#[test]
fn old_overviews_are_pointed_out_and_replaced_on_request() {
    let (folder, path) = file(test_files::write_survey);
    app(&mut open(&[&path])).close();
    let overviews = folder.path().join("map.tif.ovr");
    let an_hour_ago = SystemTime::now() - Duration::from_secs(3600);
    let file = fs::File::options().write(true).open(&overviews).unwrap();
    file.set_modified(an_hour_ago).unwrap();
    drop(file);

    let mut window = open(&[&path]);
    window.get_by_label_contains("has changed since its overviews were built");
    click(&mut window, "Build them again");
    wait(&mut window, "the overviews", is_quiet);
    assert!(window.query_by_label_contains("overviews").is_none());
    let changed = fs::metadata(&overviews).unwrap().modified().unwrap();
    assert!(changed > an_hour_ago + Duration::from_secs(60));
}

#[test]
fn the_map_can_take_another_coordinate_system() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    let before = app(&mut window).view.unwrap();
    click(&mut window, "Coordinate system of the map");
    click(&mut window, "Use");
    window.get_by_label_contains("A code is a number");
    window.get_by_label("EPSG code:").focus();
    window.step();
    window.get_by_role(egui::Role::TextInput).type_text("3857");
    window.step();
    click(&mut window, "Use");
    wait(&mut window, "the new system", is_quiet);
    let app = app(&mut window);
    assert_eq!(app.map.crs.as_ref().unwrap().epsg, Some(3857));
    let after = app.view.unwrap();
    assert!((after.centre.0 - 333_958.0).abs() < 5000.0, "{after:?}");
    // Mercator stretches by 1 / cos(45 degrees) there.
    let stretched = after.scale / before.scale;
    assert!((stretched - 1.414).abs() < 0.01, "{stretched}");
    assert!(app.tiles.count() > 0);
    assert!(app.shown.values().all(|shown| shown.problem.is_none()));
}

#[test]
fn a_layer_that_the_map_cannot_hold_says_so() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write_world(&at("world.tif"));
    test_files::write(&at("nowhere.tif"), "ZSTD");
    test_files::move_to_nowhere(&at("nowhere.tif"));
    let mut window = open(&[&at("world.tif"), &at("nowhere.tif")]);
    window.get_by_label_contains("cannot be shown in the coordinate system of the map");
    assert!(app(&mut window).view.unwrap().scale < 10.0);
}

#[test]
fn layers_can_be_moved_renamed_hidden_and_removed() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write(&at("one.tif"), "ZSTD");
    test_files::write(&at("two.tif"), "ZSTD");
    let mut window = open(&[&at("one.tif"), &at("two.tif")]);
    assert_eq!(layers(&mut window), ["two", "one"]);
    click(&mut window, "More for two");
    click(&mut window, "Move down");
    assert_eq!(layers(&mut window), ["one", "two"]);

    click(&mut window, "More for two");
    click(&mut window, "Rename");
    window.step();
    let field = window.get_by_role(egui::Role::TextInput);
    assert_eq!(field.value().as_deref(), Some("two"));
    window.key_press_modifiers(Modifiers::COMMAND, Key::A);
    window.step();
    window
        .get_by_role(egui::Role::TextInput)
        .type_text("slopes");
    window.step();
    window.key_press(Key::Enter);
    window.step();
    assert_eq!(layers(&mut window), ["one", "slopes"]);

    click(&mut window, "Show slopes");
    assert!(!app(&mut window).map.layers()[1].is_visible);
    for name in ["one", "slopes"] {
        click(&mut window, &format!("More for {name}"));
        click(&mut window, "Remove from the map");
    }
    assert!(layers(&mut window).is_empty());
    wait(&mut window, "the files to be closed", |app| {
        app.reader.is_idle()
    });
    window.get_by_label("Drop GeoTIFF files here, or choose Open");
    fs::remove_file(at("one.tif")).unwrap();
}

#[test]
fn the_map_is_dragged_and_comes_back() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    let before = app(&mut window).view.unwrap();
    let middle = app(&mut window).canvas.center();
    window.drag_at(middle);
    window.step();
    window.hover_at(middle + vec2(60.0, 0.0));
    window.step();
    window.hover_at(middle + vec2(100.0, 0.0));
    window.step();
    window.drop_at(middle + vec2(100.0, 0.0));
    window.step();
    let moved = app(&mut window).view.unwrap();
    let by = (before.centre.0 - moved.centre.0) / before.scale;
    assert!((by - 100.0).abs() < 1.0, "{by}");
    click(&mut window, "Back");
    assert_eq!(app(&mut window).view, Some(before));
    click(&mut window, "Forward");
    assert_eq!(app(&mut window).view, Some(moved));
    click(&mut window, "Actual size");
    assert_eq!(app(&mut window).view.unwrap().scale, 10.0);
}

#[test]
fn panels_start_on_the_left_and_can_float_and_dock_on_the_right() {
    let mut window = window();
    // A window that floats has the same name as its title.
    let title = |window: &Window, label: &str| {
        let title = window.get_by_role_and_label(egui::Role::Label, label);
        title.rect()
    };
    let left = |window: &Window, label| title(window, label).left();
    let top = |window: &Window, label| title(window, label).top();
    assert!(left(&window, "Layers") < 100.0 && left(&window, "Results") < 100.0);
    assert!(top(&window, "Results") > top(&window, "Layers"));

    click(&mut window, "Move the panel Results");
    click(&mut window, "Dock on the right");
    assert!(left(&window, "Results") > 600.0);

    let title = window.get_by_label("Layers").rect().center();
    window.drag_at(title);
    window.step();
    window.drop_at(title);
    window.step();
    assert_eq!(app(&mut window).panels[0].place, Place::Left);

    let title = window.get_by_label("Layers").rect().center();
    window.drag_at(title);
    window.step();
    for x in [300.0, 400.0, 500.0] {
        window.hover_at(pos2(x, 300.0));
        // A panel is drawn in its new place in the frame after.
        window.run_steps(2);
    }
    assert!(matches!(
        app(&mut window).panels[0].place,
        Place::Floating(_)
    ));
    assert!((left(&window, "Layers") - 500.0).abs() < 100.0);
    window.hover_at(pos2(5.0, 300.0));
    window.step();
    window.drop_at(pos2(5.0, 300.0));
    window.step();
    assert_eq!(app(&mut window).panels[0].place, Place::Left);
}
