use std::fs;
use std::sync::Arc;
use std::thread;
use std::time::{Instant, SystemTime};

use eframe::egui::{Modifiers, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use tempfile::TempDir;

use geotiffy_core::Colours;

use super::panels::Place;
use super::*;

mod editing;

/// The app is made in the first frame, since its threads need the context of the window.
type Window = Harness<'static, Option<App>>;

fn window() -> Window {
    let mut window = Harness::builder()
        .with_size([1000.0, 700.0])
        .with_step_dt(1.0 / 60.0)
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
        thread::sleep(Duration::from_millis(15));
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
        && app.saving.is_none()
        && app.finding.is_none()
        && app.to_find.is_empty()
        && app.saving_files.is_empty()
        && app.fetching_styles.is_empty()
        && app.choosing_polygons.is_none()
        && app.loading_table.is_none()
        && app.editing.is_idle()
        && app.exporting.making.is_idle()
        && app.analysing.is_idle()
        && !app.identified.as_ref().is_some_and(Identified::is_waiting)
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
    window.get_by_label("Drop raster files here, or choose Open");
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
            .is_some_and(|build| build.progress.done() > 0.0)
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
    window.get_by_label("Drop raster files here, or choose Open");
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
    // A movement counts as ended after a moment.
    window.run_steps(30);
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

/// Clicks on the map, so many points to the right of its middle and below it. A pause keeps it from being a double-click.
fn click_map(window: &mut Window, x: f32, y: f32) -> (f64, f64) {
    window.run_steps(30);
    let place = app(window).canvas.center() + vec2(x, y);
    window.hover_at(place);
    window.step();
    window.drag_at(place);
    window.step();
    window.drop_at(place);
    window.run_steps(2);
    let app = app(window);
    app.view.unwrap().to_map(app.canvas, place)
}

#[test]
fn a_click_shows_the_values_of_every_visible_layer_there() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write(&at("heights.tif"), "ZSTD");
    test_files::write_world(&at("world.tif"));
    let mut window = open(&[&at("heights.tif"), &at("world.tif")]);
    window.get_by_label("Click on the map to see the values there.");
    let (x, y) = click_map(&mut window, 40.0, -30.0);
    wait(&mut window, "the values", is_quiet);
    let (column, row) = ((x - 500_000.0) / 10.0, (4_983_000.0 - y) / 10.0);
    let (column, row) = (column as usize, row as usize);
    window.get_by_label(&test_files::value(column, row).to_string());
    window.get_by_label(&format!("Column {column}, row {row}"));
    // That of the world, and once more in its legend.
    assert_eq!(window.query_all_by_label("100").count(), 2);
    window.get_by_label("Column 183, row 45");

    click(&mut window, "Show world");
    click_map(&mut window, 40.0, -30.0);
    wait(&mut window, "the values", is_quiet);
    assert_eq!(window.query_all_by_label("100").count(), 1);
    click_map(&mut window, -350.0, 0.0);
    wait(&mut window, "the values", is_quiet);
    window.get_by_label("No layer here.");
    window.key_press(Key::Escape);
    window.run_steps(2);
    window.get_by_label("Click on the map to see the values there.");
}

#[test]
fn values_that_cannot_be_read_say_why_beside_those_that_can() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write(&at("good.tif"), "ZSTD");
    test_files::write(&at("gone.tif"), "ZSTD");
    let mut window = open(&[&at("good.tif"), &at("gone.tif")]);
    let gone = app(&mut window).map.layers()[0].id();
    app(&mut window).shown.get_mut(&gone).unwrap().file = LayerFile::new(at("nothing.tif"));
    click_map(&mut window, 0.0, 0.0);
    wait(&mut window, "the values", is_quiet);
    window.get_by_label_contains("cannot open");
    window.get_by_label("Band 1");
}

#[test]
fn a_line_is_measured_while_it_is_drawn_and_survives_another_coordinate_system() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    let length = |window: &mut Window| {
        window.run_steps(2);
        app(window).measured.as_ref().unwrap().whole.unwrap().value
    };
    click(&mut window, "Measure length");
    let scale = app(&mut window).view.unwrap().scale;
    click_map(&mut window, 0.0, 0.0);
    assert_eq!(length(&mut window), 0.0);
    // Where the pointer is counts before it is clicked.
    let middle = app(&mut window).canvas.center();
    window.hover_at(middle + vec2(0.0, 80.0));
    window.step();
    let expected = 80.0 * scale / 0.9996;
    let measured = length(&mut window);
    assert!(
        (measured - expected).abs() < expected * 1e-3,
        "{measured}, {expected}"
    );

    click_map(&mut window, 100.0, 0.0);
    // A double-click sets one more place and ends the line.
    let last = middle + vec2(100.0, 100.0);
    window.run_steps(30);
    window.hover_at(last);
    window.step();
    for _ in 0..2 {
        window.drag_at(last);
        window.step();
        window.drop_at(last);
        window.step();
    }
    window.hover_at(middle - vec2(100.0, 100.0));
    window.step();
    let expected = 200.0 * scale / 0.9996;
    let measured = length(&mut window);
    assert!(
        (measured - expected).abs() < expected * 1e-3,
        "{measured}, {expected}"
    );
    assert!(app(&mut window).identified.is_none());

    let context = window.ctx.clone();
    app(&mut window).change_crs(Crs::from_epsg(3857).unwrap(), &context);
    wait(&mut window, "the new system", is_quiet);
    let moved = length(&mut window);
    assert!((moved - measured).abs() < 0.01, "{moved}, {measured}");

    // Without the last place, up to the pointer, which is on the one before it.
    window.key_press(Key::Backspace);
    window.hover_at(middle + vec2(100.0, 0.0));
    let shorter = length(&mut window);
    assert!(
        (shorter / measured - 0.5).abs() < 0.05,
        "{shorter}, {measured}"
    );
    window.key_press(Key::Escape);
    window.run_steps(2);
    assert_eq!(length(&mut window), 0.0);
    window.key_press(Key::Escape);
    window.run_steps(2);
    assert!(app(&mut window).measuring.is_none());
}

#[test]
fn an_area_is_measured_and_an_outline_that_crosses_itself_is_pointed_out() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    click(&mut window, "Measure area");
    let scale = app(&mut window).view.unwrap().scale;
    for (x, y) in [(0.0, 0.0), (100.0, 0.0), (100.0, 50.0), (0.0, 50.0)] {
        click_map(&mut window, x, y);
    }
    window.key_press(Key::Enter);
    window.run_steps(2);
    let area = app(&mut window).measured.as_ref().unwrap().whole.unwrap();
    let expected = 5000.0 * scale * scale / 0.9996_f64.powi(2);
    assert!(
        (area.value - expected).abs() < expected * 1e-3,
        "{area:?}, {expected}"
    );
    assert!(window.query_by_label_contains("crosses itself").is_none());
    for (x, y) in [(0.0, 0.0), (100.0, 0.0), (0.0, 50.0), (100.0, 50.0)] {
        click_map(&mut window, x, y);
    }
    window.get_by_label_contains("crosses itself");
    click(&mut window, "Measure area");
    assert!(app(&mut window).measuring.is_none());
}

#[test]
fn the_bar_below_the_map_says_where_the_pointer_is() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    let middle = app(&mut window).canvas.center();
    window.hover_at(middle);
    window.run_steps(2);
    window.get_by_label_contains("501500");
    window.get_by_label_contains("° N, 3.01");
    let scale = app(&mut window).view.unwrap().scale / 0.9996 * 96.0 / 0.0254;
    let shown = window.get_by_label_contains("1:").value().unwrap();
    let shown: f64 = shown[2..].parse().unwrap();
    assert!((shown / scale - 1.0).abs() < 0.01, "{shown}, {scale}");
}

#[test]
fn the_map_is_saved_as_it_is_seen() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write(&at("heights.tif"), "ZSTD");
    test_files::write_world(&at("world.tif"));
    let mut window = open(&[&at("heights.tif"), &at("world.tif")]);
    let order = app(&mut window).order(1.0).unwrap();
    let canvas = app(&mut window).canvas.size();
    let message = saving::save(&order, &at("map.png"), false).unwrap();
    let size = format!("{:.0} x {:.0} pixels", canvas.x, canvas.y);
    assert!(
        message.contains(&size) && !message.contains("rough"),
        "{message}"
    );
    let bytes = fs::read(at("map.png")).unwrap();
    assert!(bytes.starts_with(b"\x89PNG"));
    // The same view again, without the world on top.
    click(&mut window, "Show world");
    let order = app(&mut window).order(1.0).unwrap();
    assert_eq!(order.layers.len(), 1);
    saving::save(&order, &at("map.png"), true).unwrap();
    assert!(fs::read(at("map.png")).unwrap() != bytes);

    let problem = saving::save(&order, &at("no folder/map.png"), false).unwrap_err();
    assert!(problem.contains("no folder"), "{problem}");
    assert!(saving::save(&order, &at("heights.tif"), true).is_err());
    fs::rename(at("world.tif"), at("moved.tif")).unwrap_or_default();
    let mut order = order;
    order.layers[0].file = LayerFile::new(at("gone.tif"));
    assert!(saving::save(&order, &at("other.png"), false).is_err());
    assert!(!at("other.png").exists());
}

#[test]
fn closing_the_window_waits_for_a_picture_that_is_being_written() {
    let mut window = window();
    let context = window.ctx.clone();
    let is_done = Arc::new(AtomicBool::new(false));
    let done = is_done.clone();
    let job = Job::start(&context, move || {
        thread::sleep(Duration::from_millis(300));
        done.store(true, Ordering::Relaxed);
        Ok(None)
    });
    let is_writing = Arc::new(AtomicBool::new(true));
    app(&mut window).saving = Some(Saving { job, is_writing });
    app(&mut window).close();
    assert!(is_done.load(Ordering::Relaxed));
}

fn style(window: &mut Window, place: usize) -> Style {
    let app = app(window);
    let layer = app.map.layers()[place].id();
    app.style(layer).unwrap().clone()
}

fn range(window: &mut Window, channel: usize) -> (f64, f64) {
    let range = style(window, 0).channels()[channel].range.unwrap();
    (range.low(), range.high())
}

/// Opens the list behind a label and chooses from it.
fn choose(window: &mut Window, list: &str, entry: &str) {
    let list = window.get_by_role_and_label(egui::Role::ComboBox, list);
    list.click();
    window.run_steps(4);
    window
        .get_by_role_and_label(egui::Role::Button, entry)
        .click();
    window.run_steps(2);
    wait(window, "the style", is_quiet);
}

fn type_into(window: &mut Window, field: usize, text: &str) {
    let fields: Vec<_> = window.get_all_by_role(egui::Role::TextInput).collect();
    fields[field].focus();
    window.step();
    window.key_press_modifiers(Modifiers::COMMAND, Key::A);
    window.step();
    let fields: Vec<_> = window.get_all_by_role(egui::Role::TextInput).collect();
    fields[field].type_text(text);
    window.step();
    window.key_press(Key::Enter);
    window.run_steps(2);
    wait(window, "the style", is_quiet);
}

