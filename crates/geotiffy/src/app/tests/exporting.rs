//! The panel "Export": parts, coordinate systems, bands, merging, and what an export must not replace.

use super::*;

/// Opens the panel to export the top layer.
fn open_export(path: &Path) -> Window {
    let mut window = open(&[path]);
    click(&mut window, "More for map");
    click(&mut window, "Export");
    wait(&mut window, "what will be made", is_quiet);
    window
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
    assert!(window.query_by_label("Smooth what is filled").is_none());
    write_in(&mut window, "Fill gaps:", "far");
    window.get_by_label("The distance to fill gaps from has to be a whole number");
    write_in(&mut window, "Fill gaps:", "5");
    let result = folder.path().join("result.tif");
    export(&mut window, &result);
    assert_eq!(three_pixels(&result, 1), [20.0, 20.0, 20.0]);
}

#[test]
fn what_an_export_fills_is_smoothed_only_when_the_user_says_so() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let (hole, beside) = ((52, 41), (49, 41));
    let holes: Vec<_> = (50..56)
        .flat_map(|x| (38..44).map(move |y| (x, y)))
        .collect();
    test_files::make_holes(&path, &holes);
    let mut window = open_export(&path);
    write_in(&mut window, "Fill gaps:", "20");
    let exported = |name: &str, window: &mut Window| {
        wait(window, "what will be made", is_quiet);
        let result = folder.path().join(name);
        export(window, &result);
        [hole, beside].map(|pixel| editing::held(&result, pixel))
    };
    let plain = exported("plain.tif", &mut window);
    click(&mut window, "Smooth what is filled");
    type_number(&mut window, "Radius:", "7");
    let smooth = exported("smooth.tif", &mut window);
    assert_ne!(plain[0], smooth[0]);
    assert_eq!(plain[1], smooth[1]);
    click(&mut window, "Smooth what is filled");
    assert_eq!(exported("again.tif", &mut window), plain);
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
