use geotiffy_core::{Area, Project, Ramp};

use super::*;

const UTM: u32 = 32617;

/// Two layers of hills in a folder, and a project of them: the top one half see-through, the lower one hidden.
fn survey() -> (TempDir, PathBuf, Project) {
    let folder = tempfile::tempdir().unwrap();
    let top = folder.path().join("hills.tif");
    let below = folder.path().join("lower.tif");
    test_files::write_hills(&top, UTM, (500_000.0, 4_500_000.0), (2.0, -2.0));
    test_files::write_hills(&below, UTM, (500_100.0, 4_499_900.0), (4.0, -4.0));
    let style = |file: &Path| {
        let mut style = geotiffy_core::Raster::open(file)
            .unwrap()
            .first_style()
            .unwrap();
        let Colours::Ramp { ramp, .. } = &mut style.colours else {
            panic!("{style:?}")
        };
        *ramp = Ramp::Batlow;
        style
    };
    let layer = |file: PathBuf, name: &str, is_visible, opacity| geotiffy_core::ProjectLayer {
        content: geotiffy_core::LayerContent::File {
            style: style(&file),
            file,
        },
        name: name.into(),
        is_visible,
        opacity,
    };
    let project = Project {
        crs: Some(Crs::from_epsg(UTM).unwrap()),
        view: Some(Area {
            west: 500_050.0,
            south: 4_499_500.0,
            east: 500_450.0,
            north: 4_499_900.0,
        }),
        layers: vec![
            layer(top, "Hills", true, 0.5),
            layer(below, "Lower", false, 1.0),
        ],
    };
    let file = folder.path().join("survey.geotiffy");
    project.save(&file, false).unwrap();
    (folder, file, project)
}

fn open_project(window: &mut Window, file: &Path) {
    app(window).waiting.push_back(file.to_owned());
    wait(window, "the project", is_quiet);
}

fn top(window: &mut Window) -> &mut geotiffy_core::Layer {
    let app = app(window);
    let id = app.map.layers()[0].id();
    app.map.layer_mut(id).unwrap()
}

fn ramp(window: &mut Window, place: usize) -> Ramp {
    match style(window, place).colours {
        Colours::Ramp { ramp, .. } => ramp,
        colours => panic!("{colours:?}"),
    }
}

#[test]
fn a_project_opens_in_place_of_the_map_with_its_layers_styles_and_view() {
    let (_folder, file, project) = survey();
    let (_other, other) = super::file(test_files::write_world);
    let mut window = open(&[&other]);
    open_project(&mut window, &file);

    assert_eq!(layers(&mut window), ["Hills", "Lower"]);
    let state = app(&mut window);
    let shown: Vec<(bool, f32)> = (state.map.layers().iter())
        .map(|layer| (layer.is_visible, layer.opacity))
        .collect();
    assert_eq!(shown, [(true, 0.5), (false, 1.0)]);
    assert_eq!(state.map.crs(), project.crs.as_ref());
    // The whole of the view is seen, and no more than needed to fill the window.
    let (seen, wanted) = (
        state.view.unwrap().area(state.canvas),
        project.view.unwrap(),
    );
    let is_close = |one: f64, other: f64| (one - other).abs() < 1e-6;
    assert!(
        is_close(seen.centre().0, wanted.centre().0)
            && is_close(seen.centre().1, wanted.centre().1)
    );
    let fits = |seen: f64, wanted: f64| seen >= wanted - 1e-6;
    assert!(fits(seen.width(), wanted.width()) && fits(seen.height(), wanted.height()));
    assert!(is_close(seen.width(), wanted.width()) || is_close(seen.height(), wanted.height()));
    assert_eq!(state.project.as_ref().unwrap().file, file);
    assert!(!state.project_has_changes());
    assert_eq!(
        (ramp(&mut window, 0), ramp(&mut window, 1)),
        (Ramp::Batlow, Ramp::Batlow)
    );

    // Moving the view is no change, but a new name is.
    app(&mut window).view.as_mut().unwrap().scale *= 2.0;
    assert!(!app(&mut window).project_has_changes());
    // Nor are ranges found again for what the map shows, unlike one that is typed.
    let set_range = |window: &mut Window, rule| {
        let LayerData::Raster(raster) = &mut top(window).data else {
            panic!("not a raster")
        };
        let channel = &mut raster.style.channels_mut()[0];
        channel.range = geotiffy_core::Range::new(1.0, 2.0);
        channel.rule = rule;
    };
    let rule = style(&mut window, 0).channels()[0].rule;
    assert_ne!(rule, geotiffy_core::Rule::Typed);
    set_range(&mut window, rule);
    assert!(!app(&mut window).project_has_changes());
    set_range(&mut window, geotiffy_core::Rule::Typed);
    assert!(app(&mut window).project_has_changes());
    set_range(&mut window, rule);
    top(&mut window).name = "Top".into();
    assert!(app(&mut window).project_has_changes());
}