/// The colour of the top layer in the middle of the map.
fn colour(window: &mut Window) -> [u8; 4] {
    let order = app(window).order(1.0).unwrap();
    let part = order.layers.last().unwrap();
    let raster = part.file.open_to_draw().unwrap();
    let raster = geotiffy_core::PlacedRaster::new(raster, order.map.as_ref()).unwrap();
    let (width, height) = (order.width, order.height);
    let drawing = raster.draw(&part.style, order.area, width, height).unwrap();
    drawing.picture.rgba.as_chunks().0[height / 2 * width + width / 2]
}

#[test]
fn the_panel_for_the_style_opens_from_a_layer_and_can_be_closed() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    assert!(window.query_by_label("Layer:").is_none());
    click(&mut window, "More for map");
    click(&mut window, "Style");
    let label = window.get_by_role_and_label(egui::Role::Label, "Layer:");
    assert!(label.rect().left() > 600.0);
    click(&mut window, "Close the panel Style");
    assert!(window.query_by_label("Layer:").is_none());
}

#[test]
fn a_band_gets_the_colours_and_the_range_that_are_chosen() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    let tiles_before = app(&mut window).tiles.count();
    let files_before = app(&mut window).shown.values().next().unwrap().version.file;
    click(&mut window, "More for map");
    click(&mut window, "Style");
    let usual = range(&mut window, 0);
    let highest = f64::from(test_files::value(
        test_files::WIDTH - 1,
        test_files::HEIGHT - 1,
    ));
    assert!(usual.0 > 0.0 && usual.1 < highest, "{usual:?}");

    choose(&mut window, "Range:", "Lowest to highest");
    assert_eq!(range(&mut window, 0), (0.0, highest));
    let grey = colour(&mut window);
    assert!(grey[0] == grey[1] && grey[1] == grey[2], "{grey:?}");
    choose(&mut window, "Colours:", "viridis");
    let colourful = colour(&mut window);
    assert!(colourful[0] != colourful[1], "{colourful:?}");
    click(&mut window, "The other way round");
    wait(&mut window, "the tiles", is_quiet);
    assert!(colour(&mut window) != colourful);

    let app = app(&mut window);
    let shown = app.shown.values().next().unwrap();
    assert_eq!(
        shown.version.file, files_before,
        "the file was opened again"
    );
    assert!(app.tiles.count() >= tiles_before && shown.problem.is_none());
}

#[test]
fn a_typed_range_counts_once_it_makes_sense() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    click(&mut window, "More for map");
    click(&mut window, "Style");
    let before = range(&mut window, 0);
    type_into(&mut window, 0, "1000");
    window.get_by_label("The first value has to be the lower one.");
    assert_eq!(range(&mut window, 0), before);
    type_into(&mut window, 1, "many");
    window.get_by_label_contains("Both have to be numbers");
    assert_eq!(range(&mut window, 0), before);
    type_into(&mut window, 1, "2000.5");
    assert_eq!(range(&mut window, 0), (1000.0, 2000.5));
    assert!(window.query_by_label_contains("have to be").is_none());
    assert_eq!(
        style(&mut window, 0).channels()[0].rule,
        geotiffy_core::Rule::Typed
    );
    // It survives loading the file again.
    let layer = app(&mut window).map.layers()[0].id();
    let context = window.ctx.clone();
    app(&mut window).reload(layer, &context);
    wait(&mut window, "the file", is_quiet);
    assert_eq!(range(&mut window, 0), (1000.0, 2000.5));
}

#[test]
fn a_range_from_the_view_stays_until_it_is_asked_for_again() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    click(&mut window, "More for map");
    click(&mut window, "Style");
    choose(&mut window, "Range:", "Lowest to highest");
    let whole = range(&mut window, 0);
    click(&mut window, "Actual size");
    app(&mut window).view.as_mut().unwrap().scale /= 10.0;
    click(&mut window, "In what the map shows");
    wait(&mut window, "the range", is_quiet);
    let seen = range(&mut window, 0);
    assert!(seen.0 > whole.0 && seen.1 < whole.1, "{seen:?}");
    app(&mut window).view.as_mut().unwrap().centre.0 += 300.0;
    window.run_steps(3);
    wait(&mut window, "the tiles", is_quiet);
    assert_eq!(range(&mut window, 0), seen);
    click(&mut window, "Look again");
    wait(&mut window, "the range", is_quiet);
    assert!(range(&mut window, 0).0 > seen.0);

    app(&mut window).view.as_mut().unwrap().centre.0 += 1e6;
    window.run_steps(2);
    click(&mut window, "Look again");
    wait(&mut window, "the range", is_quiet);
    window.get_by_label_contains("no pixels with data of this layer");
}

#[test]
fn a_satellite_image_opens_in_colour_and_can_show_other_bands() {
    let (_folder, path) = file(test_files::write_satellite);
    let mut window = open(&[&path]);
    window.get_by_label("Bands 3, 2 and 1 as red, green and blue");
    click(&mut window, "More for map");
    click(&mut window, "Style");
    choose(&mut window, "Red:", "4: NIR");
    window.get_by_label("Bands 4, 2 and 1 as red, green and blue");
    assert!((range(&mut window, 0).0 - 4005.98).abs() < 1e-6);
    assert!((range(&mut window, 1).0 - 2005.98).abs() < 1e-6);
    choose(&mut window, "Show as:", "One band");
    assert_eq!(style(&mut window, 0).channels()[0].band, 4);
}

#[test]
fn a_palette_is_listed_with_its_layer() {
    let (_folder, path) = file(test_files::write_classes);
    let mut window = open(&[&path]);
    window.get_by_label("2 colours");
    window.get_by_label("10");
    window.get_by_label("90");
    click(&mut window, "More for map");
    click(&mut window, "Style");
    choose(&mut window, "Show as:", "One band");
    assert_eq!(range(&mut window, 0), (10.0, 90.0));
    assert!(window.query_by_label("2 colours").is_none());
    choose(&mut window, "Show as:", "The palette of the file");
    window.get_by_label("2 colours");
}

#[test]
fn a_file_without_data_says_so() {
    let (_folder, path) = file(test_files::write_nothing);
    let mut window = open(&[&path]);
    click(&mut window, "More for map");
    click(&mut window, "Style");
    window.get_by_label("The file has no pixels with data.");
}

#[test]
fn of_complex_numbers_the_real_part_is_shown_and_that_is_said() {
    let (_folder, path) = file(test_files::write_complex);
    let mut window = open(&[&path]);
    click(&mut window, "More for map");
    click(&mut window, "Style");
    choose(&mut window, "Range:", "Lowest to highest");
    assert_eq!(range(&mut window, 0), (3.0, 5.0));
    window.get_by_label("Of its complex numbers only the real part is shown.");
}

#[test]
fn a_range_that_cannot_be_found_leaves_the_old_one_and_says_why() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    click(&mut window, "More for map");
    click(&mut window, "Style");
    let before = range(&mut window, 0);
    let shown = app(&mut window).shown.values_mut().next().unwrap();
    shown.file = LayerFile::new(path.with_file_name("gone.tif"));
    choose(&mut window, "Range:", "Lowest to highest");
    assert_eq!(range(&mut window, 0), before);
    window.get_by_label_contains("cannot open");
}

/// The overviews are made from what the file holds, and a style that the user has chosen meanwhile is kept.
#[test]
fn a_style_survives_the_building_of_overviews() {
    let (_folder, path) = file(test_files::write_survey);
    let mut window = window();
    app(&mut window).waiting.push_back(path);
    wait(&mut window, "the first overviews", |app| {
        app.building.is_some()
    });
    let layer = app(&mut window).map.layers()[0].id();
    let mut chosen = style(&mut window, 0);
    if let Colours::Ramp { ramp, channel, .. } = &mut chosen.colours {
        *ramp = geotiffy_core::Ramp::Batlow;
        channel.rule = geotiffy_core::Rule::Extremes;
    }
    app(&mut window).change_style(layer, chosen);
    assert!(
        app(&mut window).building.is_some(),
        "too late to see anything"
    );
    wait(&mut window, "the overviews", is_quiet);
    let Colours::Ramp { channel, ramp, .. } = style(&mut window, 0).colours else {
        panic!("another kind");
    };
    assert_eq!(ramp, geotiffy_core::Ramp::Batlow);
    assert_eq!(channel.rule, geotiffy_core::Rule::Extremes);
    assert_eq!(range(&mut window, 0), (40.0, 200.0));
}

fn open_styled(path: &Path) -> Window {
    let mut window = open(&[path]);
    click(&mut window, "More for map");
    click(&mut window, "Style");
    window
}

fn classes(window: &mut Window) -> geotiffy_core::Classes {
    match style(window, 0).colours {
        Colours::Classes(classes) => classes,
        other => panic!("{other:?}"),
    }
}

fn values(window: &mut Window) -> geotiffy_core::UniqueValues {
    match style(window, 0).colours {
        Colours::Values(values) => values,
        other => panic!("{other:?}"),
    }
}

/// Types into a field that shows a number until it is clicked.
fn type_number(window: &mut Window, label: &str, text: &str) {
    window
        .get_by_role_and_label(egui::Role::SpinButton, label)
        .click();
    window.run_steps(2);
    window.key_press_modifiers(Modifiers::COMMAND, Key::A);
    window.event(egui::Event::Text(text.into()));
    window.step();
    window.key_press(Key::Enter);
    window.run_steps(2);
    wait(window, "the style", is_quiet);
}

#[test]
fn a_band_can_be_shown_in_classes() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_styled(&path);
    choose(&mut window, "Show as:", "Classes");
    // From 0 to 572.5.
    assert_eq!(classes(&mut window).limits(), [114.5, 229.0, 343.5, 458.0]);
    window.get_by_label("5 classes");
    window.get_by_label("114.5 to 229");
    assert_eq!(
        colour(&mut window),
        classes(&mut window).classes()[2].colour
    );

    type_number(&mut window, "Classes:", "2");
    assert_eq!(classes(&mut window).limits(), [286.25]);
    choose(&mut window, "Limits:", "Equal numbers of pixels");
    let half = classes(&mut window).limits()[0];
    assert!((half - 286.25).abs() < 1.0, "{half}");

    let before = colour(&mut window);
    choose(&mut window, "Colours:", "magma");
    assert_ne!(colour(&mut window), before);
    assert_eq!(classes(&mut window).limits(), [half]);
    choose(&mut window, "Limits:", "Typed in");
    assert_eq!(classes(&mut window).limits(), [half]);
    type_number(&mut window, "Classes:", "3");
    assert_eq!(classes(&mut window).limits().len(), 2);
}

#[test]
fn a_class_can_have_a_name_and_gets_drawn_anew_only_for_another_colour() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_styled(&path);
    choose(&mut window, "Show as:", "Classes");
    let version = |window: &mut Window| {
        let shown = app(window).shown.values().next().unwrap();
        shown.version.style
    };
    let before = version(&mut window);
    // After the two ends of the range.
    type_into(&mut window, 2, "valley");
    assert_eq!(classes(&mut window).classes()[0].name, "valley");
    window.get_by_label("valley");
    assert_eq!(version(&mut window), before);

    let layer = app(&mut window).map.layers()[0].id();
    let mut changed = style(&mut window, 0);
    if let Colours::Classes(classes) = &mut changed.colours {
        classes.classes_mut()[2].colour = [1, 2, 3, 255];
        classes.set_limit(0, 10.0);
    }
    app(&mut window).change_style(layer, changed);
    wait(&mut window, "the tiles", is_quiet);
    assert!(version(&mut window) > before);
    assert_eq!(colour(&mut window), [1, 2, 3, 255]);
    window.get_by_label("10 to 229");
}

