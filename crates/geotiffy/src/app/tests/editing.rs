//! The panel "Edit", and what the window does so that no edit is lost.

use eframe::egui::{Vec2, ViewportEvent, ViewportId};

use super::*;
use crate::app::editing::Step;
use crate::app::styling::band_name;

/// Opens the panel to change a layer.
pub(super) fn edit(window: &mut Window, layer: &str) {
    click(window, &format!("More for {layer}"));
    // The title of the panel says the same.
    window
        .get_by_role_and_label(egui::Role::Button, "Edit")
        .click();
    window.run_steps(6);
    wait(window, "the file to be looked at", is_quiet);
}

fn open_to_edit(path: &Path) -> Window {
    let mut window = open(&[path]);
    edit(&mut window, "map");
    window
}

/// Presses a button and waits until what it does is done.
fn press(window: &mut Window, button: &str) {
    click(window, button);
    wait(window, "the edit", is_quiet);
}

/// Clicks on the map, and returns the column and the row of the pixel there.
fn click_pixel(window: &mut Window, x: f32, y: f32) -> (usize, usize) {
    let (x, y) = click_map(window, x, y);
    wait(window, "the values", is_quiet);
    let column = (x - 500_000.0) / 10.0;
    (column as usize, ((4_983_000.0 - y) / 10.0) as usize)
}

/// What a file holds at a pixel.
pub fn held(path: &Path, (x, y): (usize, usize)) -> f64 {
    let pixel = geotiffy_core::Window {
        x,
        y,
        width: 1,
        height: 1,
    };
    let raster = geotiffy_core::Raster::open(path).unwrap();
    raster.read(1, pixel, 1, 1).unwrap()[0]
}

fn own(pixel: (usize, usize)) -> f64 {
    f64::from(test_files::value(pixel.0, pixel.1))
}

/// Gives the pixel in the middle of the map a value.
fn change_pixel(window: &mut Window, value: &str) -> (usize, usize) {
    let pixel = click_pixel(window, 0.0, 0.0);
    write_in(window, "Value:", value);
    press(window, "Change the pixels");
    pixel
}

fn layer(window: &mut Window, place: usize) -> LayerId {
    app(window).map.layers()[place].id()
}

const MARK: &str = "Edited, and not saved yet.";

fn is_marked(window: &Window) -> bool {
    window.query_by_label(MARK).is_some()
}

#[test]
fn a_clicked_pixel_gets_a_value_which_can_be_taken_back_and_made_again() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let before = fs::read(&path).unwrap();
    let mut window = open_to_edit(&path);
    window.get_by_label("Click on a pixel of the layer on the map.");
    for button in ["Undo", "Redo", "Save", "Change the pixels"] {
        assert!(!is_enabled(&window, button), "{button}");
    }
    let pixel = click_pixel(&mut window, 0.0, 0.0);
    window.get_by_label(&format!("Column {} and row {}.", pixel.0, pixel.1));
    window.get_by_label("Type the new value.");
    write_in(&mut window, "Value:", "many");
    window.get_by_label("The new value has to be a number.");
    let colour_before = colour(&mut window);
    write_in(&mut window, "Value:", "1000.5");
    press(&mut window, "Change the pixels");
    window.get_by_label("1 pixel set to 1000.5.");
    // The panel with the results asks for the value again.
    window.get_by_label("1000.5");
    assert!(is_marked(&window));
    assert!(colour(&mut window) != colour_before);

    press(&mut window, "Undo");
    window.get_by_label(&own(pixel).to_string());
    assert!(!is_marked(&window) && !is_enabled(&window, "Undo"));
    assert_eq!(colour(&mut window), colour_before);
    press(&mut window, "Redo");
    window.get_by_label("1000.5");
    press(&mut window, "Change the pixels");
    window.get_by_label("The pixels were like that already, so nothing has changed.");

    for (keys, key, value) in [
        (Modifiers::COMMAND, Key::Z, own(pixel)),
        (Modifiers::COMMAND, Key::Y, 1000.5),
        (Modifiers::COMMAND, Key::Z, own(pixel)),
        (Modifiers::COMMAND | Modifiers::SHIFT, Key::Z, 1000.5),
    ] {
        window.key_press_modifiers(keys, key);
        window.run_steps(2);
        wait(&mut window, "the key", is_quiet);
        window.get_by_label(&value.to_string());
    }
    // While typing, the keys are for the text.
    window
        .get_by_role_and_label(egui::Role::TextInput, "Value:")
        .focus();
    window.step();
    window.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    window.run_steps(2);
    wait(&mut window, "nothing", is_quiet);
    assert!(is_marked(&window));
    // Nor are they for edits when the panel is closed.
    click(&mut window, "Close the panel Edit");
    window.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    window.run_steps(2);
    wait(&mut window, "nothing", is_quiet);
    assert!(is_marked(&window));
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(names(&folder), ["map.tif"]);
}

#[test]
fn every_tool_sees_edits_that_are_not_saved() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_to_edit(&path);
    choose(&mut window, "Change:", "A drawn outline");
    window.get_by_label_contains("Click around it on the map");
    for (x, y) in [(-60.0, 50.0), (60.0, 50.0), (60.0, -50.0)] {
        click_map(&mut window, x, y);
    }
    window.key_press(Key::Enter);
    window.run_steps(2);
    write_in(&mut window, "Value:", "-500");
    press(&mut window, "Change the pixels");
    window.get_by_label_contains(" pixels set to -500.");

    analyse(&mut window, "map");
    let counts = folder.path().join("counts.csv");
    let csv = save_chart(&mut window, &counts);
    assert!(csv.lines().nth(1).unwrap().starts_with("-500,"), "{csv}");
    click(&mut window, "Close the panel Chart");

    click(&mut window, "More for map");
    click(&mut window, "Export");
    wait(&mut window, "what will be made", is_quiet);
    let result = folder.path().join("result.tif");
    export(&mut window, &result);
    let (inside, outside) = ((160, 110), (10, 10));
    assert_eq!(
        [held(&result, inside), held(&result, outside)],
        [-500.0, own(outside)]
    );
    assert_eq!(held(&path, inside), own(inside));
}