#[test]
fn a_layer_whose_file_is_missing_keeps_its_place_until_its_file_is_found() {
    let (folder, file, _project) = survey();
    let lower = folder.path().join("lower.tif");
    let moved = folder.path().join("moved.tif");
    fs::rename(&lower, &moved).unwrap();
    let mut window = window();
    open_project(&mut window, &file);

    assert_eq!(layers(&mut window), ["Hills", "Lower"]);
    let missing = app(&mut window).map.layers()[1].id();
    let LayerData::Missing(data) = &app(&mut window).map.layers()[1].data else {
        panic!("not missing");
    };
    assert_eq!(data.file, lower);
    window.get_by_label("Find the file");
    // Saved again, it still names the file.
    assert!(!app(&mut window).project_has_changes());
    let project = app(&mut window).current_project();
    assert_eq!(project.layers[1].file(), Some(lower.as_path()));

    let context = window.ctx.clone();
    let found = moved.clone();
    app(&mut window).find_file_with(missing, &context, move || Ok(Some(found)));
    wait(&mut window, "the file", is_quiet);
    assert_eq!(layers(&mut window), ["Hills", "Lower"]);
    let layer = &app(&mut window).map.layers()[1];
    assert!(!layer.is_visible);
    let LayerData::Raster(raster) = &layer.data else {
        panic!("still missing");
    };
    assert_eq!(raster.info.path, moved);
    assert_eq!(ramp(&mut window, 1), Ramp::Batlow);
    assert!(app(&mut window).project_has_changes());

    fs::write(&file, "{").unwrap();
    open_project(&mut window, &file);
    assert_eq!(layers(&mut window), ["Hills", "Lower"]);
    let messages = &app(&mut window).messages;
    assert!(
        messages
            .iter()
            .any(|it| it.starts_with("cannot open the project")),
        "{messages:?}"
    );
}

#[test]
fn a_saved_project_holds_what_the_map_shows_and_its_changes_are_asked_about_before_they_are_lost() {
    let (folder, path) = super::file(test_files::write_world);
    let mut window = open(&[&path]);
    let context = window.ctx.clone();
    let file = folder.path().join("world.geotiffy");
    let chosen = file.clone();
    app(&mut window).save_project_with(None, &context, move || Ok(Some((chosen, false))));
    wait(&mut window, "the project", is_quiet);
    let saved = Project::load(&file).unwrap();
    assert_eq!(saved.layers.len(), 1);
    let path = std::path::absolute(&path).unwrap();
    assert_eq!(saved.layers[0].file(), Some(path.as_path()));
    assert_eq!(saved.view.unwrap(), {
        let app = app(&mut window);
        app.view.unwrap().area(app.canvas)
    });
    assert!(!app(&mut window).project_has_changes());

    // Saved again in its own file, without asking where.
    top(&mut window).opacity = 0.25;
    assert!(app(&mut window).project_has_changes());
    app(&mut window).leave(Leaving::New, &context);
    window.run_steps(2);
    window.get_by_label("The project world has changes that are not saved.");
    click(&mut window, "Save the project");
    wait(&mut window, "the saved project", |app| {
        is_quiet(app) && app.map.layers().is_empty()
    });
    assert_eq!(Project::load(&file).unwrap().layers[0].opacity, 0.25);
    assert!(app(&mut window).project.is_none());

    open_project(&mut window, &file);
    top(&mut window).opacity = 1.0;
    app(&mut window).leave(Leaving::New, &context);
    window.run_steps(2);
    click(&mut window, "Cancel");
    assert_eq!(layers(&mut window).len(), 1);
    app(&mut window).leave(Leaving::New, &context);
    window.run_steps(2);
    click(&mut window, "Empty the map without saving");
    assert!(layers(&mut window).is_empty());
    assert_eq!(Project::load(&file).unwrap().layers[0].opacity, 0.25);
}