#[test]
fn the_values_of_a_band_are_listed_and_can_be_added_to() {
    let (_folder, path) = file(|path| test_files::write_codes(path, 400, 300));
    let mut window = open_styled(&path);
    choose(&mut window, "Show as:", "Unique values");
    window.get_by_label("3 values");
    let listed = |window: &mut Window| -> Vec<f64> {
        let values = values(window);
        values.values().iter().map(|value| value.value()).collect()
    };
    assert_eq!(listed(&mut window), [10.0, 30.0, 77.0]);
    let fields = window.get_all_by_role(egui::Role::TextInput).count();
    type_into(&mut window, 1, "road");
    window.get_by_label("road");
    type_into(&mut window, fields - 1, "nonsense");
    assert_eq!(listed(&mut window).len(), 3);
    type_into(&mut window, fields - 1, "42");
    assert_eq!(listed(&mut window), [10.0, 30.0, 42.0, 77.0]);
    let before = colour(&mut window);
    choose(&mut window, "Colours:", "batlow");
    assert_ne!(colour(&mut window), before);
    assert_eq!(values(&mut window).values()[1].name, "road");
    click(&mut window, "Look again");
    wait(&mut window, "the values", is_quiet);
    assert_eq!(listed(&mut window).len(), 4);
}

#[test]
fn a_band_with_too_many_values_is_better_shown_in_classes() {
    let (_folder, path) = file(|path| {
        test_files::write_hills(path, 32631, (500_000.0, 4_983_000.0), (10.0, -10.0));
    });
    let mut window = open_styled(&path);
    choose(&mut window, "Show as:", "Unique values");
    window.get_by_label("1000 values");
    // Too many to be listed unasked below the layer, so only the panel names the first one.
    let first = values(&mut window).values()[0].value();
    let first = (first as f32).to_string();
    assert_eq!(window.query_all_by_label(&first).count(), 1);
    window.get_by_label_contains("Classes may suit it better");
}

#[test]
fn a_palette_becomes_a_list_of_values_with_the_same_colours() {
    let (_folder, path) = file(test_files::write_classes);
    let mut window = open_styled(&path);
    let before = colour(&mut window);
    choose(&mut window, "Show as:", "Unique values");
    window.get_by_label("2 values");
    assert_eq!(colour(&mut window), before);
}

#[test]
fn a_relief_is_lit_alone_or_with_colours() {
    let (_folder, path) = file(|path| {
        test_files::write_hills(path, 32631, (500_000.0, 4_983_000.0), (10.0, -10.0));
    });
    let mut window = open_styled(&path);
    choose(&mut window, "Colours:", "viridis");
    let flat = colour(&mut window);
    click(&mut window, "Shade the relief");
    wait(&mut window, "the tiles", is_quiet);
    assert_ne!(colour(&mut window), flat);
    choose(&mut window, "Show as:", "Relief (hillshade)");
    let [red, green, blue, _] = colour(&mut window);
    assert!(red == green && green == blue);
    type_number(&mut window, "Light from:", "135");
    assert_ne!(colour(&mut window)[0], red);
    window.get_by_label("Relief, with light from 135°");
    type_number(&mut window, "At height:", "500");
    assert_eq!(style(&mut window, 0).light().unwrap().height, 90.0);
}

#[test]
fn a_file_without_data_has_nothing_to_list() {
    let (_folder, path) = file(test_files::write_nothing);
    let mut window = open_styled(&path);
    for kind in ["Classes", "Unique values"] {
        choose(&mut window, "Show as:", kind);
        window.get_by_label("The file has no pixels with data.");
    }
}

#[test]
fn values_that_cannot_be_found_say_why() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_styled(&path);
    let shown = app(&mut window).shown.values_mut().next().unwrap();
    shown.file = LayerFile::new(path.with_file_name("gone.tif"));
    choose(&mut window, "Show as:", "Unique values");
    window.get_by_label_contains("cannot open");
}

#[test]
fn a_style_that_is_saved_is_there_when_the_file_is_opened_again() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_styled(&path);
    choose(&mut window, "Show as:", "Classes");
    let chosen = style(&mut window, 0);
    click(&mut window, "Save");
    wait(&mut window, "the file", is_quiet);
    assert_eq!(names(&folder), ["map.tif", "map.tif.style.json"]);
    window.get_by_label_contains("The file opens in this style from now on");

    let mut window = open(&[&path]);
    assert_eq!(style(&mut window, 0), chosen);
    click(&mut window, "More for map");
    click(&mut window, "Style");
    click(&mut window, "First look");
    wait(&mut window, "the first look", is_quiet);
    assert!(matches!(
        style(&mut window, 0).colours,
        Colours::Ramp { .. }
    ));
    // It is still the saved one that counts next time.
    let mut window = open(&[&path]);
    assert_eq!(style(&mut window, 0), chosen);
}

#[test]
fn a_damaged_style_file_is_named_and_the_file_opens_all_the_same() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    fs::write(Style::beside(&path), "{\"geotiffy_style\": 1,").unwrap();
    let mut window = open(&[&path]);
    window.get_by_label_contains("map.tif.style.json");
    assert_eq!(style(&mut window, 0).channels().len(), 1);
    assert!(app(&mut window).messages.is_empty());
    click(&mut window, "More for map");
    click(&mut window, "Style");
    click(&mut window, "Save");
    wait(&mut window, "the file", is_quiet);
    assert!(Style::load(&Style::beside(&path)).is_ok());
    click(&mut window, "Close");
    assert!(
        window
            .query_by_label_contains("map.tif.style.json")
            .is_none()
    );
}

#[test]
fn a_style_that_cannot_be_written_stays_on_the_layer() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_styled(&path);
    choose(&mut window, "Colours:", "viridis");
    let chosen = style(&mut window, 0);
    // In the way of the file.
    fs::create_dir(Style::beside(&path)).unwrap();
    click(&mut window, "Save");
    wait(&mut window, "the message", is_quiet);
    window.get_by_label_contains("The layer keeps its style until the window closes");
    assert_eq!(style(&mut window, 0), chosen);
    assert_eq!(names(&folder), ["map.tif", "map.tif.style.json"]);
}

#[test]
fn a_style_is_copied_to_a_layer_that_it_suits() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write(&at("heights.tif"), "ZSTD");
    test_files::write_satellite(&at("image.tif"));
    let mut window = open(&[&at("heights.tif"), &at("image.tif")]);
    let one_band = style(&mut window, 1);
    let [image, heights] = [0, 1].map(|place| app(&mut window).map.layers()[place].id());
    let mut colourful = style(&mut window, 0);
    colourful.finish.saturation = 50.0;
    app(&mut window).change_style(image, colourful.clone());
    app(&mut window).use_style(heights, colourful);
    wait(&mut window, "the styles", is_quiet);
    window.get_by_label_contains("keeps its style: the style shows band 3");
    assert_eq!(style(&mut window, 1), one_band);

    click(&mut window, "More for heights");
    click(&mut window, "Style");
    click(&mut window, "Copy to");
    window
        .get_by_role_and_label(egui::Role::Button, "image")
        .click();
    window.run_steps(4);
    wait(&mut window, "the style", is_quiet);
    // The same rule, with the range of the other file.
    assert_eq!(style(&mut window, 0).channels().len(), 1);
    assert!((range(&mut window, 0).0 - 1005.98).abs() < 1e-6);
}

#[test]
fn colours_can_be_finished_and_values_hidden() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_styled(&path);
    choose(&mut window, "Range:", "Lowest to highest");
    let before = colour(&mut window);
    click(&mut window, "Finishing");
    window.run_steps(20);
    type_number(&mut window, "Brightness:", "20");
    assert!(colour(&mut window)[0] > before[0]);
    choose(&mut window, "Smoothing:", "Soft (bilinear)");
    let smoothing = style(&mut window, 0).finish.smoothing;
    assert_eq!(smoothing, geotiffy_core::Smoothing::Bilinear);

    // After the two ends of the range.
    type_into(&mut window, 2, "0 to");
    window.get_by_label_contains("It has to be numbers or ranges");
    assert!(style(&mut window, 0).finish.hidden.is_empty());
    type_into(&mut window, 2, "0 to 100");
    assert_eq!(range(&mut window, 0).0, 100.25);
    click(&mut window, "Reset");
    wait(&mut window, "the style", is_quiet);
    assert_eq!(range(&mut window, 0).0, 0.0);
    assert_eq!(colour(&mut window), before);
}

/// Opens the panel to export the top layer.
fn open_export(path: &Path) -> Window {
    let mut window = open(&[path]);
    click(&mut window, "More for map");
    click(&mut window, "Export");
    wait(&mut window, "what will be made", is_quiet);
    window
}

/// Presses the button of the panel, with the file that the user would choose in the dialog.
fn export(window: &mut Window, result: &Path) {
    make(window, Maker::Export, result);
}

fn make(window: &mut Window, maker: Maker, result: &Path) {
    let button = window.get_by_label(match maker {
        Maker::Export => "Export to a file",
        Maker::Analysis => "Write to a file",
    });
    assert!(!button.accesskit_node().is_disabled());
    let context = window.ctx.clone();
    let order = app(window).order_for(maker).unwrap();
    let result = result.to_owned();
    app(window).write(maker, order, &context, move || Ok(Some(result)));
    wait(window, "the new file", is_quiet);
}

fn write_in(window: &mut Window, label: &str, text: &str) {
    let field = |window: &Window| {
        window
            .get_by_role_and_label(egui::Role::TextInput, label)
            .focus()
    };
    field(window);
    window.step();
    window.key_press_modifiers(Modifiers::COMMAND, Key::A);
    window.step();
    window
        .get_by_role_and_label(egui::Role::TextInput, label)
        .type_text(text);
    window.step();
    window.key_press(Key::Enter);
    window.run_steps(2);
    wait(window, "what will be made", is_quiet);
}

fn info(path: &Path) -> geotiffy_core::RasterInfo {
    geotiffy_core::Raster::open(path).unwrap().info().clone()
}

#[test]
fn an_export_is_foretold_and_becomes_a_layer() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_export(&path);
    window.get_by_label("300 x 200 pixels of 10, 1 band. 240.0 KB before compression.");
    // The dialog can give a name without an ending.
    export(&mut window, &folder.path().join("result"));
    assert_eq!(names(&folder), ["map.tif", "result.tif"]);
    assert_eq!(layers(&mut window), ["result", "map"]);
    window.get_by_label_contains("Exported ");
    let (before, after) = (info(&path), info(&folder.path().join("result.tif")));
    assert_eq!(before.placement, after.placement);
}

