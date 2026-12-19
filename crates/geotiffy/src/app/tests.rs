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

mod analysing;
mod basemaps;
mod comparing;
mod editing;
mod exporting;
mod map;
mod projects;
mod settings;
mod styling;
mod vectors;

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
    // No test reaches a real service, also when it forgets to name one of its own.
    for service in &mut app(&mut window).basemaps.listed {
        service.url = "http://127.0.0.1:9/{z}/{x}/{y}.png".into();
    }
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
        && app.opening_vector.is_none()
        && app.vector_jobs.is_empty()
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
        && app.loading_project.is_none()
        && app.project_layers.is_empty()
        && app.saving_project.is_none()
        && app.finding_file.is_none()
        && app.basemaps.is_idle()
        // A project waits for an answer, or for nothing.
        && (app.next_project.is_none() || app.question.is_some() || app.project_question.is_some()
            || app.next_project.as_ref().is_some_and(|next| next.is_asking))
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

/// The colour of the top layer in the middle of the map.
fn colour(window: &mut Window) -> [u8; 4] {
    let order = app(window).order(1.0).unwrap();
    let part = order.layers.last().unwrap();
    let saving::Content::Raster(file, style) = &part.content else {
        panic!("not a raster")
    };
    let raster = file.open_to_draw().unwrap();
    let raster = geotiffy_core::PlacedRaster::new(raster, order.map.as_ref()).unwrap();
    let (width, height) = (order.width, order.height);
    let drawing = raster.draw(style, order.area, width, height).unwrap();
    drawing.picture.rgba.as_chunks().0[height / 2 * width + width / 2]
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

fn is_enabled(window: &Window, button: &str) -> bool {
    let button = window.get_by_role_and_label(egui::Role::Button, button);
    !button.accesskit_node().is_disabled()
}
