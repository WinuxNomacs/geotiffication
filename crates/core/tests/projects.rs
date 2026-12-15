use std::fs;
use std::path::{Path, PathBuf};

use geotiffy_core::{
    Area, Colours, Crs, Drawn, MOST_LAYERS, PlacedRaster, Project, ProjectLayer, Ramp, Raster,
    Style, draw_map,
};
use tempfile::TempDir;

const UTM: u32 = 32617;

/// Two layers of hills in a folder, one of them in a folder below, side by side with some overlap.
fn survey() -> (TempDir, PathBuf, Project) {
    let folder = tempfile::tempdir().unwrap();
    let top = folder.path().join("hills.tif");
    fs::create_dir(folder.path().join("data")).unwrap();
    let below = folder.path().join("data").join("lower.tif");
    test_files::write_hills(&top, UTM, (500_000.0, 4_500_000.0), (2.0, -2.0));
    test_files::write_hills(&below, UTM, (500_100.0, 4_499_900.0), (4.0, -4.0));
    let style = |file: &Path, ramp| {
        let mut style = Raster::open(file).unwrap().first_style().unwrap();
        let Colours::Ramp { ramp: chosen, .. } = &mut style.colours else {
            panic!("{style:?}")
        };
        *chosen = ramp;
        style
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
            ProjectLayer {
                style: style(&top, Ramp::Batlow),
                file: top,
                name: "Hills".into(),
                is_visible: true,
                opacity: 0.5,
            },
            ProjectLayer {
                style: style(&below, Ramp::Viridis),
                file: below,
                name: "Lower".into(),
                is_visible: true,
                opacity: 1.0,
            },
        ],
    };
    let file = folder.path().join("survey.geotiffy");
    (folder, file, project)
}