#[test]
fn the_export_panel_says_how_accurate_another_coordinate_system_is() {
    // NAD27, near New York.
    let (_folder, path) = file(|path| {
        test_files::write_hills(path, 4267, (-74.0, 40.7), (0.0001, -0.0001));
    });
    let mut window = open_export(&path);
    assert!(window.query_by_label_contains("can be off").is_none());
    choose(&mut window, "System:", "WGS 84");
    window.get_by_label("Places can be off by about 1.9 m.");
}

#[test]
fn a_rectangle_drawn_on_the_map_is_exported() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_export(&path);
    choose(&mut window, "Keep:", "A drawn rectangle");
    window.get_by_label("Draw it on the map first");
    assert!(
        (window.get_by_label("Export to a file"))
            .accesskit_node()
            .is_disabled()
    );
    let one = click_map(&mut window, 60.0, 50.0);
    let other = click_map(&mut window, -40.0, -30.0);
    wait(&mut window, "what will be made", is_quiet);
    assert!(app(&mut window).identified.is_none());
    let result = folder.path().join("result.tif");
    export(&mut window, &result);
    let place = info(&result).placement.unwrap();
    for (edge, drawn) in [
        (place.west, other.0),
        (place.east, one.0),
        (place.south, one.1),
        (place.north, other.1),
    ] {
        assert!((edge - drawn).abs() <= 10.0, "{edge} for {drawn}");
    }

    // Clicks ask for values again, until another one is drawn.
    click_map(&mut window, 0.0, 0.0);
    assert!(app(&mut window).identified.is_some());
    click(&mut window, "Draw again");
    assert!(app(&mut window).exporting.making.is_drawing());
    click(&mut window, "Measure length");
    assert!(!app(&mut window).exporting.making.is_drawing());
    wait(&mut window, "what will be made", is_quiet);
}

#[test]
fn what_lies_outside_an_outline_is_left_out() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_export(&path);
    choose(&mut window, "Keep:", "A drawn outline");
    for (x, y) in [(-60.0, 50.0), (60.0, 50.0), (60.0, -50.0)] {
        click_map(&mut window, x, y);
    }
    window.key_press(Key::Enter);
    window.run_steps(2);
    wait(&mut window, "what will be made", is_quiet);
    let result = folder.path().join("result.tif");
    export(&mut window, &result);
    let raster = geotiffy_core::Raster::open(&result).unwrap();
    let (width, height) = (raster.info().width, raster.info().height);
    let statistics = raster.statistics(1, &mut |_| std::ops::ControlFlow::Continue(()));
    let share = statistics.unwrap().pixels_with_data as f64 / (width * height) as f64;
    assert!((share - 0.5).abs() < 0.05, "{share}");
    // The outline goes along the bottom and up the right side.
    let corner = |x: usize, y: usize| {
        let pixel = geotiffy_core::Window {
            x,
            y,
            width: 1,
            height: 1,
        };
        raster.read(1, pixel, 1, 1).unwrap()[0]
    };
    let is_missing = |value| raster.info().bands[0].is_missing(value);
    assert!(is_missing(corner(1, 1)) && !is_missing(corner(width - 2, height - 2)));
}

#[test]
fn the_part_that_the_map_shows_follows_the_map() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_export(&path);
    choose(&mut window, "Keep:", "What the map shows");
    window.get_by_label_contains("300 x 200 pixels");
    let view = app(&mut window).view.unwrap();
    app(&mut window).view = Some(View {
        scale: view.scale / 10.0,
        ..view
    });
    wait(&mut window, "what will be made", is_quiet);
    assert!(
        window
            .query_by_label_contains("300 x 200 pixels of")
            .is_none()
    );
    window.get_by_label_contains(" pixels of 10, 1 band");
}

#[test]
fn typed_limits_count_once_they_make_sense() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_export(&path);
    choose(&mut window, "Keep:", "Typed limits");
    write_in(&mut window, "East:", "half");
    window.get_by_label("Every limit has to be a number");
    write_in(&mut window, "East:", "500100");
    window.get_by_label_contains("10 x 200 pixels of 10");
    write_in(&mut window, "East:", "499000");
    window.get_by_label_contains("the area is empty");
    write_in(&mut window, "East:", "500200");
    write_in(&mut window, "Pixel size:", "20");
    window.get_by_label_contains("10 x 100 pixels of 20");
    window.get_by_role_and_label(egui::Role::ComboBox, "New pixels:");
    let result = folder.path().join("result.tif");
    export(&mut window, &result);
    assert_eq!((info(&result).width, info(&result).height), (10, 100));
}

#[test]
fn the_polygons_of_a_file_are_exported() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_export(&path);
    choose(&mut window, "Keep:", "The polygons of a file");
    window.get_by_label("Choose a file with polygons");
    let areas = folder.path().join("areas.geojson");
    assert!(Polygons::load(&areas).is_err());
    let corners = "[[[3.0, 44.99], [3.01, 44.99], [3.01, 45.0], [3.0, 45.0], [3.0, 44.99]]]";
    let text = format!(r#"{{"type": "Polygon", "coordinates": {corners}}}"#);
    fs::write(&areas, text).unwrap();
    let context = window.ctx.clone();
    let job = Job::start(&context, move || Polygons::load(&areas).map(Some));
    app(&mut window).choosing_polygons = Some((PolygonsFor::File(Maker::Export), job));
    wait(&mut window, "the polygons", is_quiet);
    window.get_by_label("areas.geojson");
    window.get_by_label_contains(" pixels of 10, 1 band");
    assert!(
        window
            .query_by_label_contains("300 x 200 pixels of")
            .is_none()
    );
}

#[test]
fn bands_can_be_left_out_and_put_in_another_order() {
    let (folder, path) = file(test_files::write_multispectral);
    let count = info(&path).bands.len();
    let mut window = open_export(&path);
    click(&mut window, &format!("Bands: {count} of {count}"));
    window.run_steps(30);
    click(&mut window, "Move band 3 up");
    wait(&mut window, "what will be made", is_quiet);
    window
        .get_all_by_role(egui::Role::CheckBox)
        .find(|node| {
            (node.accesskit_node().label()).is_some_and(|label| label.starts_with("Band 1"))
        })
        .unwrap()
        .click();
    window.run_steps(2);
    wait(&mut window, "what will be made", is_quiet);
    let kept = count - 1;
    window.get_by_label_contains(&format!(", {kept} band"));
    let result = folder.path().join("result.tif");
    export(&mut window, &result);
    let (mut before, after) = (info(&path).bands, info(&result).bands);
    before.swap(1, 2);
    let descriptions = |bands: &[geotiffy_core::BandInfo]| -> Vec<_> {
        bands
            .iter()
            .map(|band| (band.name.clone(), band.role.clone()))
            .collect()
    };
    assert_eq!(descriptions(&after), descriptions(&before[1..]));
}

#[test]
fn a_file_that_gets_other_bands_is_exported_with_them() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_export(&path);
    let photo = folder.path().join("photo.tif");
    test_files::write_multispectral(&photo);
    let layer = app(&mut window).map.layers()[0].id();
    app(&mut window).reader.set_source(layer, None);
    wait(&mut window, "the file to be closed", |app| {
        app.reader.closer().close(layer, Duration::ZERO)
    });
    fs::rename(&photo, &path).unwrap();
    click(&mut window, "More for map");
    click(&mut window, "Reload");
    wait(&mut window, "what will be made", is_quiet);
    window.get_by_label("Bands: 5 of 5");
    window.get_by_label_contains(", 5 bands.");
}

#[test]
fn values_that_do_not_fit_stop_an_export_unless_they_may_change() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_export(&path);
    choose(&mut window, "Numbers:", "whole, 0 to 255");
    window.get_by_label("Fractions are rounded to whole numbers.");
    let result = folder.path().join("result.tif");
    export(&mut window, &result);
    assert_eq!(names(&folder), ["map.tif"]);
    window.get_by_label_contains("do not fit");
    choose(&mut window, "Misfits:", "Stretch a range to fit");
    write_in(&mut window, "From:", "9");
    window.get_by_label_contains("The range has to be two numbers");
    write_in(&mut window, "To:", "300");
    export(&mut window, &result);
    assert_eq!(info(&result).bands[0].data_type, "Byte");
}

#[test]
fn an_export_can_take_another_coordinate_system() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_export(&path);
    write_in(&mut window, "Other code:", "EPSG");
    window.get_by_label_contains("A code is a number");
    write_in(&mut window, "Other code:", "32632");
    assert!(window.query_by_label_contains("A code is").is_none());
    let result = folder.path().join("result.tif");
    export(&mut window, &result);
    assert_eq!(info(&result).crs.unwrap().epsg, Some(32632));
    click(&mut window, "Start over");
    wait(&mut window, "what will be made", is_quiet);
    window.get_by_label("300 x 200 pixels of 10, 1 band. 240.0 KB before compression.");
}

#[test]
fn lossy_compression_is_pointed_out() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_export(&path);
    choose(&mut window, "Compress:", "LERC, loses detail");
    window.get_by_label("Rounding changes the values for good.");
    window.get_by_label("Say by how much rounding may change a value");
    write_in(&mut window, "At most:", "0.5");
    export(&mut window, &folder.path().join("result.tif"));
    assert_eq!(names(&folder), ["map.tif", "result.tif"]);
    choose(&mut window, "Compress:", "JPEG, loses detail");
    window.get_by_label_contains("JPEG changes the pixels for good");
    window.get_by_label_contains("JPEG holds whole numbers of 8 bits");
}

/// Opens the panel with two layers: `below`, all 10, and `above`, all 20 but for a column of 0, which means no data.
fn open_two_for_export() -> (TempDir, Window) {
    let folder = tempfile::tempdir().unwrap();
    let files = [("below.tif", 10), ("above.tif", 20)].map(|(name, value)| {
        let path = folder.path().join(name);
        let size = (30, 20, 1);
        test_files::write_bytes(&path, size, (500_000.0, 4_983_000.0), 10.0, |x, _, _| {
            if x == 3 && value == 20 { 0 } else { value }
        });
        test_files::set_nodata(&path, 0.0);
        path
    });
    let mut window = open(&[&files[0], &files[1]]);
    assert_eq!(layers(&mut window), ["above", "below"]);
    click(&mut window, "More for above");
    click(&mut window, "Export");
    wait(&mut window, "what will be made", is_quiet);
    (folder, window)
}

/// The values of the third, fourth and fifth pixel of the first row.
fn three_pixels(path: &Path, band: usize) -> Vec<f64> {
    let place = geotiffy_core::Window {
        x: 2,
        y: 0,
        width: 3,
        height: 1,
    };
    let raster = geotiffy_core::Raster::open(path).unwrap();
    raster.read(band, place, 3, 1).unwrap()
}