#[test]
fn an_outline_or_the_polygons_of_a_file_lose_their_data() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_to_edit(&path);
    choose(&mut window, "They are:", "Set to no data");
    assert!(window.query_by_label("Value:").is_none());
    choose(&mut window, "Change:", "The polygons of a file");
    window.get_by_label("Choose a GeoJSON file or a Shapefile.");
    // A part of the first column, in the system of the file.
    let areas = folder.path().join("areas.shp");
    let outline = [
        (5e5, 4.983e6),
        (500_010.0, 4.983e6),
        (500_010.0, 4.9829e6),
        (5e5, 4.9829e6),
    ];
    test_files::write_shapefile(&areas, &[&outline], Some(32631));
    let context = window.ctx.clone();
    let job = Job::start(&context, move || Polygons::load(&areas).map(Some));
    app(&mut window).choosing_polygons = Some((PolygonsFor::Editing, job));
    wait(&mut window, "the polygons", is_quiet);
    press(&mut window, "Change the pixels");
    window.get_by_label("10 pixels without data now.");
    press(&mut window, "Save");
    let missing = test_files::NODATA;
    assert_eq!(
        [held(&path, (0, 9)), held(&path, (1, 9))],
        [missing, own((1, 9))]
    );
    assert_eq!(
        [held(&path, (0, 0)), held(&path, (0, 10))],
        [missing, own((0, 10))]
    );
}

#[test]
fn bands_get_values_of_their_own_or_stay_as_they_are() {
    let (_folder, path) = file(test_files::write_satellite);
    let mut window = open_to_edit(&path);
    choose(&mut window, "Change:", "Everything");
    let count = info(&path).bands.len();
    for band in 1..=count {
        if band > 2 {
            let label = format!("Change {}", band_name(&info(&path), band));
            click(&mut window, &label);
        }
    }
    let change = |band| format!("Change {}", band_name(&info(&path), band));
    click(&mut window, &change(1));
    click(&mut window, &change(2));
    window.get_by_label("Choose at least one band.");
    click(&mut window, &change(1));
    click(&mut window, &change(2));
    write_in(&mut window, "Value of band 1", "17");
    window.get_by_label("Type the new value.");
    write_in(&mut window, "Value of band 2", "18.4");
    press(&mut window, "Change the pixels");
    window.get_by_label_contains("set to 17, 18. The file cannot hold 17, 18.4 exactly.");
    press(&mut window, "Save");
    let raster = geotiffy_core::Raster::open(&path).unwrap();
    let pixel = geotiffy_core::Window {
        x: 40,
        y: 30,
        width: 1,
        height: 1,
    };
    let value = |band| raster.read(band, pixel, 1, 1).unwrap()[0];
    assert_eq!([value(1), value(2)], [17.0, 18.0]);
    assert!(value(3) != 17.0 && value(3) != 18.0);
}

#[test]
fn an_edit_that_is_not_possible_says_why_and_changes_nothing() {
    let (_folder, path) = file(|path| test_files::write_codes(path, 300, 200));
    let mut window = open_to_edit(&path);
    choose(&mut window, "Change:", "Everything");
    write_in(&mut window, "Value:", "-3");
    press(&mut window, "Change the pixels");
    window.get_by_label_contains("cannot hold -3");
    assert!(!is_marked(&window) && !is_enabled(&window, "Undo"));
}

#[test]
fn what_the_file_says_can_be_corrected() {
    let hole = (5, 5);
    let (folder, path) = file(|path| {
        test_files::write(path, "ZSTD");
        test_files::make_holes(path, &[hole]);
    });
    let mut window = open_to_edit(&path);
    assert!(!is_enabled(&window, "Change what it says"));
    write_in(&mut window, "Unit:", "yd");
    assert!(is_enabled(&window, "Change what it says"));
    click(&mut window, "As before");
    assert!(!is_enabled(&window, "Change what it says"));
    write_in(&mut window, "Unit:", "ft");
    write_in(&mut window, "Scale:", "a lot");
    window.get_by_label("The scale has to be a number");
    assert!(!is_enabled(&window, "Change what it says"));
    write_in(&mut window, "Scale:", "0.5");
    write_in(&mut window, "Correct it:", "EPSG:32632");
    window.get_by_label_contains("This only corrects where the file says it lies.");
    write_in(&mut window, "No data:", "-1");
    window.get_by_label("Also change the pixels that have -9999");
    press(&mut window, "Change what it says");
    window.get_by_label("The file says this from now on.");
    // The form says what the file says now.
    assert!(!is_enabled(&window, "Change what it says"));
    window.get_by_label("300 x 200 pixels, 1 band, WGS 84 / UTM zone 32N");
    click(&mut window, "Zoom to all");
    click_map(&mut window, 0.0, 0.0);
    wait(&mut window, "the values", is_quiet);
    window.get_by_label_contains(" ft (stored as ");

    // Values are typed in what they stand for now, and outlines are drawn in the system of the map, which is not the file's.
    choose(&mut window, "Change:", "A drawn rectangle");
    click_map(&mut window, -5.0, -5.0);
    click_map(&mut window, 5.0, 5.0);
    write_in(&mut window, "Value:", "1000");
    press(&mut window, "Change the pixels");
    window.get_by_label_contains(" pixels set to 1000.");
    choose(&mut window, "Change:", "The pixel that you click");
    press(&mut window, "Change the pixels");
    press(&mut window, "Save");
    assert_eq!(names(&folder), ["map.tif"]);
    let after = info(&path);
    assert_eq!(after.crs.as_ref().unwrap().epsg, Some(32632));
    assert_eq!(after.bands[0].unit.as_deref(), Some("ft"));
    assert_eq!(after.bands[0].nodata, Some(-1.0));
    assert_eq!(held(&path, hole), -1.0);
    let map = layer(&mut window, 0);
    let identified = app(&mut window).identified.as_ref().unwrap();
    let pixel = identified.pixel(map).unwrap();
    assert_eq!(held(&path, pixel), 2000.0);

    // One step back for each change, also after saving.
    for _ in 0..3 {
        press(&mut window, "Undo");
    }
    assert!(is_marked(&window) && !is_enabled(&window, "Undo"));
    press(&mut window, "Save");
    let after = info(&path);
    assert_eq!(after.crs.as_ref().unwrap().epsg, Some(32631));
    assert_eq!(after.bands[0].unit, None);
    assert_eq!(held(&path, pixel), own(pixel));
}

