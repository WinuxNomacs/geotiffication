use std::collections::{BTreeMap, HashMap};

use super::super::basemaps::KeptService;
use super::super::open_dialog::Folders;
use super::super::settings::{KEY, MOST_RECENT, Settings, Side, problem_with};
use super::*;

/// Keeps settings as eframe does, without a file.
#[derive(Default)]
struct Memory(HashMap<String, String>);

impl eframe::Storage for Memory {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }

    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.into(), value);
    }

    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }

    fn flush(&mut self) {}
}

fn restart(storage: &Memory) -> Window {
    let mut window = window();
    let settings = eframe::get_value(storage, KEY).unwrap_or_default();
    app(&mut window).use_settings(settings);
    window.step();
    window
}

#[test]
fn settings_are_kept_between_runs_and_what_makes_no_sense_in_them_is_left_out() {
    let folder = tempfile::tempdir().unwrap();
    let mut window = window();
    let app_now = app(&mut window);
    app_now.panels[1].place = Place::Right;
    app_now.panels[0].place = Place::Floating(pos2(40.0, 60.0));
    let chosen = folder.path().join("maps").join("hills.tif");
    app_now.folders = Folders::new(BTreeMap::from([(
        "Open files".into(),
        folder.path().to_owned(),
    )]));
    app_now.opened(&chosen);
    let mut storage = Memory::default();
    eframe::App::save(app(&mut window), &mut storage);

    let mut window = restart(&storage);
    let settings = app(&mut window).settings();
    assert_eq!(settings.panels["Layers"], Side::Floating(40.0, 60.0));
    assert_eq!(settings.panels["Results"], Side::Right);
    assert_eq!(settings.panels["Style"], Side::Right);
    assert_eq!(settings.recent, [std::path::absolute(&chosen).unwrap()]);
    assert_eq!(settings.folders["Open files"], folder.path());

    let nonsense = Settings {
        panels: BTreeMap::from([
            ("Layers".into(), Side::Floating(f32::NAN, 0.0)),
            ("Results".into(), Side::Floating(-5e9, 5e9)),
            ("Unknown".into(), Side::Left),
        ]),
        recent: [PathBuf::from("relative.tif")]
            .into_iter()
            .chain((0..20).map(|number| folder.path().join(format!("{number}.tif"))))
            .collect(),
        folders: BTreeMap::from([("Open files".into(), PathBuf::from("relative"))]),
        basemaps: vec!["openstreetmap".into(), "unknown".into()],
        services: ["https://a.org/{z}/{x}/{y}.png", "file:///{z}/{x}/{y}.png"]
            .map(|address| KeptService {
                name: "Mine".into(),
                address: address.into(),
                finest_level: 19,
                credit: String::new(),
            })
            .to_vec(),
    };
    eframe::set_value(&mut storage, KEY, &nonsense);
    let mut window = restart(&storage);
    let settings = app(&mut window).settings();
    assert_eq!(settings.panels["Layers"], Side::Left);
    assert_eq!(settings.panels["Results"], Side::Floating(0.0, 10_000.0));
    assert!(!settings.panels.contains_key("Unknown"));
    assert_eq!(settings.recent.len(), MOST_RECENT);
    assert_eq!(settings.recent[0], folder.path().join("0.tif"));
    assert!(settings.folders.is_empty());
    assert_eq!(settings.basemaps, ["openstreetmap"]);
    assert_eq!(settings.services, nonsense.services[..1]);

    // A damaged file of settings is as if there were none.
    eframe::Storage::set_string(&mut storage, KEY, "(panels: {".into());
    let mut window = restart(&storage);
    assert_eq!(app(&mut window).settings(), window_settings());
}

/// Those of a window that has never run before.
fn window_settings() -> Settings {
    let mut window = window();
    app(&mut window).settings()
}

#[test]
fn recent_files_come_first_and_one_that_cannot_be_opened_is_forgotten() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| std::path::absolute(folder.path().join(name)).unwrap();
    test_files::write_world(&at("one.tif"));
    test_files::write_world(&at("two.tif"));
    let mut window = open(&[&at("one.tif"), &at("two.tif"), &at("one.tif")]);
    assert_eq!(app(&mut window).recent, [at("one.tif"), at("two.tif")]);

    let context = window.ctx.clone();
    let project = at("both.geotiffy");
    let chosen = project.clone();
    app(&mut window).save_project_with(None, &context, move || Ok(Some((chosen, false))));
    wait(&mut window, "the project", is_quiet);
    app(&mut window).leave(Leaving::New, &context);
    window.run_steps(2);
    assert!(layers(&mut window).is_empty());
    window.get_by_label("Opened last:");

    // A saved project comes first, and one that is opened does too.
    assert_eq!(app(&mut window).recent[0], project);
    app(&mut window).recent = vec![at("one.tif"), project.clone(), at("two.tif")];
    window.run_steps(2);
    window.get_by_label("both.geotiffy").click();
    wait(&mut window, "the project", |app| {
        !app.map.layers().is_empty() && is_quiet(app)
    });
    assert_eq!(layers(&mut window).len(), 3);
    assert_eq!(app(&mut window).recent[0], project);

    app(&mut window).recent.push(at("gone.tif"));
    click(&mut window, "File");
    click(&mut window, "Recent");
    click(&mut window, "gone.tif");
    wait(&mut window, "the file", is_quiet);
    let recent = [project, at("one.tif"), at("two.tif")];
    assert_eq!(app(&mut window).recent, recent);
}

#[test]
fn a_settings_file_that_cannot_be_written_is_reported_and_one_that_can_is_left_as_it_is() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("new").join("settings.ron");
    assert_eq!(problem_with(&file), None);
    std::fs::write(&file, "kept").unwrap();
    assert_eq!(problem_with(&file), None);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept");

    // A file stands where a folder would have to be.
    let problem = problem_with(&file.join("settings.ron")).unwrap();
    assert!(problem.contains("cannot be kept in"), "{problem}");

    let mut permissions = std::fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&file, permissions).unwrap();
    // The administrator of a Linux system, as in a container, may write it all the same.
    if std::fs::OpenOptions::new()
        .append(true)
        .open(&file)
        .is_err()
    {
        assert!(problem_with(&file).is_some());
    }
}

#[test]
fn about_names_the_versions_and_shows_the_licences_of_everything_inside() {
    let mut window = window();
    click(&mut window, "File");
    click(&mut window, "About Geotiffy");
    window.get_by_label(&format!("Geotiffy {}", env!("CARGO_PKG_VERSION")));
    let engines = format!(
        "With GDAL {} and PROJ {}",
        geotiffy_core::engine_version(),
        geotiffy_core::proj_version()
    );
    window.get_by_label(&engines);

    let line = "Permission is hereby granted, free of charge, to any person obtaining a copy";
    assert!(window.query_by_label(line).is_none());
    click(&mut window, "Licences");
    window.get_by_label(line);
    // Only what is in sight is laid out.
    assert!(window.query_by_label("SQLite").is_none());

    click(&mut window, "Close");
    assert!(window.query_by_label(&engines).is_none());
}