#[test]
fn layers_are_merged_as_they_cover_each_other_on_the_map() {
    let (folder, mut window) = open_two_for_export();
    choose(&mut window, "Use:", "Several layers, merged");
    window.get_by_label_contains("30 x 20 pixels of 10, 1 band");
    assert!(
        window
            .query_by_label_contains("Converting the coordinates")
            .is_none()
    );
    let result = folder.path().join("one.tif");
    export(&mut window, &result);
    assert_eq!(three_pixels(&result, 1), [20.0, 10.0, 20.0]);

    // The result has become the top layer, and is not used by itself. The others change places.
    let below = app(&mut window).map.layers()[2].id();
    app(&mut window).map.move_to(below, 1);
    window.run_steps(2);
    wait(&mut window, "what will be made", is_quiet);
    let result = folder.path().join("other.tif");
    export(&mut window, &result);
    assert_eq!(three_pixels(&result, 1), [10.0, 10.0, 10.0]);

    click(&mut window, "Use above");
    wait(&mut window, "what will be made", is_quiet);
    window.get_by_label("Choose at least two layers");
    assert!(app(&mut window).order_for(Maker::Export).is_none());
}

#[test]
fn layers_become_bands_from_the_top_down() {
    let (folder, mut window) = open_two_for_export();
    choose(&mut window, "Use:", "Several layers, as bands");
    window.get_by_label_contains("30 x 20 pixels of 10, 2 bands");
    let result = folder.path().join("result.tif");
    export(&mut window, &result);
    assert_eq!(three_pixels(&result, 1), [20.0, 0.0, 20.0]);
    assert_eq!(three_pixels(&result, 2), [10.0, 10.0, 10.0]);
}

#[test]
fn a_layer_that_is_hidden_is_not_merged_unless_the_user_says_so() {
    let (_folder, mut window) = open_two_for_export();
    click(&mut window, "Show below");
    choose(&mut window, "Use:", "Several layers, merged");
    window.get_by_label("Choose at least two layers");
    click(&mut window, "Use below");
    wait(&mut window, "what will be made", is_quiet);
    window.get_by_label_contains("30 x 20 pixels of 10, 1 band");
}

#[test]
fn gaps_are_filled_in_an_export() {
    let (folder, mut window) = open_two_for_export();
    write_in(&mut window, "Fill gaps:", "far");
    window.get_by_label("The distance to fill gaps from has to be a whole number");
    write_in(&mut window, "Fill gaps:", "5");
    let result = folder.path().join("result.tif");
    export(&mut window, &result);
    assert_eq!(three_pixels(&result, 1), [20.0, 20.0, 20.0]);
}

/// Windows would refuse only once everything is written, and other systems would mix the old file with the new one.
#[test]
fn an_export_does_not_replace_a_file_that_a_layer_shows() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let before = fs::read(&path).unwrap();
    let mut window = open_export(&path);
    let inside = folder.path().file_name().unwrap();
    let again = folder.path().join("..").join(inside).join("map.tif");
    export(&mut window, &again);
    window.get_by_label_contains("is shown as the layer map");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(names(&folder), ["map.tif"]);
}

#[test]
fn an_export_that_is_stopped_or_cut_off_by_closing_leaves_no_trace() {
    let (folder, path) = file(test_files::write_survey);
    let mut window = open_export(&path);
    let before = names(&folder);
    for is_closing in [false, true] {
        let context = window.ctx.clone();
        let order = app(&mut window).order_for(Maker::Export).unwrap();
        let result = folder.path().join("result.tif");
        app(&mut window).write(Maker::Export, order, &context, move || Ok(Some(result)));
        wait(&mut window, "the first pixels", |app| {
            (app.exporting.making.writing.as_ref())
                .is_some_and(|writing| writing.progress.done() > 0.0)
        });
        match is_closing {
            true => app(&mut window).close(),
            false => {
                click(&mut window, "Stop the export");
                wait(&mut window, "the end", is_quiet);
                assert!(app(&mut window).messages.is_empty());
            }
        }
        assert_eq!(names(&folder), before);
    }
}

/// Opens the panel to look into the values of a layer.
fn analyse(window: &mut Window, layer: &str) {
    click(window, &format!("More for {layer}"));
    click(window, "Analyse");
    wait(window, "the chart", is_quiet);
}

/// What the button of the panel would save, saved without a dialog.
fn save_chart(window: &mut Window, result: &Path) -> String {
    let button = window.get_by_label("Save as CSV");
    assert!(!button.accesskit_node().is_disabled());
    let context = window.ctx.clone();
    let app_now = app(window);
    let rasters = candidates(&app_now.map, &app_now.shown);
    let Some(Action::SaveTable { table, sources, .. }) = app_now.analysing.table(&rasters) else {
        panic!("there is nothing to save");
    };
    let chosen = result.to_owned();
    app(window).write_table(*table, sources, &context, move || Ok(Some(chosen)));
    wait(window, "the table", is_quiet);
    fs::read_to_string(result).unwrap()
}

#[test]
fn a_histogram_shows_below_the_map_and_follows_what_is_chosen() {
    let (folder, path) = file(test_files::write_satellite);
    let mut window = open(&[&path]);
    let before = app(&mut window).canvas;
    analyse(&mut window, "map");
    // A satellite image opens with its red band first, which is the third.
    window.get_by_label("Histogram of map, band 3: Red");
    let chart = window.get_by_label("Histogram of map, band 3: Red").rect();
    let after = app(&mut window).canvas;
    assert!(after.height() < before.height() && chart.top() >= after.bottom());
    assert!(chart.height() > 100.0 && chart.bottom() < 700.0, "{chart}");

    choose(&mut window, "Band:", "4: NIR");
    let csv = save_chart(&mut window, &folder.path().join("counts.csv"));
    let mut rows = csv.lines();
    assert_eq!(rows.next(), Some("\u{feff}from,to,pixels"));
    // 300 columns in steps of two whole numbers.
    assert_eq!(rows.next(), Some("3999.5,4001.5,400"));
    assert_eq!(rows.count(), 149);

    // The pointer says what a step holds.
    let chart = window.get_by_label("Histogram of map, band 4: NIR").rect();
    window.hover_at(chart.center());
    window.run_steps(4);
    window.get_by_label("400 pixels, 0.67 %");

    click(&mut window, "Close the panel Chart");
    assert!((window.query_by_label_contains("Histogram of")).is_none());
    assert!(app(&mut window).canvas.height() > after.height());
    click(&mut window, "Close the panel Analyse");
    analyse(&mut window, "map");
    window.get_by_label("Histogram of map, band 4: NIR");
}

#[test]
fn a_profile_shows_the_layers_with_heights_along_a_drawn_line() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write(&at("ground.tif"), "ZSTD");
    test_files::write(&at("surface.tif"), "ZSTD");
    test_files::write_classes(&at("classes.tif"));
    let mut window = open(&[&at("ground.tif"), &at("classes.tif"), &at("surface.tif")]);
    analyse(&mut window, "surface");
    choose(&mut window, "Tool:", "Profile along a line");
    window.get_by_label("Draw a line on the map to see the values along it.");
    let start = click_map(&mut window, -60.0, 0.0);
    click_map(&mut window, 20.0, 0.0);
    // It shows while the line is still being drawn.
    wait(&mut window, "the first part", is_quiet);
    window.get_by_label("Profile of surface, ground");
    click_map(&mut window, 60.0, 40.0);
    window.key_press(Key::Enter);
    window.run_steps(2);
    wait(&mut window, "the profile", is_quiet);
    assert!(app(&mut window).identified.is_none());

    let csv = save_chart(&mut window, &at("line.csv"));
    let mut rows = csv.lines();
    assert_eq!(rows.next(), Some("\u{feff}distance,x,y,surface,ground"));
    let first: Vec<f64> = (rows.next().unwrap().split(','))
        .map(|number| number.parse().unwrap())
        .collect();
    let (column, row) = ((start.0 - 5e5) / 10.0, (4_983_000.0 - start.1) / 10.0);
    let value = f64::from(test_files::value(column as usize, row as usize));
    assert_eq!(first, [0.0, start.0, start.1, value, value]);

    // The place under the pointer is marked on the map: here the end of the line.
    let chart = window.get_by_label("Profile of surface, ground").rect();
    window.hover_at(pos2(chart.right() - 10.0, chart.center().y));
    window.run_steps(4);
    let marked = app(&mut window).analysing.marked.unwrap();
    assert!(marked.0 > start.0 && marked.1 < start.1);
    let middle = app(&mut window).canvas.center();
    window.hover_at(middle);
    window.run_steps(2);
    assert_eq!(app(&mut window).analysing.marked, None);

    click(&mut window, "Profile of ground");
    click(&mut window, "Profile of classes");
    wait(&mut window, "the profile", is_quiet);
    window.get_by_label("Profile of surface, classes");

    let context = window.ctx.clone();
    app(&mut window).change_crs(Crs::from_epsg(3857).unwrap(), &context);
    wait(&mut window, "the new system", is_quiet);
    let moved = save_chart(&mut window, &at("moved.csv"));
    let length = |csv: &str| -> f64 {
        let last = csv.lines().last().unwrap().split(',').next().unwrap();
        last.parse().unwrap()
    };
    let (before, after) = (length(&csv), length(&moved));
    assert!((before - after).abs() < 0.01, "{before} {after}");
}

#[test]
fn one_tool_at_a_time_takes_the_clicks_on_the_map() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    click(&mut window, "Measure length");
    analyse(&mut window, "map");
    choose(&mut window, "Tool:", "Profile along a line");
    assert!(app(&mut window).measuring.is_none());
    assert!(app(&mut window).analysing.is_drawing());
    click(&mut window, "Measure length");
    assert!(!app(&mut window).analysing.is_drawing());
    click(&mut window, "Draw a line");
    click(&mut window, "More for map");
    click(&mut window, "Export");
    choose(&mut window, "Keep:", "A drawn rectangle");
    assert!(app(&mut window).exporting.making.is_drawing());
    assert!(!app(&mut window).analysing.is_drawing());
    click(&mut window, "Draw a line");
    assert!(!app(&mut window).exporting.making.is_drawing());
    // With its panels closed the line is given up, and clicks ask for values again.
    for panel in ["Analyse", "Chart", "Export"] {
        click(&mut window, &format!("Close the panel {panel}"));
    }
    click_map(&mut window, 0.0, 0.0);
    assert!(app(&mut window).identified.is_some());
    wait(&mut window, "the values", is_quiet);
}

#[test]
fn values_are_counted_with_the_ground_that_they_cover() {
    let (folder, path) = file(|path| test_files::write_codes(path, 300, 200));
    let mut window = open(&[&path]);
    analyse(&mut window, "map");
    choose(&mut window, "Tool:", "Count values");
    click(&mut window, "Count");
    wait(&mut window, "the numbers", is_quiet);
    // 151 of 300 columns of 200 pixels, but for the one at the top left, of 100 square metres on the map.
    window.get_by_label("30199");
    window.get_by_label("50.33 %");
    window.get_by_label("3.0223 km²");
    click(&mut window, "More for map");
    click(&mut window, "Reload");
    wait(&mut window, "the file", is_quiet);
    assert!(window.query_by_label("30199").is_none());
    assert_eq!(names(&folder), ["map.tif"]);
}