#[cfg(windows)]
#[test]
fn files_on_other_computers_are_opened_only_when_the_user_agrees() {
    let (_folder, file, mut project) = survey();
    if let geotiffy_core::LayerContent::File { file, .. } = &mut project.layers[1].content {
        *file = r"\\127.0.0.1\no-such-share\lower.tif".into();
    }
    project.save(&file, true).unwrap();
    let mut window = window();
    open_project(&mut window, &file);
    window.get_by_label_contains("names files on other computers: 127.0.0.1");
    click(&mut window, "Leave them out");
    wait(&mut window, "the project", |app| {
        app.next_project.is_none() && is_quiet(app)
    });
    assert_eq!(layers(&mut window), ["Hills", "Lower"]);
    let LayerData::Missing(missing) = &app(&mut window).map.layers()[1].data else {
        panic!("not missing");
    };
    assert_eq!(
        missing.reason,
        "It lies on another computer, and was left out."
    );

    // This computer, under a name that Windows takes for another one: nothing leaves it.
    open_project(&mut window, &file);
    click(&mut window, "Open them");
    wait(&mut window, "the project", |app| {
        app.next_project.is_none() && is_quiet(app)
    });
    let LayerData::Missing(missing) = &app(&mut window).map.layers()[1].data else {
        panic!("not missing");
    };
    assert!(
        missing.reason.starts_with("cannot open"),
        "{}",
        missing.reason
    );
}

#[test]
fn the_menu_file_offers_what_the_map_allows() {
    let mut window = window();
    click(&mut window, "File");
    assert!(is_enabled(&window, "Open"));
    for item in ["Save project", "Save project as", "New", "Save picture"] {
        assert!(!is_enabled(&window, item), "{item}");
    }
    window.key_press(Key::Escape);
    window.run_steps(2);
    let (_folder, path) = super::file(test_files::write_world);
    app(&mut window).waiting.push_back(path);
    wait(&mut window, "the file", is_quiet);
    click(&mut window, "File");
    for item in [
        "Open",
        "Save project",
        "Save project as",
        "New",
        "Save picture",
    ] {
        assert!(is_enabled(&window, item), "{item}");
    }
    click(&mut window, "New");
    assert!(layers(&mut window).is_empty());
}

#[test]
fn the_title_names_the_project_and_closing_asks_before_its_changes_are_lost() {
    use super::editing::{ask_to_close, commands};
    use egui::ViewportCommand::{CancelClose, Close, Title};

    let (_folder, file, mut project) = survey();
    // The file has one band only.
    if let geotiffy_core::LayerContent::File { style, .. } = &mut project.layers[0].content {
        *style = Style::grey(geotiffy_core::Channel::new(
            2,
            geotiffy_core::Rule::Extremes,
        ));
    }
    project.save(&file, true).unwrap();
    let mut window = window();
    app(&mut window).waiting.push_back(file.clone());
    let (mut given, deadline) = (Vec::new(), Instant::now() + Duration::from_secs(20));
    while given.is_empty() || !is_quiet(app(&mut window)) {
        assert!(
            Instant::now() < deadline,
            "still waiting for the project: {given:?}"
        );
        window.step();
        given.extend(commands(&window));
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        given.contains(&Title("survey - Geotiffy".into())),
        "{given:?}"
    );
    let state = app(&mut window);
    let problem = state.shown[&state.map.layers()[0].id()]
        .style_problem
        .clone();
    assert!(
        problem
            .unwrap()
            .starts_with("its style does not suit the file: the style shows band 2")
    );

    assert!(!ask_to_close(&mut window).contains(&CancelClose));
    let mut window = super::window();
    open_project(&mut window, &file);
    top(&mut window).is_visible = false;
    assert!(ask_to_close(&mut window).contains(&CancelClose));
    window.run_steps(3);
    window.get_by_label("The project survey has changes that are not saved.");
    window.get_by_label("Close without saving").click();
    window.step();
    let mut given = commands(&window);
    window.step();
    given.extend(commands(&window));
    assert!(given.contains(&Close), "{given:?}");
}