#[test]
fn a_map_without_a_coordinate_system_takes_the_one_that_its_file_gets() {
    let (_folder, path) =
        file(|path| test_files::write_half_hidden(path, test_files::Hiding::Mask));
    let mut window = open_to_edit(&path);
    assert_eq!(app(&mut window).map.crs(), None);
    write_in(&mut window, "Correct it:", "32631");
    press(&mut window, "Change what it says");
    let crs = app(&mut window).map.crs().cloned();
    assert_eq!(crs.unwrap().epsg, Some(32631));
    assert_eq!(layer_problem(&mut window, 0), None);
}

#[test]
fn entries_in_the_metadata_can_be_added_and_removed() {
    let (_folder, path) = file(|path| {
        test_files::write(path, "ZSTD");
        test_files::describe(path, &[("pilot", "Kim")]);
    });
    let mut window = open_to_edit(&path);
    click(&mut window, "Metadata: 1");
    window.run_steps(30);
    click(&mut window, "Add an entry");
    write_in(&mut window, "Name of entry 2", "camera");
    write_in(&mut window, "Text of entry 2", "wide");
    click(&mut window, "Remove entry 1");
    press(&mut window, "Change what it says");
    press(&mut window, "Save");
    assert_eq!(test_files::description(&path, "pilot"), None);
    let camera = test_files::description(&path, "camera");
    assert_eq!(camera.as_deref(), Some("wide"));
}

#[test]
fn saving_replaces_the_file_and_can_keep_the_old_one() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_to_edit(&path);
    let pixel = change_pixel(&mut window, "5");
    window.key_press_modifiers(Modifiers::COMMAND, Key::S);
    window.run_steps(2);
    wait(&mut window, "the file", is_quiet);
    window.get_by_label(&format!("Saved {}.", path.display()));
    assert!(!is_marked(&window) && !is_enabled(&window, "Save"));
    assert_eq!(held(&path, pixel), 5.0);
    assert_eq!(names(&folder), ["map.tif"]);
    assert!(app(&mut window).tiles.count() > 0);

    press(&mut window, "Undo");
    assert!(is_marked(&window));
    window.get_by_label(&own(pixel).to_string());
    click(&mut window, "Keep the old file");
    press(&mut window, "Save");
    window.get_by_label_contains("The old file is ");
    assert_eq!(names(&folder), ["map.old.tif", "map.tif"]);
    assert_eq!(held(&path, pixel), own(pixel));
    assert_eq!(held(&folder.path().join("map.old.tif"), pixel), 5.0);
}

#[test]
fn a_file_that_another_program_changed_is_not_replaced_and_the_edits_can_go_elsewhere() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_to_edit(&path);
    let pixel = change_pixel(&mut window, "5");
    let opened = fs::File::options().write(true).open(&path).unwrap();
    let later = SystemTime::now() + Duration::from_secs(60);
    opened.set_modified(later).unwrap();
    drop(opened);
    press(&mut window, "Save");
    window.get_by_label_contains("another program has changed the file");
    window.get_by_label_contains("The edits are still there.");
    assert!(is_marked(&window));
    assert_eq!(held(&path, pixel), own(pixel));

    let save_as = |window: &mut Window, file: PathBuf| {
        let context = window.ctx.clone();
        let layer = app(window).map.layers().last().unwrap().id();
        app(window).save_edits_as(layer, &context, || Ok(Some(file)));
        wait(window, "the new file", is_quiet);
    };
    save_as(&mut window, path.clone());
    window.get_by_label_contains("is shown as the layer map");
    // Put back as it was: a copy is made from the file as it was when the edits began.
    test_files::write(&path, "ZSTD");
    let mut window = open_to_edit(&path);
    let pixel = change_pixel(&mut window, "5");
    let copy = folder.path().join("copy");
    save_as(&mut window, copy);
    assert_eq!(layers(&mut window), ["copy", "map"]);
    assert_eq!(held(&folder.path().join("copy.tif"), pixel), 5.0);
    assert_eq!(held(&path, pixel), own(pixel));
    // They are safe, so nothing would be asked, until they are edited again.
    window.get_by_label("Edited. The edits are saved in another file, not in this one.");
    let map = layer(&mut window, 1);
    assert!(!app(&mut window).editing.is_at_risk(map));
    change_pixel(&mut window, "6");
    assert!(is_marked(&window));
    click(&mut window, "More for map");
    click(&mut window, "Remove from the map");
    press(&mut window, "Remove without saving");
    assert_eq!(layers(&mut window), ["copy"]);
}