#[test]
fn charts_and_counts_are_in_what_the_values_stand_for() {
    let (folder, path) = file(|path| {
        test_files::write_codes(path, 300, 200);
        test_files::describe_band(path);
    });
    let mut window = open(&[&path]);
    analyse(&mut window, "map");
    // 10 to 77 stand for tenths above -20.
    let csv = save_chart(&mut window, &folder.path().join("counts.csv"));
    let first = csv.lines().nth(1).unwrap();
    assert_eq!(first, "-19.05,-18.95,30199");
    choose(&mut window, "Tool:", "Count values");
    click(&mut window, "Count");
    wait(&mut window, "the numbers", is_quiet);
    window.get_by_label("-12.3");
}

#[test]
fn values_that_cannot_be_counted_say_why() {
    let (_folder, path) = file(|path| test_files::write(path, "DEFLATE"));
    test_files::damage_pixels(&path);
    let mut window = open(&[&path]);
    analyse(&mut window, "map");
    choose(&mut window, "Tool:", "Count values");
    click(&mut window, "Count");
    wait(&mut window, "the answer", is_quiet);
    assert!(
        window
            .query_by_label("The numbers are in the panel Results.")
            .is_none()
    );
    // Once more at the layer, whose picture cannot be drawn either.
    assert_eq!(window.query_all_by_label_contains("IReadBlock").count(), 2);
}

#[test]
fn a_chart_can_float_and_dock_anywhere() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    analyse(&mut window, "map");
    let chart = |window: &Window| window.get_by_label("Histogram of map").rect();
    for place in [
        "Float",
        "Dock on the left",
        "Dock on the right",
        "Dock at the bottom",
    ] {
        click(&mut window, "Move the panel Chart");
        click(&mut window, place);
        // Its size stays the same from one frame to the next.
        let before = chart(&window);
        window.run_steps(5);
        assert_eq!(chart(&window), before, "{place}");
        assert!(
            before.width() > 150.0 && before.height() > 60.0,
            "{place}: {before}"
        );
    }
}

/// Opens the panel with one of the tools that make a new file.
fn use_tool(window: &mut Window, layer: &str, tool: &str) {
    analyse(window, layer);
    choose(window, "Tool:", tool);
}

/// Types at the cursor of the formula, which is at its end at first.
fn type_formula(window: &mut Window, text: &str) {
    let field = window.get_by_role(egui::Role::MultilineTextInput);
    field.focus();
    window.step();
    window
        .get_by_role(egui::Role::MultilineTextInput)
        .type_text(text);
    window.run_steps(2);
    wait(window, "what will be made", is_quiet);
}

fn can_write(window: &Window) -> bool {
    let button = window.get_by_label("Write to a file");
    !button.accesskit_node().is_disabled()
}

/// The stored values of the first band.
fn stored(path: &Path) -> Vec<f64> {
    let raster = geotiffy_core::Raster::open(path).unwrap();
    let (width, height) = (raster.info().width, raster.info().height);
    let whole = geotiffy_core::Window {
        x: 0,
        y: 0,
        width,
        height,
    };
    raster.read(1, whole, width, height).unwrap()
}

#[test]
fn a_formula_over_two_layers_becomes_a_layer() {
    // 20 above with a hole in the fourth column, 10 below.
    let (folder, mut window) = open_two_for_export();
    use_tool(&mut window, "above", "Calculate");
    window.get_by_label_contains("Type a formula, such as");
    assert!(!can_write(&window));
    click(&mut window, "Use the values of above");
    type_formula(&mut window, " * 2 - ");
    click(&mut window, "Use the values of below");
    wait(&mut window, "what will be made", is_quiet);
    let text = "\"above@1\" * 2 - \"below@1\"";
    assert_eq!(app(&mut window).analysing.computing.formula(), text);
    window.get_by_label("30 x 20 pixels of 10, 1 band. 2.4 KB before compression.");
    let result = folder.path().join("twice.tif");
    make(&mut window, Maker::Analysis, &result);
    assert_eq!(layers(&mut window), ["twice", "above", "below"]);
    window.get_by_label_contains("Wrote ");
    let values = three_pixels(&result, 1);
    assert_eq!((values[0], values[2]), (30.0, 30.0));
    assert!(values[1].is_nan(), "{values:?}");
    // The new layer comes first, and the formula still means the same ones.
    let again = folder.path().join("again.tif");
    make(&mut window, Maker::Analysis, &again);
    assert_eq!(three_pixels(&again, 1)[0], 30.0);
}

#[test]
fn a_mistake_in_a_formula_is_explained_and_nothing_can_be_written() {
    let (_folder, mut window) = open_two_for_export();
    use_tool(&mut window, "above", "Calculate");
    type_formula(&mut window, "above + 2");
    assert!(can_write(&window));
    type_formula(&mut window, " +");
    window.get_by_label_contains("The formula is wrong at character");
    assert!(!can_write(&window));
    type_formula(&mut window, " higher");
    window.get_by_label("The formula is wrong at character 13: no file is called higher.");
    assert!(!can_write(&window));
    type_formula(&mut window, "@1 * 0");
    assert!(!can_write(&window));
}

#[test]
fn a_band_that_is_not_there_is_pointed_out() {
    let (_folder, mut window) = open_two_for_export();
    use_tool(&mut window, "above", "Calculate");
    type_formula(&mut window, "above@3");
    window.get_by_label("the formula is wrong at character 1: above has no band 3");
    assert!(!can_write(&window));
}

#[test]
fn buttons_put_functions_around_the_cursor() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("photo.tif");
    test_files::write_multispectral(&path);
    let mut window = open(&[&path]);
    use_tool(&mut window, "photo", "Calculate");
    click(&mut window, "Functions");
    click(&mut window, "max(a, b, ...)");
    click(&mut window, "Use the values of photo");
    window.get_by_label_contains("Band 4").click();
    window.run_steps(4);
    type_formula(&mut window, ", 2");
    wait(&mut window, "what will be made", is_quiet);
    let text = "max(\"photo@4\", 2)";
    assert_eq!(app(&mut window).analysing.computing.formula(), text);
    assert!(can_write(&window));
}

#[test]
fn layers_with_the_same_name_can_be_told_apart_in_a_formula() {
    let folder = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    for (index, value) in [7_u8, 5].into_iter().enumerate() {
        let place = folder.path().join(index.to_string());
        fs::create_dir(&place).unwrap();
        files.push(place.join("dem.tif"));
        test_files::write_numbers(&files[index], (3, 1), &[value; 3]);
    }
    let mut window = open(&[&files[0], &files[1]]);
    // The second file is on top.
    app(&mut window).panels[ANALYSE].is_open = true;
    window.run_steps(2);
    choose(&mut window, "Tool:", "Calculate");
    click(&mut window, "Use the values of dem (2)");
    type_formula(&mut window, " - ");
    click(&mut window, "Use the values of dem");
    wait(&mut window, "what will be made", is_quiet);
    let result = folder.path().join("difference.tif");
    make(&mut window, Maker::Analysis, &result);
    assert_eq!(stored(&result), [2.0; 3]);
}

#[test]
fn a_layer_that_cannot_be_read_does_not_spoil_a_formula_without_it() {
    let (folder, mut window) = open_two_for_export();
    use_tool(&mut window, "above", "Calculate");
    let above = app(&mut window).map.layers()[0].id();
    app(&mut window).reader.set_source(above, None);
    wait(&mut window, "the file to be closed", |app| {
        app.reader.closer().close(above, Duration::ZERO)
    });
    fs::remove_file(folder.path().join("above.tif")).unwrap();
    type_formula(&mut window, "below * 3");
    let result = folder.path().join("thrice.tif");
    make(&mut window, Maker::Analysis, &result);
    assert_eq!(three_pixels(&result, 1), [30.0; 3]);
    // And one that needs it says why it cannot be done.
    type_formula(&mut window, " + above");
    window.get_by_label_contains("above.tif");
    assert!(!can_write(&window));
}

#[test]
fn typed_rows_give_values_new_ones() {
    let (folder, path) = file(|path| test_files::write_numbers(path, (4, 1), &[5_i16, 10, 15, 99]));
    let mut window = open(&[&path]);
    use_tool(&mut window, "map", "Reclassify");
    window.get_by_label("Row 1 is empty.");
    assert!(!can_write(&window));
    write_in(&mut window, "Up to in row 1", "10");
    write_in(&mut window, "New value in row 1", "1");
    click(&mut window, "Add a row");
    // It begins where the last one ends.
    write_in(&mut window, "Up to in row 2", "2O");
    window.get_by_label("\"2O\" in row 2 is not a number.");
    assert!(!can_write(&window));
    write_in(&mut window, "Up to in row 2", "20");
    write_in(&mut window, "New value in row 2", "2");
    let result = folder.path().join("others.tif");
    make(&mut window, Maker::Analysis, &result);
    assert_eq!(stored(&result), [1.0, 2.0, 2.0, 99.0]);

    choose(&mut window, "Others:", "Become no data");
    click(&mut window, "Remove row 2");
    wait(&mut window, "what will be made", is_quiet);
    // The result is on top now, and the layer stays chosen.
    let result = folder.path().join("classes.tif");
    make(&mut window, Maker::Analysis, &result);
    assert_eq!(stored(&result)[0], 1.0);
    assert!(info(&result).has_mask);
}

#[test]
fn the_rows_of_a_file_or_of_the_classes_of_a_layer_fill_the_table() {
    let (folder, path) = file(|path| {
        test_files::write(path, "ZSTD");
        test_files::describe_band(path);
    });
    let mut window = open(&[&path]);
    use_tool(&mut window, "map", "Reclassify");
    let table = folder.path().join("table.csv");
    fs::write(&table, "from,to,new\n-20,0,1\n0,,2\n").unwrap();
    let context = window.ctx.clone();
    let chosen = table.clone();
    app(&mut window).read_table(&context, move || Ok(vec![chosen]));
    wait(&mut window, "the table", is_quiet);
    let rows = app(&mut window).analysing.computing.rows().to_vec();
    assert_eq!(rows, [["-20", "0", "1"], ["0", "", "2"]]);
    assert!(can_write(&window));

    // One that makes no sense leaves the table as it is.
    fs::write(&table, "from,to,new\n-20,zero,1\n").unwrap();
    let context = window.ctx.clone();
    app(&mut window).read_table(&context, move || Ok(vec![table]));
    wait(&mut window, "the answer", is_quiet);
    window.get_by_label_contains("cannot use the table in");
    assert_eq!(app(&mut window).analysing.computing.rows(), rows);

    let button = window.get_by_label("Take the classes of the layer");
    assert!(button.accesskit_node().is_disabled());
    click(&mut window, "More for map");
    click(&mut window, "Style");
    choose(&mut window, "Show as:", "Classes");
    type_number(&mut window, "Classes:", "2");
    click(&mut window, "Take the classes of the layer");
    wait(&mut window, "what will be made", is_quiet);
    // The middle of 0 to 572.5, in tenths above -20.
    let rows = app(&mut window).analysing.computing.rows().to_vec();
    assert_eq!(rows, [["", "8.625", "1"], ["8.625", "", "2"]]);
}