#[test]
fn a_project_opens_with_the_layers_styles_system_and_view_it_was_saved_with() {
    let (_folder, file, mut project) = survey();
    project.layers[1].is_visible = false;
    project.save(&file, false).unwrap();
    assert_eq!(Project::load(&file).unwrap(), project);
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(r#""file": "hills.tif""#), "{text}");
    assert!(text.contains(r#""file": "data/lower.tif""#), "{text}");

    // Without a system that can be written down whole, its code is enough.
    let mut document: serde_json::Value = serde_json::from_str(&text).unwrap();
    document["crs"]["definition"] = serde_json::Value::Null;
    fs::write(&file, document.to_string()).unwrap();
    assert_eq!(Project::load(&file).unwrap().crs, project.crs);
}

#[test]
fn a_folder_moved_with_its_project_still_opens_and_files_elsewhere_keep_their_place() {
    let (folder, file, mut project) = survey();
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = elsewhere.path().join("outside.tif");
    test_files::write_hills(&outside, UTM, (500_000.0, 4_500_000.0), (2.0, -2.0));
    project.layers[0].file = outside.clone();
    project.save(&file, false).unwrap();

    let moved = tempfile::tempdir().unwrap();
    let moved_folder = moved.path().join("copy");
    fs::create_dir_all(moved_folder.join("data")).unwrap();
    fs::copy(&file, moved_folder.join("survey.geotiffy")).unwrap();
    let lower = Path::new("data").join("lower.tif");
    fs::copy(folder.path().join(&lower), moved_folder.join(&lower)).unwrap();
    drop(folder);

    let opened = Project::load(&moved_folder.join("survey.geotiffy")).unwrap();
    let files: Vec<&Path> = opened
        .layers
        .iter()
        .map(|layer| layer.file.as_path())
        .collect();
    let outside = std::path::absolute(&outside).unwrap();
    let lower = std::path::absolute(moved_folder.join(lower)).unwrap();
    assert_eq!(files, [outside.as_path(), lower.as_path()]);
    assert!(opened.draw(100).is_ok());
}

#[test]
fn damaged_or_hostile_projects_are_refused_with_the_reason() {
    let (folder, file, project) = survey();
    project.save(&file, false).unwrap();
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    let changed = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut document = saved.clone();
        change(&mut document);
        document.to_string()
    };
    let layer = saved["layers"][0].clone();
    let cases: Vec<(String, &str)> = vec![
        ("{ \"layers\": ".into(), "it is damaged"),
        (
            r#"{"geotiffy_style": 1}"#.into(),
            "it is not a project made by geotiffy",
        ),
        (
            changed(&|it| it["geotiffy_project"] = 2.into()),
            "it was made by a later version of geotiffy",
        ),
        (
            changed(&|it| it["extra"] = 1.into()),
            "it is damaged: unknown field",
        ),
        (
            changed(&|it| it["layers"] = vec![layer.clone(); MOST_LAYERS + 1].into()),
            "it has more than 1000 layers",
        ),
        (
            changed(&|it| it["layers"][1]["opacity"] = 2.0.into()),
            "it is damaged: some of its numbers make no sense",
        ),
        (
            changed(&|it| it["view"]["east"] = 0.into()),
            "it is damaged: some of its numbers make no sense",
        ),
        (
            changed(&|it| it["layers"][1]["name"] = "a".repeat(1001).into()),
            "layer 2 has too long a name",
        ),
        (
            changed(&|it| it["layers"][0]["file"] = "".into()),
            "layer 1 names its file in a way that is not allowed",
        ),
        (
            changed(&|it| it["layers"][0]["style"]["geotiffy_style"] = 9.into()),
            "layer 1 has a style made by a later version of geotiffy",
        ),
        (
            changed(&|it| it["layers"][0]["style"]["show"]["ramp"]["colours"] = "nothing".into()),
            "layer 1 has a style that is damaged",
        ),
        // GDAL would read a file or an address given in place of a system.
        (
            changed(&|it| it["crs"]["definition"] = "/etc/passwd".into()),
            "its coordinate system is not one that can be read",
        ),
        (
            changed(&|it| it["crs"]["definition"] = serde_json::json!({"type": "ProjectedCRS"})),
            "its coordinate system is not one that can be read",
        ),
        (
            changed(&|it| {
                it["crs"]["definition"] = serde_json::Value::Null;
                it["crs"]["epsg"] = (-1).into();
            }),
            "its coordinate system is not one that can be read",
        ),
    ];
    let hostile = folder.path().join("hostile.geotiffy");
    for (text, expected) in cases {
        fs::write(&hostile, &text).unwrap();
        let error = Project::load(&hostile).unwrap_err().to_string();
        let start = format!("cannot open the project {}: {expected}", hostile.display());
        assert!(error.starts_with(&start), "{error}\nexpected: {expected}");
    }
    fs::write(&hostile, vec![b' '; 64 * 1024 * 1024 + 1]).unwrap();
    let error = Project::load(&hostile).unwrap_err().to_string();
    assert!(error.ends_with("it is too large for a project"), "{error}");
}

#[test]
fn saving_never_replaces_a_layer_and_replaces_a_project_only_when_asked() {
    let (_folder, file, project) = survey();
    let layer = project.layers[0].file.clone();
    let before = fs::read(&layer).unwrap();
    assert!(project.save(&layer, true).is_err());
    assert_eq!(fs::read(&layer).unwrap(), before);

    project.save(&file, false).unwrap();
    let mut other = project.clone();
    other.layers.pop();
    let error = other.save(&file, false).unwrap_err().to_string();
    assert!(error.starts_with("cannot save the project"), "{error}");
    assert_eq!(Project::load(&file).unwrap(), project);
    other.save(&file, true).unwrap();
    assert_eq!(Project::load(&file).unwrap(), other);
}

#[test]
fn a_project_draws_its_shown_layers_in_order_over_its_view() {
    let (_folder, _file, mut project) = survey();
    let open = |layer: &ProjectLayer| {
        let raster = Raster::open(&layer.file).unwrap();
        PlacedRaster::new(raster, project.crs.as_ref()).unwrap()
    };
    let (top, below) = (open(&project.layers[0]), open(&project.layers[1]));
    let view = project.view.unwrap();
    let styles: Vec<Style> = [(&top, 0), (&below, 1)]
        .iter()
        .map(|(raster, place)| {
            raster
                .find_ranges(&project.layers[*place].style, view)
                .unwrap()
        })
        .collect();
    // The view is 400 m wide and the finest layer has pixels of 2 m.
    let drawing = project.draw(1000).unwrap();
    assert_eq!((drawing.picture.width, drawing.picture.height), (200, 200));
    let layers = [
        Drawn {
            raster: &below,
            style: &styles[1],
            opacity: 1.0,
        },
        Drawn {
            raster: &top,
            style: &styles[0],
            opacity: 0.5,
        },
    ];
    assert_eq!(
        drawing.picture.rgba,
        draw_map(&layers, view, 200, 200).unwrap().picture.rgba
    );

    let small = project.draw(50).unwrap();
    assert_eq!((small.picture.width, small.picture.height), (50, 50));

    project.layers[0].is_visible = false;
    project.view = None;
    let drawing = project.draw(10_000).unwrap();
    let whole = below.draw_whole(&project.layers[1].style, 10_000).unwrap();
    assert_eq!(drawing.picture.rgba, whole.picture.rgba);

    project.layers[1].opacity = 0.0;
    let error = project.draw(100).unwrap_err().to_string();
    assert_eq!(error, "the project shows nothing to draw");
    project.layers[1].opacity = 1.0;
    drop((top, below));
    fs::remove_file(&project.layers[1].file).unwrap();
    let error = project.draw(100).unwrap_err().to_string();
    assert!(error.starts_with("cannot draw"), "{error}");
}