#[test]
fn a_picture_is_saved_as_a_new_file_only() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write_codes(&at("codes.tif"), 300, 200);
    test_files::write_as(&at("codes.tif"), "PNG", &[], &at("map.png"));
    let mut window = open(&[&at("map.png"), &at("codes.tif")]);
    edit(&mut window, "map");
    choose(&mut window, "Change:", "Everything");
    write_in(&mut window, "Value:", "9");
    press(&mut window, "Change the pixels");
    window.get_by_label_contains("Only GeoTIFF files can be changed.");
    // Another layer has no edits to lose.
    click(&mut window, "More for codes");
    click(&mut window, "Remove from the map");
    assert_eq!(layers(&mut window), ["map"]);
    assert!(is_marked(&window) && !is_enabled(&window, "Save"));
    click(&mut window, "More for map");
    click(&mut window, "Remove from the map");
    assert!(!is_enabled(&window, "Save the edits"));
    click(&mut window, "Cancel");
    let (context, result) = (window.ctx.clone(), at("map.tif"));
    let png = layer(&mut window, 0);
    app(&mut window).save_edits_as(png, &context, move || Ok(Some(result)));
    wait(&mut window, "the new file", is_quiet);
    assert_eq!(held(&at("map.tif"), (3, 3)), 9.0);
}

/// Windows refuses to replace a file that is open, and elsewhere an export would go on with another one.
#[test]
fn saving_waits_until_nothing_else_reads_the_file() {
    let (folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_to_edit(&path);
    let pixel = change_pixel(&mut window, "5");
    let map = layer(&mut window, 0);
    for is_stopped in [true, false] {
        let reading = app(&mut window).shown[&map].file.open().unwrap();
        click(&mut window, "Save");
        let text = "Waiting until nothing else reads the file, such as an export";
        let deadline = Instant::now() + Duration::from_secs(20);
        while window.query_by_label(text).is_none() {
            assert!(Instant::now() < deadline);
            window.step();
            thread::sleep(Duration::from_millis(5));
        }
        // The map goes on meanwhile.
        assert!(app(&mut window).reader.is_idle());
        assert_eq!(held(&path, pixel), own(pixel));
        if is_stopped {
            click(&mut window, "Stop the edit");
            wait(&mut window, "the end", is_quiet);
            assert!(is_marked(&window));
            assert_eq!(names(&folder), ["map.tif"]);
        }
        let (in_use, raster) = reading;
        drop(raster);
        drop(in_use);
        wait(&mut window, "the file", is_quiet);
    }
    assert!(!is_marked(&window));
    assert_eq!(held(&path, pixel), 5.0);
}

#[test]
fn the_same_file_in_two_layers_is_edited_in_one_and_shown_anew_in_the_other() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open(&[&path, &path]);
    let lower = layer(&mut window, 1);
    app(&mut window).map.layer_mut(lower).unwrap().name = "lower".into();
    window.step();
    // The panel looks at the file for this one first.
    edit(&mut window, "lower");
    edit(&mut window, "map");
    let pixel = change_pixel(&mut window, "5");
    press(&mut window, "Undo");
    // An edit that can be made again counts too.
    edit(&mut window, "lower");
    window.get_by_label_contains("The layer map shows the same file and has edits.");
    edit(&mut window, "map");
    press(&mut window, "Redo");
    press(&mut window, "Save");
    assert_eq!(held(&path, pixel), 5.0);
    click_pixel(&mut window, 0.0, 0.0);
    assert_eq!(window.query_all_by_label("5").count(), 2);

    write_in(&mut window, "Correct it:", "32632");
    press(&mut window, "Change what it says");
    press(&mut window, "Save");
    let described = "300 x 200 pixels, 1 band, WGS 84 / UTM zone 32N";
    assert_eq!(window.query_all_by_label(described).count(), 2);
    for layer in [0, 1] {
        let layer = layer_problem(&mut window, layer);
        assert_eq!(layer, None);
    }
    // Alone, the other layer can be edited, and the panel knows what the file says now.
    click(&mut window, "More for map");
    click(&mut window, "Remove from the map");
    edit(&mut window, "lower");
    window.get_by_label("WGS 84 / UTM zone 32N (EPSG:32632)");
}

fn layer_problem(window: &mut Window, place: usize) -> Option<String> {
    let layer = layer(window, place);
    app(window).shown[&layer].problem.clone()
}

#[test]
fn removing_or_reloading_a_layer_asks_before_edits_are_lost() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_to_edit(&path);
    let pixel = change_pixel(&mut window, "5");
    let text = "The layer map has edits that are not saved.";
    click(&mut window, "More for map");
    click(&mut window, "Remove from the map");
    window.get_by_label(text);
    // The keys do nothing behind the question.
    window.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    window.run_steps(2);
    wait(&mut window, "nothing", is_quiet);
    click(&mut window, "Cancel");
    assert!(is_marked(&window));
    assert!(window.query_by_label(text).is_none());
    assert_eq!(layers(&mut window), ["map"]);

    click(&mut window, "More for map");
    click(&mut window, "Reload");
    window.get_by_label_contains(text);
    press(&mut window, "Reload without saving");
    assert!(!is_marked(&window));
    click_pixel(&mut window, 0.0, 0.0);
    window.get_by_label(&own(pixel).to_string());
    assert!(!is_enabled(&window, "Undo"));

    change_pixel(&mut window, "6");
    click(&mut window, "More for map");
    click(&mut window, "Remove from the map");
    press(&mut window, "Save the edits");
    assert!(layers(&mut window).is_empty());
    assert_eq!(held(&path, pixel), 6.0);
}