#[test]
fn small_patches_are_removed_from_a_layer() {
    let mut codes = [3_u8; 36];
    // A patch of two pixels, and one that touches it by a corner.
    (codes[7], codes[8], codes[15]) = (9, 9, 9);
    let (folder, path) = file(|path| test_files::write_numbers(path, (6, 6), &codes));
    let mut window = open(&[&path]);
    use_tool(&mut window, "map", "Remove small patches");
    write_in(&mut window, "Keep from:", "two");
    window.get_by_label("The size from which on patches stay has to be a whole number.");
    assert!(!can_write(&window));
    write_in(&mut window, "Keep from:", "3");
    click(&mut window, "Corners connect pixels too");
    wait(&mut window, "what will be made", is_quiet);
    let result = folder.path().join("connected.tif");
    make(&mut window, Maker::Analysis, &result);
    assert_eq!(stored(&result), codes.map(f64::from));
    click(&mut window, "Corners connect pixels too");
    wait(&mut window, "what will be made", is_quiet);
    let result = folder.path().join("cleaned.tif");
    make(&mut window, Maker::Analysis, &result);
    assert_eq!(stored(&result), [3.0; 36]);
}

#[test]
fn a_drawn_area_is_kept_of_what_is_calculated() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    use_tool(&mut window, "map", "Calculate");
    type_formula(&mut window, "map * 2");
    click(&mut window, "Area, pixels and storage");
    choose(&mut window, "Keep:", "A drawn rectangle");
    assert!(app(&mut window).analysing.area().is_some());
    window.get_by_label("Draw it on the map first");
    let one = click_map(&mut window, 60.0, 50.0);
    let other = click_map(&mut window, -40.0, -30.0);
    wait(&mut window, "what will be made", is_quiet);
    let result = folder.path().join("result.tif");
    make(&mut window, Maker::Analysis, &result);
    let place = info(&result).placement.unwrap();
    assert!((place.west - other.0).abs() <= 10.0 && (place.east - one.0).abs() <= 10.0);
    assert!((place.south - one.1).abs() <= 10.0 && (place.north - other.1).abs() <= 10.0);

    // Clicks belong to one drawing at a time, and to none once another tool is chosen.
    click(&mut window, "Draw again");
    assert!(app(&mut window).analysing.computing.making.is_drawing());
    click(&mut window, "More for map");
    click(&mut window, "Export");
    let is_drawing = |window: &mut Window| {
        let app = app(window);
        let makings = [&app.exporting.making, &app.analysing.computing.making];
        makings.map(Making::is_drawing)
    };
    // Both panels have such a list now.
    click(&mut window, "Close the panel Analyse");
    assert_eq!(is_drawing(&mut window), [false, false]);
    choose(&mut window, "Keep:", "A drawn rectangle");
    click(&mut window, "More for map");
    click(&mut window, "Analyse");
    assert_eq!(is_drawing(&mut window), [true, false]);
    click(&mut window, "Draw again");
    assert_eq!(is_drawing(&mut window), [false, true]);
    click(&mut window, "Close the panel Export");
    click(&mut window, "Measure length");
    assert_eq!(is_drawing(&mut window), [false, false]);
    click(&mut window, "Draw again");
    choose(&mut window, "Tool:", "Histogram");
    assert!(!app(&mut window).analysing.computing.making.is_drawing());
}

#[test]
fn calculating_neither_replaces_a_shown_file_nor_leaves_half_of_one() {
    let (folder, path) = file(test_files::write_survey);
    let mut window = open(&[&path]);
    let before = fs::read(&path).unwrap();
    use_tool(&mut window, "map", "Calculate");
    type_formula(&mut window, "map + 1");
    make(&mut window, Maker::Analysis, &path);
    window.get_by_label_contains("is shown as the layer map");
    assert!(fs::read(&path).unwrap() == before);
    click(&mut window, "Close");
    let before = names(&folder);
    for is_closing in [false, true] {
        let context = window.ctx.clone();
        let order = app(&mut window).order_for(Maker::Analysis).unwrap();
        let result = folder.path().join("result.tif");
        app(&mut window).write(Maker::Analysis, order, &context, move || Ok(Some(result)));
        wait(&mut window, "the first pixels", |app| {
            (app.analysing.computing.making.writing.as_ref())
                .is_some_and(|writing| writing.progress.done() > 0.0)
        });
        match is_closing {
            true => app(&mut window).close(),
            false => {
                window.get_by_label("Calculating from map.tif");
                click(&mut window, "Stop writing");
                wait(&mut window, "the end", is_quiet);
                assert!(app(&mut window).messages.is_empty());
            }
        }
        assert_eq!(names(&folder), before);
    }
}

#[test]
fn the_panel_for_charts_is_open_while_a_tool_has_one() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    let has_chart = |window: &Window| {
        let close = window.query_by_label("Close the panel Chart");
        close.is_some()
    };
    analyse(&mut window, "map");
    assert!(has_chart(&window));
    choose(&mut window, "Tool:", "Calculate");
    assert!(!has_chart(&window));
    choose(&mut window, "Tool:", "Profile along a line");
    assert!(has_chart(&window));
}

fn hills() -> (TempDir, PathBuf) {
    let corner = (500_000.0, 4_983_000.0);
    file(|path| test_files::write_hills(path, 32631, corner, (10.0, -10.0)))
}

#[test]
fn the_terrain_of_a_layer_becomes_a_layer() {
    let (folder, path) = hills();
    let mut window = open(&[&path]);
    use_tool(&mut window, "map", "Terrain");
    let mut results = Vec::new();
    let mut write = |window: &mut Window, name: &str| {
        wait(window, "what will be made", is_quiet);
        let result = folder.path().join(format!("{name}.tif"));
        make(window, Maker::Analysis, &result);
        results.push(stored(&result));
        assert_eq!(layers(window)[0], name);
    };
    write(&mut window, "degrees");
    click(&mut window, "In percent");
    write(&mut window, "percent");
    choose(&mut window, "Find:", "Hillshade");
    write(&mut window, "usual light");
    type_number(&mut window, "At height:", "90");
    type_number(&mut window, "Heights:", "0");
    // What is chosen for the light stays when something else is looked at.
    choose(&mut window, "Find:", "Roughness");
    choose(&mut window, "Find:", "Hillshade");
    write(&mut window, "from above");
    let [degrees, percent, usual, above] = &results[..] else {
        unreachable!()
    };
    for (degrees, percent) in degrees.iter().zip(percent) {
        let expected = degrees.to_radians().tan() * 100.0;
        assert!((percent - expected).abs() < 0.001 * expected.max(1.0));
    }
    assert!(usual.iter().any(|it| *it < 200.0));
    assert!(above.iter().all(|it| *it == 255.0));
}

#[test]
fn a_layer_is_written_in_the_colours_it_has_on_the_map() {
    let (folder, path) = hills();
    let mut window = open(&[&path]);
    use_tool(&mut window, "map", "Colours of the style");
    window.get_by_label("300 x 200 pixels of 10, 4 bands. 240.0 KB before compression.");
    let result = folder.path().join("grey.tif");
    make(&mut window, Maker::Analysis, &result);
    let is_grey = |pixel: &[f64]| pixel[0] == pixel[1];
    let pixels = |path: &Path| {
        let raster = geotiffy_core::Raster::open(path).unwrap();
        [(0, 0), (150, 90), (299, 199)].map(|(x, y)| {
            let window = geotiffy_core::Window {
                x,
                y,
                width: 1,
                height: 1,
            };
            [1, 2].map(|band| raster.read(band, window, 1, 1).unwrap()[0])
        })
    };
    assert!(pixels(&result).iter().all(|pixel| is_grey(pixel)));

    let layer = app(&mut window).map.layers()[1].id();
    let mut style = app(&mut window).style(layer).unwrap().clone();
    let Colours::Ramp { ramp, .. } = &mut style.colours else {
        panic!("{style:?}");
    };
    *ramp = geotiffy_core::Ramp::named("viridis").unwrap();
    app(&mut window).change_style(layer, style);
    wait(&mut window, "the style", is_quiet);
    let result = folder.path().join("colours.tif");
    make(&mut window, Maker::Analysis, &result);
    assert!(!pixels(&result).iter().any(|pixel| is_grey(pixel)));
}

#[test]
fn contours_are_written_to_a_file_of_lines_and_counted() {
    let (folder, path) = hills();
    let mut window = open(&[&path]);
    use_tool(&mut window, "map", "Contours");
    // The values go over some 250 metres, so a line every 10 or 20 suits.
    wait(&mut window, "what will be made", is_quiet);
    window.get_by_label("Lines over 300 x 200 pixels of 10.");
    assert!(can_write(&window));
    write_in(&mut window, "Every:", "0");
    window.get_by_label("The height from one line to the next has to be more than 0.");
    assert!(!can_write(&window));
    write_in(&mut window, "Every:", "50");
    write_in(&mut window, "From:", "-10");
    choose(&mut window, "File:", "Shapefile");
    let order = app(&mut window).order_for(Maker::Analysis).unwrap();
    assert_eq!(order.suggested_name(), "map-contours.shp");
    // The ending is added to a name without one.
    make(&mut window, Maker::Analysis, &folder.path().join("lines"));
    let lines = folder.path().join("lines.shp");
    let (found, _) = test_files::read_lines(&lines);
    let heights: Vec<f64> = found.iter().map(|line| line.height.unwrap()).collect();
    assert!(heights.iter().all(|height| (height + 10.0) % 50.0 == 0.0));
    let text = format!(
        "Wrote {} lines from -60 to 140 to {}.",
        found.len(),
        lines.display()
    );
    window.get_by_label(&text);
    assert_eq!(layers(&mut window), ["map"]);

    choose(&mut window, "Lines:", "At typed heights");
    window.get_by_label("Type the heights of the lines.");
    write_in(&mut window, "Heights:", "20; x");
    window.get_by_label("\"x\" is not a number.");
    assert!(!can_write(&window));
    write_in(&mut window, "Heights:", "20; 30.5 -10");
    choose(&mut window, "File:", "DXF, for CAD");
    let drawing = folder.path().join("lines.dxf");
    make(&mut window, Maker::Analysis, &drawing);
    let mut heights: Vec<f64> = (test_files::read_lines(&drawing).0.iter())
        .map(|line| line.points[0].2)
        .collect();
    heights.sort_by(f64::total_cmp);
    heights.dedup();
    assert_eq!(heights, [-10.0, 20.0, 30.5]);
}

/// What was chosen for one file must not cut another one without a word.
#[test]
fn contours_begin_with_the_whole_layer() {
    let (folder, path) = hills();
    let other = folder.path().join("other.tif");
    fs::copy(&path, &other).unwrap();
    let mut window = open(&[&other, &path]);
    use_tool(&mut window, "map", "Terrain");
    click(&mut window, "Area, pixels and storage");
    window.run_steps(30);
    choose(&mut window, "Keep:", "Typed limits");
    write_in(&mut window, "East:", "500100");
    choose(&mut window, "Tool:", "Contours");
    wait(&mut window, "what will be made", is_quiet);
    window.get_by_label("Lines over 300 x 200 pixels of 10.");
    choose(&mut window, "Keep:", "Typed limits");
    write_in(&mut window, "East:", "500100");
    wait(&mut window, "what will be made", is_quiet);
    window.get_by_label("Lines over 10 x 200 pixels of 10.");
    choose(&mut window, "Layer:", "other");
    wait(&mut window, "what will be made", is_quiet);
    window.get_by_label("Lines over 300 x 200 pixels of 10.");
}

