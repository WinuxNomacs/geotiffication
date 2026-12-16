//! The panel "Style": ranges, colours, classes, values, relief, finishing, and style files.

use super::*;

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
fn of_complex_numbers_the_real_part_is_shown_and_that_is_said() {
    let (_folder, path) = file(test_files::write_complex);
    let mut window = open(&[&path]);
    click(&mut window, "More for map");
    click(&mut window, "Style");
    choose(&mut window, "Range:", "Lowest to highest");
    assert_eq!(range(&mut window, 0), (3.0, 5.0));
    window.get_by_label("Of its complex numbers only the real part is shown.");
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
fn a_file_without_data_says_so_for_a_range_classes_and_unique_values() {
    let (_folder, path) = file(test_files::write_nothing);
    let mut window = open_styled(&path);
    window.get_by_label("The file has no pixels with data.");
    for kind in ["Classes", "Unique values"] {
        choose(&mut window, "Show as:", kind);
        window.get_by_label("The file has no pixels with data.");
    }
}

#[test]
fn a_range_or_values_that_cannot_be_found_leave_the_old_ones_and_say_why() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_styled(&path);
    let before = range(&mut window, 0);
    let shown = app(&mut window).shown.values_mut().next().unwrap();
    shown.file = LayerFile::new(path.with_file_name("gone.tif"));
    choose(&mut window, "Range:", "Lowest to highest");
    assert_eq!(range(&mut window, 0), before);
    window.get_by_label_contains("cannot open");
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

#[test]
fn the_legend_shows_what_the_values_stand_for_and_the_panel_what_is_stored() {
    let (_folder, path) = file(|path| {
        test_files::write_codes(path, 300, 200);
        test_files::describe_band(path);
    });
    let mut window = open_styled(&path);
    // 10 to 77 stand for tenths above -20.
    type_into(&mut window, 0, "10");
    type_into(&mut window, 1, "77");
    window.get_by_label("-19");
    window.get_by_label("-12.3");
    window.get_by_label(
        "The numbers here are those stored in the file. They stand for themselves × 0.1 - 20.",
    );
    let mut classes = geotiffy_core::Classes::new(
        geotiffy_core::Channel::new(1, geotiffy_core::Rule::Typed),
        geotiffy_core::Split::Typed,
        1,
        geotiffy_core::Ramp::Viridis,
    );
    classes.set_count(3);
    classes.set_limit(1, 50.0);
    classes.set_limit(0, 10.0);
    let names = |scale| super::super::legend::class_names(&classes, (scale, 0.0));
    assert_eq!(names(0.1), ["below 1", "1 to 5", "5 and more"]);
    assert_eq!(names(-1.0), ["above -10", "-50 to -10", "-50 and less"]);
}

#[test]
fn limits_close_to_each_other_can_be_told_apart_and_typed() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_styled(&path);
    choose(&mut window, "Show as:", "Classes");
    type_number(&mut window, "Classes:", "4");
    choose(&mut window, "Limits:", "Typed in");
    let state = app(&mut window);
    let layer = state.map.layers()[0].id();
    let mut style = state.style(layer).unwrap().clone();
    let Colours::Classes(some) = &mut style.colours else {
        panic!("no classes");
    };
    for (index, limit) in [(0, 0.001), (1, 0.002), (2, 5000.0)] {
        some.set_limit(index, limit);
    }
    state.change_style(layer, style);
    wait(&mut window, "the style", is_quiet);
    window.get_by_label("0.001 to 0.002");
    let field = window
        .get_all_by_role(egui::Role::SpinButton)
        .find(|it| it.value().is_some_and(|value| value.starts_with("0.002")));
    field.expect("a field for the second limit").click();
    window.run_steps(2);
    window.key_press_modifiers(Modifiers::COMMAND, Key::A);
    window.event(egui::Event::Text("0.0020001".into()));
    window.step();
    window.key_press(Key::Enter);
    window.run_steps(2);
    wait(&mut window, "the style", is_quiet);
    assert_eq!(classes(&mut window).limits()[1], 0.0020001);
}

#[test]
fn a_range_that_makes_no_sense_goes_when_something_else_is_chosen() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_styled(&path);
    type_into(&mut window, 0, "many");
    let problem = "Both have to be numbers, such as 12.5";
    window.get_by_label(problem);
    choose(&mut window, "Range:", "Lowest to highest");
    assert!(window.query_by_label(problem).is_none());
}