#[test]
fn edits_that_cannot_be_saved_keep_their_layer() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_to_edit(&path);
    change_pixel(&mut window, "5");
    let opened = fs::File::options().write(true).open(&path).unwrap();
    let modified = opened.metadata().unwrap().modified().unwrap();
    opened
        .set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    drop(opened);
    click(&mut window, "Close the panel Edit");
    click(&mut window, "More for map");
    click(&mut window, "Remove from the map");
    press(&mut window, "Save the edits");
    assert_eq!(layers(&mut window), ["map"]);
    assert!(is_marked(&window));
    // The panel opens to say why. "Save as" would fail in the same way.
    window.get_by_label_contains("another program has changed the file");
    assert!(
        window
            .query_by_label_contains("\"Save as\" writes them")
            .is_none()
    );
    // Saved later, the layer stays.
    let opened = fs::File::options().write(true).open(&path).unwrap();
    opened.set_modified(modified).unwrap();
    drop(opened);
    press(&mut window, "Save");
    assert!(!is_marked(&window));
    assert_eq!(layers(&mut window), ["map"]);
}

#[test]
fn the_band_that_says_how_opaque_pixels_are_changes_with_the_others() {
    let (_folder, path) =
        file(|path| test_files::write_half_hidden(path, test_files::Hiding::Opacity));
    let mut window = open_to_edit(&path);
    // One field, for the one band of values.
    choose(&mut window, "Change:", "Everything");
    write_in(&mut window, "Value:", "7");
    press(&mut window, "Change the pixels");
    press(&mut window, "Save");
    // A pixel that gets a value can be seen, also where it was hidden.
    let raster = geotiffy_core::Raster::open(&path).unwrap();
    let info = raster.info();
    let whole = geotiffy_core::Window {
        x: 0,
        y: 0,
        width: info.width,
        height: info.height,
    };
    let (width, height) = (info.width, info.height);
    let values = raster.read(1, whole, width, height).unwrap();
    let opacity = raster.read(2, whole, width, height).unwrap();
    assert!(values.iter().all(|value| *value == 7.0));
    assert!(opacity[0] > 0.0 && opacity.iter().all(|value| *value == opacity[0]));
}

#[test]
fn the_panel_says_before_saving_what_a_file_loses_by_it() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write_codes(&at("codes.tif"), 300, 200);
    let lossy = "The file is a JPEG inside: when it is saved, a little detail is lost close to changed pixels.";
    let layout = "When it is saved, it is not cloud-optimized any more. Export makes one that is.";
    for (compression, notes) in [("DEFLATE", [false, false]), ("JPEG", [true, true])] {
        let path = at(&format!("{compression}.tif"));
        let options = [format!("COMPRESS={compression}")];
        let options: Vec<&str> = options.iter().map(String::as_str).collect();
        test_files::write_as(&at("codes.tif"), "COG", &options, &path);
        let mut window = open(&[&path]);
        edit(&mut window, compression);
        let shown = [lossy, layout].map(|note| window.query_by_label(note).is_some());
        assert_eq!(shown, notes, "{compression}");
        drop(window);
    }
}

/// Asks the window to close, as the system does. Returns the commands that it gives in that frame.
pub(super) fn ask_to_close(window: &mut Window) -> Vec<egui::ViewportCommand> {
    let input = window.input_mut();
    let viewport = input.viewports.entry(ViewportId::ROOT).or_default();
    viewport.events.push(ViewportEvent::Close);
    window.step();
    let viewport = window.input_mut().viewports.get_mut(&ViewportId::ROOT);
    viewport.unwrap().events.clear();
    commands(window)
}

pub(super) fn commands(window: &Window) -> Vec<egui::ViewportCommand> {
    let output = window.output().viewport_output.get(&ViewportId::ROOT);
    output.unwrap().commands.clone()
}

#[test]
fn closing_the_window_asks_before_edits_are_lost() {
    use egui::ViewportCommand::{CancelClose, Close};
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write(&at("one.tif"), "ZSTD");
    test_files::write(&at("two.tif"), "ZSTD");
    let mut window = open(&[&at("one.tif"), &at("two.tif")]);
    assert!(!ask_to_close(&mut window).contains(&CancelClose));
    edit(&mut window, "one");
    let pixel = change_pixel(&mut window, "5");
    edit(&mut window, "two");
    // Each layer has values of its own.
    window.get_by_label("Type the new value.");
    change_pixel(&mut window, "6");
    assert!(ask_to_close(&mut window).contains(&CancelClose));
    window.run_steps(3);
    window.get_by_label("These layers have edits that are not saved: two, one.");
    window.key_press(Key::Escape);
    window.run_steps(3);
    assert!(window.query_by_label_contains("These layers").is_none());

    ask_to_close(&mut window);
    window.run_steps(3);
    click(&mut window, "Save the edits");
    wait(&mut window, "both files", |app| {
        app.may_close && is_quiet(app)
    });
    assert_eq!(held(&at("one.tif"), pixel), 5.0);
    assert_eq!(held(&at("two.tif"), pixel), 6.0);

    let mut window = open(&[&at("one.tif")]);
    edit(&mut window, "one");
    change_pixel(&mut window, "7");
    ask_to_close(&mut window);
    window.run_steps(3);
    window.get_by_label("Close without saving").click();
    window.step();
    let mut given = commands(&window);
    window.step();
    given.extend(commands(&window));
    assert!(given.contains(&Close), "{given:?}");
    assert!(!ask_to_close(&mut window).contains(&CancelClose));
    assert_eq!(held(&at("one.tif"), pixel), 5.0);
}