#[test]
fn files_beside_a_new_shapefile_are_not_replaced_unasked() {
    let (folder, path) = hills();
    let mut window = open(&[&path]);
    let table = folder.path().join("lines.dbf");
    fs::write(&table, "another table").unwrap();
    use_tool(&mut window, "map", "Contours");
    choose(&mut window, "File:", "Shapefile");
    let lines = folder.path().join("lines.shp");
    make(&mut window, Maker::Analysis, &lines);
    window.get_by_label_contains("lines.dbf exists already");
    assert!(!lines.exists());
    assert_eq!(fs::read(&table).unwrap(), b"another table");
    // Once the dialog has asked about the Shapefile itself, its other files go with it.
    fs::write(&lines, "an old one").unwrap();
    make(&mut window, Maker::Analysis, &lines);
    window.get_by_label_contains("Wrote ");
    assert!(!test_files::read_lines(&lines).0.is_empty());
}

/// What the button in "Results" would save, saved without a dialog.
fn save_sums(window: &mut Window, result: &Path) -> String {
    let context = window.ctx.clone();
    let app_now = app(window);
    let rasters = candidates(&app_now.map, &app_now.shown);
    let Some(Action::SaveTable { table, sources, .. }) = app_now.analysing.summing.table() else {
        panic!("there is nothing to save");
    };
    assert!(
        sources
            .iter()
            .all(|file| rasters.iter().any(|it| it.source.file.path() == *file))
    );
    let chosen = result.to_owned();
    app(window).write_table(*table, sources, &context, move || Ok(Some(chosen)));
    wait(window, "the table", is_quiet);
    fs::read_to_string(result).unwrap()
}

fn is_enabled(window: &Window, button: &str) -> bool {
    let button = window.get_by_role_and_label(egui::Role::Button, button);
    !button.accesskit_node().is_disabled()
}

#[test]
fn zones_are_the_polygons_of_a_file_or_the_values_of_a_layer() {
    let (folder, path) = hills();
    let codes = folder.path().join("codes.tif");
    test_files::write_codes(&codes, 300, 200);
    let mut window = open(&[&codes, &path]);
    use_tool(&mut window, "map", "Zones");
    window.get_by_label("Choose a file with polygons");
    assert!(!is_enabled(&window, "Sum up"));

    let areas = folder.path().join("areas.geojson");
    let square = |name: &str, west: f64| {
        let (east, south, north) = (west + 0.002, 44.99, 44.992);
        format!(
            r#"{{"type": "Feature", "properties": {{"field": "{name}"}}, "geometry": {{"type": "Polygon",
                "coordinates": [[[{west}, {south}], [{east}, {south}], [{east}, {north}], [{west}, {north}], [{west}, {south}]]]}}}}"#
        )
    };
    let features = [square("Upper field", 3.01), square("Lower field", 3.02)].join(",");
    let text = format!(r#"{{"type": "FeatureCollection", "features": [{features}]}}"#);
    fs::write(&areas, text).unwrap();
    let context = window.ctx.clone();
    let load = areas.clone();
    let job = Job::start(&context, move || Polygons::load(&load).map(Some));
    app(&mut window).choosing_polygons = Some((PolygonsFor::Summing, job));
    wait(&mut window, "the polygons", is_quiet);
    window.get_by_label("areas.geojson");
    choose(&mut window, "Names:", "field");
    // Another file may not have that column.
    let other = folder.path().join("other.geojson");
    fs::write(
        &other,
        fs::read_to_string(&areas)
            .unwrap()
            .replace("field\"", "owner\""),
    )
    .unwrap();
    for (file, names) in [(&other, "Their numbers"), (&areas, "field")] {
        let polygons = Polygons::load(file).unwrap();
        app(&mut window).analysing.summing.use_polygons(polygons);
        window.run_steps(2);
        let list = window.get_by_role_and_label(egui::Role::ComboBox, "Names:");
        assert_eq!(
            list.accesskit_node().value().as_deref(),
            Some("Their numbers"),
            "{names}"
        );
        choose(&mut window, "Names:", names);
    }
    click(&mut window, "Sum up");
    wait(&mut window, "the numbers", is_quiet);
    window.get_by_label("Zones of map");
    window.get_by_label("Upper field");
    let csv = save_sums(&mut window, &folder.path().join("zones.csv"));
    assert_eq!(csv.lines().count(), 3);
    assert!(csv.lines().nth(2).unwrap().starts_with("Lower field,"));
    window.get_by_label("Save the zones as CSV");

    choose(&mut window, "Zones:", "The values of a layer");
    // The only other layer is the one that is offered.
    window.get_by_role_and_label(egui::Role::ComboBox, "Their layer:");
    click(&mut window, "Sum up");
    wait(&mut window, "the numbers", is_quiet);
    for pixels in ["30199", "29800"] {
        window.get_by_label(pixels);
    }
    let csv = save_sums(&mut window, &folder.path().join("classes.csv"));
    let zones: Vec<_> = csv.lines().map(|row| row.split(',').next()).collect();
    assert_eq!(zones[1..], [Some("10"), Some("30"), Some("77")]);
    // They are gone when the layer with the zones is.
    click(&mut window, "More for codes");
    click(&mut window, "Remove from the map");
    window.run_steps(2);
    assert!(window.query_by_label("30199").is_none());
    window.get_by_label("There is no other layer");
    assert!(!is_enabled(&window, "Sum up"));
}

#[test]
fn a_volume_is_measured_inside_a_drawn_outline() {
    let (folder, path) = hills();
    let mut window = open(&[&path]);
    click(&mut window, "Measure length");
    use_tool(&mut window, "map", "Volume");
    // The outline can be drawn at once.
    assert!(app(&mut window).measuring.is_none());
    assert!(app(&mut window).analysing.is_drawing());
    assert!(!is_enabled(&window, "Measure"));
    let corners = [(-60.0, -30.0), (60.0, -30.0), (60.0, 30.0), (-60.0, 30.0)];
    let places = corners.map(|(x, y)| click_map(&mut window, x, y));
    window.key_press(Key::Enter);
    window.run_steps(2);
    click(&mut window, "Measure");
    wait(&mut window, "the volume", is_quiet);
    window.get_by_label("Volume of map");
    for label in ["Above the base", "Below the base", "Net", "Base"] {
        window.get_by_label(label);
    }
    // As the engine finds it for the same outline.
    let raster = geotiffy_core::Raster::open(&path).unwrap();
    let crs = raster.info().crs.clone();
    let outlines = geotiffy_core::Outlines::one(vec![places.to_vec()], crs);
    let measure = |base: geotiffy_core::Base| {
        let mut go_on = |_| std::ops::ControlFlow::Continue(());
        let found = raster
            .volumes(1, Some(&outlines), &base, &mut go_on)
            .unwrap();
        found.table().csv()
    };
    let saved = |window: &mut Window, name: &str| {
        let csv = save_sums(window, &folder.path().join(name));
        csv.trim_start_matches('\u{feff}').to_owned()
    };
    let plane = geotiffy_core::Base::Rim(geotiffy_core::Rim::Plane);
    assert_eq!(saved(&mut window, "plane.csv"), measure(plane));

    // The same outline can be a zone.
    choose(&mut window, "Tool:", "Zones");
    choose(&mut window, "Zones:", "A drawn outline");
    click(&mut window, "Sum up");
    wait(&mut window, "the numbers", is_quiet);
    for label in ["Pixels", "Mean", "Standard deviation", "Sum"] {
        window.get_by_label(label);
    }
    choose(&mut window, "Tool:", "Volume");

    choose(&mut window, "Base:", "Typed height");
    window.get_by_label("Type the height of the base");
    assert!(!is_enabled(&window, "Measure"));
    write_in(&mut window, "Height:", "42.5");
    click(&mut window, "Measure");
    wait(&mut window, "the volume", is_quiet);
    window.get_by_label_contains("42.50");
    let level = geotiffy_core::Base::Level(42.5);
    assert_eq!(saved(&mut window, "level.csv"), measure(level));

    // Everything has no outline, so no base follows from one.
    choose(&mut window, "Within:", "Everything");
    assert!(app(&mut window).analysing.drawn().is_none());
    choose(&mut window, "Base:", "Lowest of the outline");
    assert!(app(&mut window).analysing.drawn().is_some());
    choose(&mut window, "Base:", "Another layer");
    window.get_by_label("There is no other layer");
    // The outline goes with the tool.
    choose(&mut window, "Tool:", "Histogram");
    assert!(app(&mut window).analysing.drawn().is_none());
}

#[test]
fn a_volume_that_cannot_be_measured_says_why() {
    let (_folder, path) = hills();
    let holes: Vec<_> = (0..200)
        .flat_map(|y| (0..300).map(move |x| (x, y)))
        .collect();
    test_files::make_holes(&path, &holes);
    let mut window = open(&[&path]);
    use_tool(&mut window, "map", "Volume");
    for (x, y) in [(-60.0, -30.0), (60.0, -30.0), (0.0, 30.0)] {
        click_map(&mut window, x, y);
    }
    window.key_press(Key::Enter);
    window.run_steps(2);
    click(&mut window, "Measure");
    wait(&mut window, "the answer", is_quiet);
    window.get_by_label_contains("The volume cannot be measured: ");
    window.get_by_label_contains("there are no heights along the outline");
    assert!(
        window
            .query_by_label("The numbers are in the panel Results.")
            .is_none()
    );
}

#[test]
fn a_volume_says_when_its_outline_crosses_a_gap() {
    let (folder, path) = hills();
    let ground = folder.path().join("ground.tif");
    fs::copy(&path, &ground).unwrap();
    // The upper half has no data.
    let holes: Vec<_> = (0..100)
        .flat_map(|y| (0..300).map(move |x| (x, y)))
        .collect();
    test_files::make_holes(&path, &holes);
    let mut window = open(&[&ground, &path]);
    use_tool(&mut window, "map", "Volume");
    for (x, y) in [(-60.0, -60.0), (60.0, -60.0), (60.0, 60.0), (-60.0, 60.0)] {
        click_map(&mut window, x, y);
    }
    window.key_press(Key::Enter);
    window.run_steps(2);
    click(&mut window, "Measure");
    wait(&mut window, "the volume", is_quiet);
    window.get_by_label("Without data");
    window.get_by_label_contains(" % of the outline has heights, so the base is uncertain.");

    // Against another layer, whose loss makes the numbers worthless.
    choose(&mut window, "Base:", "Another layer");
    window.get_by_role_and_label(egui::Role::ComboBox, "Base layer:");
    click(&mut window, "Measure");
    wait(&mut window, "the volume", is_quiet);
    assert!(window.query_by_label_contains("is uncertain").is_none());
    assert!(window.query_all_by_label("0.00 m³").count() >= 3);
    click(&mut window, "More for ground");
    click(&mut window, "Remove from the map");
    window.run_steps(2);
    assert!(window.query_by_label("Volume of map").is_none());
}
