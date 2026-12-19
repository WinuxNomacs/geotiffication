//! Opening files, layers, overviews, the map, clicks on it, measuring, and saving a picture.

use super::*;

#[test]
fn an_empty_window_says_what_to_do() {
    let window = window();
    window.get_by_label("Drop rasters, vector files or a project here, or choose File, Open");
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
    assert_eq!(app.map.crs().unwrap().epsg, Some(32631));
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
fn a_large_file_gets_overviews_without_being_asked_and_old_ones_are_replaced_on_request() {
    let (folder, path) = file(test_files::write_survey);
    let mut window = open(&[&path]);
    assert_eq!(names(&folder), ["map.tif", "map.tif.ovr"]);
    let shown = app(&mut window).shown.values().next().unwrap();
    assert!(matches!(shown.overviews, Overviews::Fine) && shown.problem.is_none());
    assert!(app(&mut window).messages.is_empty());
    app(&mut window).close();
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
    assert_eq!(app.map.crs().unwrap().epsg, Some(3857));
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
    window.get_by_label("Drop rasters, vector files or a project here, or choose File, Open");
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
    let mut order = order;
    let saving::Content::Raster(file, _) = &mut order.layers[0].content else {
        panic!("not a raster")
    };
    *file = LayerFile::new(at("gone.tif"));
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

#[test]
fn a_layer_opened_for_another_coordinate_system_still_gets_its_right_place() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    for name in ["one.tif", "two.tif"] {
        test_files::write_hills(&at(name), 32617, (500_000.0, 4_500_000.0), (2.0, -2.0));
    }
    let mut window = open(&[&at("one.tif")]);
    let context = window.ctx.clone();
    let old = app(&mut window).map.crs().cloned().unwrap();
    let new = Crs::from_epsg(4326).unwrap();
    let opened = |name: &str| jobs::open(&LayerFile::new(at(name)), Some(&old), None).unwrap();
    let right = |window: &mut Window| {
        let state = app(window);
        assert_eq!(state.map.crs(), Some(&new));
        state.shown.values().all(|shown| {
            shown.position == jobs::place(&shown.file, Some(&new)) && shown.position.is_ok()
        })
    };
    // Added while the other layer is looking for its place.
    app(&mut window).change_crs(new.clone(), &context);
    let two = app(&mut window).add(opened("two.tif"), &context);
    wait(&mut window, "the places", is_quiet);
    assert!(right(&mut window));
    // Begun before, and done after.
    app(&mut window).refresh(two, opened("two.tif"), &context);
    wait(&mut window, "the place", is_quiet);
    assert!(right(&mut window));

    // A new map has nothing to do with it.
    app(&mut window).change_crs(old.clone(), &context);
    app(&mut window).new_map(&context);
    thread::sleep(Duration::from_millis(200));
    wait(&mut window, "nothing", is_quiet);
    assert!(app(&mut window).map.crs().is_none());
}

#[test]
fn many_messages_leave_the_map_in_sight_and_close_together() {
    let mut window = window();
    let messages = (1..=60).map(|number| format!("Message {number}"));
    app(&mut window).messages.extend(messages);
    window.run_steps(4);
    let top = window.get_by_label("Close all messages").rect().top();
    assert!(top > app(&mut window).canvas.center().y, "{top}");
    // The last ones are seen first.
    window.get_by_label("Message 60");
    click(&mut window, "Close all messages");
    assert!(app(&mut window).messages.is_empty());
}

#[test]
fn keys_that_end_typing_do_not_end_what_is_drawn_on_the_map() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    click(&mut window, "More for map");
    click(&mut window, "Style");
    click(&mut window, "Measure length");
    click_map(&mut window, 0.0, 0.0);
    click_map(&mut window, 60.0, 0.0);
    let places = |window: &mut Window| {
        let measuring = app(window).measuring.as_ref();
        measuring.map(|it| (it.line().map(<[_]>::len), it.is_finished()))
    };
    for key in [Key::Escape, Key::Enter] {
        let field = window.get_all_by_role(egui::Role::TextInput).next();
        field.unwrap().focus();
        window.run_steps(2);
        window.key_press(key);
        window.run_steps(2);
        assert_eq!(places(&mut window), Some((Some(2), false)), "{key:?}");
    }
    // A menu that the key closes is no reason either.
    click(&mut window, "File");
    window.key_press(Key::Escape);
    window.run_steps(2);
    assert_eq!(places(&mut window), Some((Some(2), false)));
    window.key_press(Key::Escape);
    window.run_steps(2);
    assert_eq!(places(&mut window), Some((None, false)));
}

#[test]
fn a_clicked_place_is_named_in_the_new_coordinate_system() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    click_map(&mut window, 0.0, 0.0);
    wait(&mut window, "the values", is_quiet);
    let context = window.ctx.clone();
    app(&mut window).change_crs(Crs::from_epsg(4326).unwrap(), &context);
    wait(&mut window, "the new system", is_quiet);
    let state = app(&mut window);
    let place = state.identified.as_ref().unwrap().place();
    assert!(place.0.abs() <= 180.0);
    let text = status::place_text(place, state.view.unwrap().scale);
    window.get_by_label(&text);
}

#[test]
fn the_window_rests_while_a_tool_waits_for_a_click() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    click(&mut window, "More for map");
    click(&mut window, "Export");
    click(&mut window, "Measure length");
    choose(&mut window, "Keep:", "A drawn rectangle");
    // Only one tool takes the clicks.
    assert!(app(&mut window).measuring.is_none());
    assert!(app(&mut window).exporting.making.is_drawing());
    click_map(&mut window, 0.0, 0.0);
    window.run_steps(60);
    let output = window.output().viewport_output.get(&egui::ViewportId::ROOT);
    let delay = output.unwrap().repaint_delay;
    assert!(delay > Duration::from_millis(50), "{delay:?}");
}

#[test]
fn every_panel_at_a_side_can_be_seen() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    for panel in ["Style", "Export", "Analyse", "Edit"] {
        click(&mut window, "More for map");
        let entry = window.get_by_role_and_label(egui::Role::Button, panel);
        entry.click();
        window.run_steps(4);
    }
    wait(&mut window, "the panels", is_quiet);
    for panel in ["Style", "Export", "Analyse", "Edit"] {
        let title = window
            .get_by_label(&format!("Close the panel {panel}"))
            .rect();
        assert!(title.bottom() + 60.0 < 700.0, "{panel}: {title}");
    }
    // They take the room that there is.
    let last = window.get_by_label("Close the panel Edit").rect();
    assert!(last.top() > 350.0, "{last}");
}