/// Sets where temporary files go, so it needs a process of its own, which `cargo nextest` gives every test.
#[test]
fn closing_while_edits_are_made_or_saved_leaves_nothing_behind() {
    let temporary = tempfile::tempdir().unwrap();
    for name in ["TMP", "TEMP", "TMPDIR"] {
        // SAFETY: no other thread of this process reads the environment now.
        unsafe { std::env::set_var(name, temporary.path()) };
    }
    let (folder, path) = file(test_files::write_survey);
    for is_saving in [false, true] {
        let mut window = open_to_edit(&path);
        let before = names(&folder);
        choose(&mut window, "Change:", "Everything");
        write_in(&mut window, "Value:", "5");
        if is_saving {
            press(&mut window, "Change the pixels");
        }
        let button = if is_saving {
            "Save"
        } else {
            "Change the pixels"
        };
        window.get_by_label(button).click();
        window.run_steps(2);
        assert!(!app(&mut window).editing.is_idle());
        app(&mut window).close();
        drop(window);
        assert_eq!(names(&folder), before);
    }
    assert!(held(&path, (0, 0)) != 5.0);
    let left: Vec<_> = fs::read_dir(temporary.path()).unwrap().collect();
    assert!(left.iter().all(|it| {
        let name = it.as_ref().unwrap().file_name();
        !name.to_string_lossy().starts_with("geotiffy-edits")
    }));
}

#[test]
fn closing_while_a_new_file_is_chosen_does_not_wait_for_the_choice() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_to_edit(&path);
    change_pixel(&mut window, "5");
    let (answer, asked) = std::sync::mpsc::channel::<()>();
    let (context, map) = (window.ctx.clone(), layer(&mut window, 0));
    app(&mut window).save_edits_as(map, &context, move || {
        let _ = asked.recv_timeout(Duration::from_secs(60));
        Ok(None)
    });
    window.run_steps(2);
    let start = Instant::now();
    app(&mut window).close();
    assert!(start.elapsed() < Duration::from_secs(5));
    drop(answer);
}

#[test]
fn overviews_kept_elsewhere_are_used_and_made_anew_only_for_a_saved_file() {
    let (folder, path) = file(|path| test_files::write_codes(path, 2000, 1500));
    // A folder of that name keeps them from lying beside the file, when they are to replace what is there.
    let in_the_way = folder.path().join("map.tif.ovr");
    fs::create_dir(&in_the_way).unwrap();
    let mut window = open(&[&path]);
    let map = layer(&mut window, 0);
    app(&mut window).to_build.push_back((map, true));
    wait(&mut window, "the overviews", is_quiet);
    fs::remove_dir(&in_the_way).unwrap();
    let is_temporary = matches!(
        app(&mut window).shown[&map].overviews,
        Overviews::Temporary(_)
    );
    let opened = |window: &mut Window| app(window).shown[&map].file.open_to_draw().unwrap();
    assert!(is_temporary && opened(&mut window).info().bands[0].overviews > 0);
    edit(&mut window, "map");
    choose(&mut window, "Change:", "Everything");
    write_in(&mut window, "Value:", "5");
    press(&mut window, "Change the pixels");
    click(&mut window, "More for map");
    click(&mut window, "Reload");
    click(&mut window, "Reload without saving");
    // They are still those of the file.
    assert!(app(&mut window).to_build.is_empty() && app(&mut window).building.is_none());
    wait(&mut window, "the file", is_quiet);

    wait(&mut window, "the file to be looked at", is_quiet);
    press(&mut window, "Change the pixels");
    press(&mut window, "Save");
    click(&mut window, "More for map");
    press(&mut window, "Reload");
    let raster = opened(&mut window);
    let info = raster.info();
    let whole = geotiffy_core::Window {
        x: 0,
        y: 0,
        width: info.width,
        height: info.height,
    };
    let small = raster.read(1, whole, 4, 4).unwrap();
    assert!(small.iter().all(|value| *value == 5.0), "{small:?}");
}

#[test]
fn overviews_are_not_built_while_a_file_is_edited_nor_the_other_way_round() {
    let (folder, path) = file(test_files::write_survey);
    let mut window = window();
    app(&mut window).waiting.push_back(path.clone());
    wait(&mut window, "the first overviews", |app| {
        app.building.is_some()
    });
    click(&mut window, "More for map");
    click(&mut window, "Edit");
    window.run_steps(3);
    window.get_by_label("Its overviews are being built. It can be edited after that.");
    click(&mut window, "Stop");
    wait(&mut window, "the end", is_quiet);
    window.run_steps(3);
    wait(&mut window, "the file to be looked at", is_quiet);
    assert!(is_enabled(&window, "Build overviews"));
    write_in(&mut window, "Unit:", "m");
    press(&mut window, "Change what it says");
    assert!(!is_enabled(&window, "Build overviews"));
    press(&mut window, "Save");
    click(&mut window, "More for map");
    press(&mut window, "Reload");
    press(&mut window, "Build overviews");
    assert_eq!(names(&folder), ["map.tif", "map.tif.ovr"]);
    // The overviews are beside the file now, and belong to what is edited.
    window.run_steps(3);
    wait(&mut window, "the file to be looked at", is_quiet);
    write_in(&mut window, "Unit:", "ft");
    press(&mut window, "Change what it says");
    press(&mut window, "Save");
    assert!(!is_marked(&window));
    assert_eq!(info(&path).bands[0].unit.as_deref(), Some("ft"));
    assert!(window.query_by_label_contains("overviews").is_none());
}

#[test]
fn drawing_for_an_edit_ends_other_tools_and_ends_with_the_panel() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_to_edit(&path);
    click(&mut window, "Measure length");
    choose(&mut window, "Change:", "A drawn rectangle");
    assert!(app(&mut window).measuring.is_none());
    assert!(app(&mut window).editing.is_drawing());
    click(&mut window, "Measure area");
    assert!(!app(&mut window).editing.is_drawing());
    click(&mut window, "Draw it on the map");
    assert!(app(&mut window).editing.is_drawing() && app(&mut window).measuring.is_none());
    click_map(&mut window, -20.0, -20.0);
    click_map(&mut window, 20.0, 20.0);
    assert!(!app(&mut window).editing.is_drawing());
    write_in(&mut window, "Value:", "3");
    press(&mut window, "Change the pixels");
    window.get_by_label_contains("pixels set to 3.");
    choose(&mut window, "Change:", "A drawn outline");
    for (x, y) in [(-20.0, -20.0), (20.0, 20.0), (20.0, -20.0), (-20.0, 20.0)] {
        click_map(&mut window, x, y);
    }
    window.key_press(Key::Enter);
    window.run_steps(2);
    window.get_by_label("The outline crosses itself.");
    click(&mut window, "Draw again");
    click(&mut window, "Close the panel Edit");
    click_map(&mut window, 0.0, 0.0);
    assert!(app(&mut window).identified.is_some());
    wait(&mut window, "the values", is_quiet);
}

