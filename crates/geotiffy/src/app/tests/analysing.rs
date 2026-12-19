//! The panel "Analyse": charts, counts, formulas, tables of new values, terrain, contours, zones and volumes.

use super::*;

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
    // The window is 1000 x 700, and the panels Layers and Results are on the left at first.
    let is_left = |rect: egui::Rect| rect.max.x < 300.0;
    let is_right = |rect: egui::Rect| rect.min.x > 700.0;
    // Between the panels on either side.
    let is_below =
        |rect: egui::Rect| rect.min.y > 450.0 && rect.min.x > 280.0 && rect.max.x < 720.0;
    // Over the map, where it was before it was docked.
    let is_floating = |rect: egui::Rect| rect.max.y < 450.0 && rect.min.x > 280.0;
    for (place, is_there) in [
        ("Dock on the left", &is_left as &dyn Fn(egui::Rect) -> bool),
        ("Dock on the right", &is_right),
        ("Dock at the bottom", &is_below),
        ("Float", &is_floating),
    ] {
        click(&mut window, "Move the panel Chart");
        click(&mut window, place);
        // Its size stays the same from one frame to the next.
        let before = chart(&window);
        window.run_steps(5);
        assert_eq!(chart(&window), before, "{place}");
        assert!(
            before.width() > 150.0 && before.height() > 60.0 && is_there(before),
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
fn a_calculation_that_is_stopped_or_cut_off_by_closing_leaves_no_trace() {
    let (folder, path) = file(test_files::write_survey);
    let mut window = open(&[&path]);
    use_tool(&mut window, "map", "Calculate");
    type_formula(&mut window, "map + 1");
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
    // The lines are a layer of the map now.
    wait(&mut window, "the lines", is_quiet);
    assert_eq!(layers(&mut window), ["lines", "map"]);
    // So their file is not written over.
    make(&mut window, Maker::Analysis, &lines);
    window.get_by_label_contains("is shown as the layer lines");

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

#[test]
fn contours_in_a_drawing_lie_on_their_raster_also_on_a_map_in_another_system() {
    let (folder, path) = hills();
    let mut window = open(&[&path]);
    let context = window.ctx.clone();
    app(&mut window).change_crs(Crs::from_epsg(4326).unwrap(), &context);
    wait(&mut window, "the places", is_quiet);
    use_tool(&mut window, "map", "Contours");
    wait(&mut window, "what will be made", is_quiet);
    write_in(&mut window, "Every:", "50");
    choose(&mut window, "File:", "DXF, for CAD");
    // A drawing names no coordinate system. Its numbers are those of the raster, in metres.
    make(
        &mut window,
        Maker::Analysis,
        &folder.path().join("lines.dxf"),
    );
    wait(&mut window, "the lines", is_quiet);
    assert_eq!(layers(&mut window), ["lines", "map"]);
    let app = app(&mut window);
    let lines = app.map.layers()[0].id();
    let LayerData::Vector(vector) = &app.map.layers()[0].data else {
        panic!("not a vector")
    };
    assert_eq!(vector.assumed.as_ref().unwrap().epsg, Some(32631));
    let (lines, raster) = (app.vector_extent(lines).unwrap(), app.everything().unwrap());
    assert!(lines.west >= raster.west - 0.01 && lines.east <= raster.east + 0.01);
    assert!(lines.west < 4.0, "in degrees, as the map is: {lines:?}");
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

#[test]
fn counted_values_stay_when_overviews_are_built_and_can_be_closed() {
    let (_folder, path) = file(|path| test_files::write_codes(path, 300, 200));
    let mut window = open(&[&path]);
    click_map(&mut window, -50.0, 0.0);
    wait(&mut window, "the values", is_quiet);
    analyse(&mut window, "map");
    choose(&mut window, "Tool:", "Count values");
    click(&mut window, "Count");
    wait(&mut window, "the numbers", is_quiet);
    let layer = app(&mut window).map.layers()[0].id();
    app(&mut window).to_build.push_back((layer, false));
    wait(&mut window, "the overviews", is_quiet);
    window.get_by_label("30199");
    window.get_by_label_contains("Column ");
    // A file that may hold something else by now says why its numbers are gone, and is asked again at the clicked place.
    click(&mut window, "More for map");
    click(&mut window, "Reload");
    wait(&mut window, "the file", is_quiet);
    window.get_by_label("It cannot be counted: map has changed, or is gone. Start again.");
    window.get_by_label_contains("Column ");

    click(&mut window, "Count");
    wait(&mut window, "the numbers", is_quiet);
    click(&mut window, "Close the numbers");
    assert!(window.query_by_label("30199").is_none());
}

#[test]
fn counted_values_have_names_only_from_a_style_of_their_band() {
    let (_folder, path) = file(|path| {
        let place = (500_000.0, 4_983_000.0);
        test_files::write_bytes(path, (40, 30, 2), place, 10.0, |x, _, band| match band {
            0 => 1 + (x % 2) as u8,
            _ => 1 + (x % 3) as u8,
        });
    });
    let mut window = open(&[&path]);
    let state = app(&mut window);
    let layer = state.map.layers()[0].id();
    let mut values = geotiffy_core::UniqueValues::new(1);
    values.add(1.0, None);
    values.values_mut()[0].name = "Forest".into();
    let mut style = state.style(layer).unwrap().clone();
    style.colours = Colours::Values(values);
    state.change_style(layer, style);
    wait(&mut window, "the style", is_quiet);
    analyse(&mut window, "map");
    choose(&mut window, "Tool:", "Count values");
    // Besides the legend, which names them always.
    let named = |window: &Window| window.query_all_by_label_contains("Forest").count() > 1;
    for (band, is_named) in [("1", true), ("2", false)] {
        choose(&mut window, "Band:", band);
        click(&mut window, "Count");
        wait(&mut window, "the numbers", is_quiet);
        assert_eq!(named(&window), is_named, "{band}");
    }
}

#[test]
fn a_new_outline_takes_the_numbers_of_the_old_one_away() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path]);
    use_tool(&mut window, "map", "Volume");
    let draw = |window: &mut Window| {
        for (x, y) in [(-50.0, -50.0), (50.0, -50.0), (0.0, 50.0)] {
            click_map(window, x, y);
        }
        window.key_press(Key::Enter);
        window.run_steps(3);
    };
    draw(&mut window);
    click(&mut window, "Measure");
    wait(&mut window, "the volume", is_quiet);
    window.get_by_label("Volume of map");
    click(&mut window, "Draw again");
    window.run_steps(2);
    assert!(window.query_by_label("Volume of map").is_none());
}