#[test]
fn files_open_again_after_a_project_has_been_given_up() {
    let (folder, file, project) = survey();
    let other = folder.path().join("other.geotiffy");
    project.save(&other, false).unwrap();
    let mut window = window();
    open_project(&mut window, &file);
    top(&mut window).name = "Top".into();
    // A folder in its place cannot be replaced.
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    open_project(&mut window, &other);
    click(&mut window, "Save the project");
    wait(&mut window, "the message", |app| !app.messages.is_empty());
    assert_eq!(layers(&mut window), ["Top", "Lower"]);
    let hills = folder.path().join("hills.tif");
    app(&mut window).waiting.push_back(hills);
    wait(&mut window, "the file", |app| app.map.layers().len() == 3);

    open_project(&mut window, &other);
    click(&mut window, "Cancel");
    open_project(&mut window, &folder.path().join("lower.tif"));
    assert_eq!(layers(&mut window), ["lower", "hills", "Top", "Lower"]);
}

#[test]
fn what_is_changed_while_a_project_still_opens_is_not_lost() {
    let (_folder, file, _) = survey();
    let mut window = window();
    app(&mut window).waiting.push_back(file);
    while app(&mut window).map.layers().is_empty() {
        window.step();
    }
    let state = app(&mut window);
    assert_eq!(state.map.layers().len(), 1);
    assert!(!state.project_has_changes());
    // What is still to come belongs to the map too.
    let names: Vec<String> = (state.current_project().layers.into_iter())
        .map(|layer| layer.name)
        .collect();
    assert_eq!(names, ["Hills", "Lower"]);
    top(&mut window).name = "Below".into();
    wait(&mut window, "the project", is_quiet);
    assert_eq!(layers(&mut window), ["Hills", "Below"]);
    assert!(app(&mut window).project_has_changes());
}

#[test]
fn a_project_that_is_saved_after_the_map_was_emptied_does_not_name_the_new_one() {
    let (folder, path) = super::file(test_files::write_world);
    let mut window = open(&[&path]);
    let context = window.ctx.clone();
    let file = folder.path().join("world.geotiffy");
    let (answer, asked) = std::sync::mpsc::channel();
    app(&mut window).save_project_with(None, &context, move || Ok(asked.recv().ok()));
    app(&mut window).new_map(&context);
    answer.send((file.clone(), false)).unwrap();
    wait(&mut window, "the project", is_quiet);
    assert_eq!(Project::load(&file).unwrap().layers.len(), 1);
    assert!(app(&mut window).project.is_none());
}

#[test]
fn closing_waits_for_a_project_that_is_being_written() {
    let mut window = window();
    let context = window.ctx.clone();
    let is_written = Arc::new(AtomicBool::new(false));
    let written = is_written.clone();
    let job = Job::start(&context, move || {
        thread::sleep(Duration::from_millis(300));
        written.store(true, Ordering::Relaxed);
        Ok(None)
    });
    let state = app(&mut window);
    state.saving_project = Some(crate::app::projects::Saving {
        job,
        is_writing: Arc::new(AtomicBool::new(true)),
        map_number: 0,
        then: None,
    });
    state.close();
    assert!(is_written.load(Ordering::Relaxed));
}