#[test]
fn pixels_can_be_raised_multiplied_smoothed_and_filled_from_the_panel() {
    let (_folder, path) = file(|path| test_files::write(path, "DEFLATE"));
    let holes = [(20, 30), (21, 30), (250, 150)];
    test_files::make_holes(&path, &holes);
    let mut window = open_to_edit(&path);
    let pixel = click_pixel(&mut window, 0.0, 0.0);
    choose(&mut window, "They are:", "Raised or lowered");
    window.get_by_label("Type what to add.");
    write_in(&mut window, "Add:", "-2.5");
    press(&mut window, "Change the pixels");
    window.get_by_label("1 pixel with -2.5 added.");
    window.get_by_label(&(own(pixel) - 2.5).to_string());
    choose(&mut window, "They are:", "Multiplied");
    // What was typed for another way is gone.
    window.get_by_label("Type what to multiply by.");
    write_in(&mut window, "Multiply by:", "2");
    press(&mut window, "Change the pixels");
    window.get_by_label("1 pixel multiplied by 2.");
    let doubled = (own(pixel) - 2.5) * 2.0;
    window.get_by_label(&doubled.to_string());
    choose(&mut window, "They are:", "Smoothed");
    type_number(&mut window, "Radius:", "2");
    press(&mut window, "Change the pixels");
    window.get_by_label("1 pixel smoothed.");
    assert!(window.query_by_label(&doubled.to_string()).is_none());

    choose(&mut window, "They are:", "Filled from around them");
    choose(&mut window, "Change:", "Everything");
    // Only gaps can be filled when there is nothing around.
    let only = window.get_by_role_and_label(egui::Role::CheckBox, "Only those without data");
    assert!(only.accesskit_node().is_disabled());
    assert_eq!(
        only.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    write_in(&mut window, "Distance:", "far");
    window.get_by_label("The distance has to be a whole number of pixels.");
    write_in(&mut window, "Distance:", "150");
    press(&mut window, "Change the pixels");
    window.get_by_label("3 pixels filled.");
    // Each pixel smoothed with those around it is another number, and once more without it the same as before.
    let shown = |window: &mut Window| {
        press(window, "Save");
        holes.map(|hole| held(&path, hole))
    };
    let plain = shown(&mut window);
    press(&mut window, "Undo");
    click(&mut window, "Smooth what is filled");
    type_number(&mut window, "Radius:", "4");
    press(&mut window, "Change the pixels");
    window.get_by_label("3 pixels filled.");
    let smooth = shown(&mut window);
    assert!(plain.iter().zip(&smooth).any(|(one, other)| one != other));
    press(&mut window, "Undo");
    click(&mut window, "Smooth what is filled");
    press(&mut window, "Change the pixels");
    assert_eq!(shown(&mut window), plain);
    press(&mut window, "Save");
    for hole in holes {
        // The values rise evenly, so what is filled in lies near what was there.
        assert!((held(&path, hole) - own(hole)).abs() < 1.0, "{hole:?}");
    }
    assert_eq!(
        held(&path, pixel),
        stored(&path)[pixel.1 * test_files::WIDTH + pixel.0]
    );
}

/// Drags on the map with a button, from one place to another, in steps.
fn drag_on_map(window: &mut Window, button: egui::PointerButton, from: Vec2, to: Vec2) {
    window.run_steps(30);
    let centre = app(window).canvas.center();
    let (from, to) = (centre + from, centre + to);
    window.hover_at(from);
    window.step();
    let press = |window: &mut Window, place, pressed| {
        window.event(egui::Event::PointerButton {
            pos: place,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
        window.step();
    };
    press(window, from, true);
    for step in 1..=10 {
        window.hover_at(from + (to - from) * step as f32 / 10.0);
        window.step();
    }
    press(window, to, false);
    window.run_steps(2);
}

/// The column and the row of the pixel at a place of the map, measured from its middle.
fn pixel_at(window: &mut Window, place: Vec2) -> (usize, usize) {
    let app = app(window);
    let (x, y) = (app.view.unwrap()).to_map(app.canvas, app.canvas.center() + place);
    (
        ((x - 500_000.0) / 10.0) as usize,
        ((4_983_000.0 - y) / 10.0) as usize,
    )
}

#[test]
fn a_brush_paints_each_stroke_as_one_edit_and_the_left_button_does_not_move_the_map() {
    let (_folder, path) = file(|path| test_files::write(path, "DEFLATE"));
    let mut window = open_to_edit(&path);
    choose(&mut window, "Change:", "A brush");
    window.get_by_label("Type the new value.");
    write_in(&mut window, "Value:", "7");
    window.get_by_label_contains("Drag on the map to paint");
    type_number(&mut window, "Size:", "3");
    let view = app(&mut window).view;
    let (start, end) = (vec2(-60.0, -10.0), vec2(60.0, -10.0));
    drag_on_map(&mut window, egui::PointerButton::Primary, start, end);
    wait(&mut window, "the stroke", is_quiet);
    assert_eq!(app(&mut window).view, view);
    window.get_by_label_contains("pixels set to 7.");
    // Another stroke at once, and a click, which wait for the one before them.
    drag_on_map(
        &mut window,
        egui::PointerButton::Primary,
        vec2(-60.0, 30.0),
        vec2(-60.0, 60.0),
    );
    click_map(&mut window, 50.0, 50.0);
    wait(&mut window, "the strokes", is_quiet);
    let painted = [
        start,
        end,
        (start + end) / 2.0,
        vec2(-60.0, 45.0),
        vec2(50.0, 50.0),
    ];
    let untouched = vec2(0.0, 20.0);
    let pixels: Vec<_> = (painted.iter())
        .map(|&place| pixel_at(&mut window, place))
        .collect();
    let other = pixel_at(&mut window, untouched);

    // Other buttons move the map, and paint nothing.
    drag_on_map(
        &mut window,
        egui::PointerButton::Secondary,
        vec2(0.0, 0.0),
        vec2(40.0, 0.0),
    );
    wait(&mut window, "the map", is_quiet);
    assert!(app(&mut window).view != view);
    press(&mut window, "Save");
    for pixel in pixels {
        assert_eq!(held(&path, pixel), 7.0, "{pixel:?}");
    }
    assert_eq!(held(&path, other), own(other));
    // Three strokes, three steps.
    for _ in 0..3 {
        assert!(is_enabled(&window, "Undo"));
        press(&mut window, "Undo");
    }
    assert!(!is_enabled(&window, "Undo"));

    // Another tool puts the brush down, and so does closing the panel.
    click(&mut window, "Measure length");
    assert!(app(&mut window).brush().is_none());
    click(&mut window, "Measure length");
    choose(&mut window, "Change:", "A brush");
    assert!(app(&mut window).brush().is_some());
    click(&mut window, "Close the panel Edit");
    assert!(app(&mut window).brush().is_none());
    edit(&mut window, "map");
    window.get_by_role_and_label(egui::Role::ComboBox, "Change:");
    assert!(
        window
            .query_by_label_contains("Drag on the map to paint")
            .is_none()
    );
}

#[test]
fn nothing_is_painted_or_changed_while_overviews_are_built() {
    let (_folder, path) = file(test_files::write_survey);
    let mut window = window();
    app(&mut window).waiting.push_back(path);
    wait(&mut window, "the first overviews", |app| {
        app.building.is_some()
    });
    click(&mut window, "Stop");
    wait(&mut window, "the end", is_quiet);
    edit(&mut window, "map");
    choose(&mut window, "Change:", "A brush");
    write_in(&mut window, "Value:", "7");
    assert!(app(&mut window).brush().is_some());

    let (map, context) = (layer(&mut window, 0), window.ctx.clone());
    app(&mut window).act(Action::BuildAgain(map), &context, None);
    window.step();
    assert!(app(&mut window).building.is_some());
    assert!(app(&mut window).brush().is_none());
    let change = geotiffy_core::Edit {
        spot: geotiffy_core::Spot::Everywhere,
        bands: vec![1],
        change: geotiffy_core::Change::NoData,
    };
    app(&mut window).edit(map, Step::Change(change), &context);
    assert!(!app(&mut window).editing.has_steps(map));
    click(&mut window, "Stop");
    wait(&mut window, "the end", is_quiet);
    assert!(app(&mut window).brush().is_some());
}

#[test]
fn typing_goes_on_in_the_same_field_when_an_edit_ends() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_to_edit(&path);
    change_pixel(&mut window, "5");
    let unit = |window: &Window| {
        let field = window.get_by_role_and_label(egui::Role::TextInput, "Unit:");
        (field.accesskit_node().value(), field.is_focused())
    };
    window
        .get_by_role_and_label(egui::Role::TextInput, "Unit:")
        .focus();
    window.step();
    window.event(egui::Event::Text("f".into()));
    window.step();
    let (map, context) = (layer(&mut window, 0), window.ctx.clone());
    // As with the keys, but these belong to the text while someone types.
    app(&mut window).edit(map, Step::Undo, &context);
    window.step();
    window.event(egui::Event::Text("e".into()));
    wait(&mut window, "the edit", is_quiet);
    window.event(egui::Event::Text("et".into()));
    window.step();
    assert_eq!(unit(&window), (Some("feet".into()), true));
}

#[test]
fn edits_made_while_others_are_saved_are_asked_about_too() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_to_edit(&path);
    change_pixel(&mut window, "5");
    ask_to_close(&mut window);
    window.run_steps(3);
    window.get_by_label("Save the edits").click();
    window.step();
    assert!(app(&mut window).editing.is_saving());
    let (map, context) = (layer(&mut window, 0), window.ctx.clone());
    let change = geotiffy_core::Edit {
        spot: geotiffy_core::Spot::Everywhere,
        bands: vec![1],
        change: geotiffy_core::Change::Values(vec![3.0]),
    };
    app(&mut window).edit(map, Step::Change(change), &context);
    wait(&mut window, "the edits", is_quiet);
    let state = app(&mut window);
    assert_eq!(
        (state.question, state.after_saving, state.may_close),
        (Some(Leaving::Close), None, false)
    );
    window.get_by_label("The layer map has edits that are not saved.");
    click(&mut window, "Cancel");
    press(&mut window, "Save");
    // Saved later, the window stays.
    assert!(!app(&mut window).may_close);
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn logging_off_asks_before_edits_are_lost() {
    let (_folder, path) = file(|path| test_files::write(path, "ZSTD"));
    let mut window = open_to_edit(&path);
    crate::app::shutdown::refuse();
    window.run_steps(3);
    assert!(app(&mut window).question.is_none());
    change_pixel(&mut window, "5");
    crate::app::shutdown::refuse();
    window.run_steps(3);
    window.get_by_label("The layer map has edits that are not saved.");
}
