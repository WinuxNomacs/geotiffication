use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use geotiffy_core::{
    Area, Basemap, Colours, Crs, Drawn, LayerContent, MOST_LAYERS, Picture, PictureSize,
    PlacedRaster, Project, ProjectLayer, Ramp, Raster, Service, Style, Tiles, VectorStyle, Web,
    convert_points, draw_map,
};
use tempfile::TempDir;
use test_files::tile_server::{TileServer, tile_colour};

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
                content: LayerContent::File {
                    style: style(&top, Ramp::Batlow),
                    file: top,
                },
                name: "Hills".into(),
                is_visible: true,
                opacity: 0.5,
            },
            ProjectLayer {
                content: LayerContent::File {
                    style: style(&below, Ramp::Viridis),
                    file: below,
                },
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
    if let LayerContent::File { file, .. } = &mut project.layers[0].content {
        file.clone_from(&outside);
    }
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
        .filter_map(ProjectLayer::file)
        .collect();
    let outside = std::path::absolute(&outside).unwrap();
    let lower = std::path::absolute(moved_folder.join(lower)).unwrap();
    assert_eq!(files, [outside.as_path(), lower.as_path()]);
    assert!(opened.draw(100, &Web::new(None), &[], &mut go_on).is_ok());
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
    let basemap = |service: serde_json::Value| serde_json::json!({"name": "Streets", "shown": true, "opacity": 1.0, "basemap": service});
    let cases: Vec<(String, &str)> = vec![
        ("{ \"layers\": ".into(), "it is damaged"),
        (
            r#"{"geotiffy_style": 1}"#.into(),
            "it is not a project made by Geotiffy",
        ),
        (
            changed(&|it| it["geotiffy_project"] = 4.into()),
            "it was made by a later version of Geotiffy",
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
            "layer 1 has a style made by a later version of Geotiffy",
        ),
        (
            changed(&|it| it["layers"][0]["style"]["show"]["ramp"]["colours"] = "nothing".into()),
            "layer 1 has a style that is damaged",
        ),
        (
            changed(&|it| {
                it["layers"][0]["basemap"] = serde_json::json!({"service": "openstreetmap"})
            }),
            "layer 1 is neither a raster with its style, nor a vector file with its look, nor a basemap",
        ),
        (
            changed(&|it| {
                it["layers"][0] = serde_json::json!({"name": "", "shown": true, "opacity": 1.0})
            }),
            "layer 1 is neither a raster with its style, nor a vector file with its look, nor a basemap",
        ),
        (
            changed(&|it| it["layers"][0] = basemap(serde_json::json!({"service": "esri"}))),
            "layer 1 shows a basemap that cannot be used: this version of Geotiffy does not know its service",
        ),
        (
            changed(&|it| {
                it["layers"][0] =
                    basemap(serde_json::json!({"service": "openstreetmap", "address": "x"}))
            }),
            "layer 1 shows a basemap that cannot be used: it names its service in a way that is not allowed",
        ),
        (
            changed(&|it| {
                it["layers"][0] = basemap(
                    serde_json::json!({"name": "Mine", "address": "file:///c/tiles/{z}/{x}/{y}.png"}),
                )
            }),
            "layer 1 shows a basemap that cannot be used: the address of a service starts with https:// or http://",
        ),
        (
            changed(&|it| {
                it["layers"][0] = basemap(
                    serde_json::json!({"name": "Mine\u{1b}[2J", "address": "https://a.org/"}),
                )
            }),
            "layer 1 shows a basemap that cannot be used: a service needs a name of 1 to 100 characters",
        ),
        (
            changed(&|it| {
                it["layers"][0] = basemap(
                    serde_json::json!({"name": "Mine", "address": "https://a.org/", "finest_level": 23}),
                )
            }),
            "layer 1 shows a basemap that cannot be used: the finest level of a service is at most 22",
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
    let layer = project.layers[0].file().unwrap().to_owned();
    let before = fs::read(&layer).unwrap();
    assert!(project.save(&layer, true).is_err());
    assert_eq!(fs::read(&layer).unwrap(), before);
    let other = file.with_file_name("other.tif");
    fs::write(&other, "a raster").unwrap();
    let error = project.save(&other, true).unwrap_err().to_string();
    assert!(error.contains("must end in .geotiffy"), "{error}");
    assert_eq!(fs::read_to_string(&other).unwrap(), "a raster");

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
        let raster = Raster::open(layer.file().unwrap()).unwrap();
        PlacedRaster::new(raster, project.crs.as_ref()).unwrap()
    };
    let (top, below) = (open(&project.layers[0]), open(&project.layers[1]));
    let view = project.view.unwrap();
    let styles: Vec<Style> = [(&top, 0), (&below, 1)]
        .iter()
        .map(|(raster, place)| {
            raster
                .find_ranges(project.layers[*place].style().unwrap(), view)
                .unwrap()
        })
        .collect();
    // The view is 400 m wide and the finest layer has pixels of 2 m.
    let web = Web::new(None);
    let drawing = project.draw(1000, &web, &[], &mut go_on).unwrap().drawing;
    assert_eq!((drawing.picture.width, drawing.picture.height), (200, 200));
    let layers = [
        Drawn::Raster {
            raster: &below,
            style: &styles[1],
            opacity: 1.0,
        },
        Drawn::Raster {
            raster: &top,
            style: &styles[0],
            opacity: 0.5,
        },
    ];
    assert_eq!(
        drawing.picture.rgba,
        draw_map(&layers, view, 200, 200).unwrap().picture.rgba
    );

    let small = project.draw(50, &web, &[], &mut go_on).unwrap().drawing;
    assert_eq!((small.picture.width, small.picture.height), (50, 50));

    project.layers[0].is_visible = false;
    project.view = None;
    let drawing = project.draw(10_000, &web, &[], &mut go_on).unwrap().drawing;
    let whole = below
        .draw_whole(project.layers[1].style().unwrap(), 10_000)
        .unwrap();
    assert_eq!(drawing.picture.rgba, whole.picture.rgba);

    project.layers[1].opacity = 0.0;
    let error = project
        .draw(100, &web, &[], &mut go_on)
        .unwrap_err()
        .to_string();
    assert_eq!(error, "the project shows nothing to draw");
    project.layers[1].opacity = 1.0;
    drop((top, below));
    fs::remove_file(project.layers[1].file().unwrap()).unwrap();
    let error = project
        .draw(100, &web, &[], &mut go_on)
        .unwrap_err()
        .to_string();
    assert!(error.starts_with("cannot draw"), "{error}");
}

#[test]
fn a_picture_can_have_an_exact_size_and_a_map_without_a_system_gets_that_of_its_lowest_raster() {
    let (folder, _file, mut project) = survey();
    let web = Web::new(None);
    let mut add = |place: usize, name: &str, write: &dyn Fn(&Path)| {
        let file = folder.path().join(name);
        write(&file);
        let style = Raster::open(&file).unwrap().first_style().unwrap();
        let layer = ProjectLayer {
            name: name.into(),
            is_visible: true,
            opacity: 1.0,
            content: LayerContent::File { file, style },
        };
        project.layers.insert(place, layer);
    };
    // The first is in degrees, and lies in view. The last has no system, so it cannot give the map one.
    add(0, "degrees.tif", &|file| {
        test_files::write_hills(file, 4326, (-81.0, 40.649), (0.00001, -0.00001));
    });
    add(3, "nowhere.tif", &|file| {
        test_files::write_numbers(file, (2, 2), &[1_f32, 2.0, 3.0, 4.0]);
    });
    let draw = |project: &Project| {
        let drawn = project.draw(PictureSize::Exactly(200, 200), &web, &[], &mut go_on);
        drawn.unwrap().drawing.picture
    };
    let expected = draw(&project);
    project.crs = None;
    assert!(draw(&project) == expected, "the layers lie elsewhere");
    project.layers[0].is_visible = false;
    assert!(draw(&project) != expected, "the layer in degrees is seen");

    let wide = project.draw(PictureSize::Exactly(700, 30), &web, &[], &mut go_on);
    let picture = wide.unwrap().drawing.picture;
    assert_eq!((picture.width, picture.height), (700, 30));
}

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// A service that a user added, with a key, served from 127.0.0.1.
fn own_service(server: &TileServer) -> Service {
    Service::own(
        "My tiles",
        &format!("{}?key=secret", server.url()),
        18,
        "© my tiles",
    )
    .unwrap()
}

fn basemap_layer(service: Service) -> ProjectLayer {
    ProjectLayer {
        name: service.name.clone(),
        is_visible: true,
        opacity: 1.0,
        content: LayerContent::Basemap(service),
    }
}

#[test]
fn a_project_keeps_its_basemaps_without_the_key_of_a_service_a_user_added() {
    let (_folder, file, mut project) = survey();
    project.save(&file, false).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains(r#""geotiffy_project": 1,"#),
        "read by versions before basemaps: {text}"
    );

    let server = TileServer::of_tiles();
    let osm = Service::find("openstreetmap").unwrap();
    project.layers.insert(1, basemap_layer(osm));
    project.layers.push(basemap_layer(own_service(&server)));
    project.save(&file, true).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(r#""geotiffy_project": 2,"#), "{text}");
    assert!(text.contains(r#""service": "openstreetmap""#), "{text}");
    assert!(!text.contains("secret"), "{text}");

    let opened = Project::load(&file).unwrap();
    assert_eq!(opened.layers[..3], project.layers[..3]);
    let LayerContent::Basemap(kept) = &opened.layers[3].content else {
        panic!("{:?}", opened.layers[3]);
    };
    let without_key = Service {
        url: server.url(),
        ..own_service(&server)
    };
    assert_eq!(*kept, without_key);
}

#[test]
fn a_project_draws_a_basemap_under_its_rasters_only_from_a_service_this_computer_knows() {
    let (_folder, _file, mut project) = survey();
    project.layers.remove(0);
    let server = TileServer::of_tiles();
    let service = own_service(&server);
    project.layers.push(basemap_layer(service.clone()));
    // As a project that was saved keeps it, without its key.
    let mut kept = project.clone();
    if let LayerContent::Basemap(service) = &mut kept.layers[1].content {
        service.url = server.url();
    }
    let web = Web::new(None);

    let unknown = kept.draw(1000, &web, &[], &mut go_on).unwrap();
    assert!(server.requests().is_empty());
    assert_eq!(unknown.notes.len(), 1, "{:?}", unknown.notes);
    assert!(
        unknown.notes[0].starts_with("the basemap My tiles is left out"),
        "{:?}",
        unknown.notes
    );
    assert!(unknown.credits.is_empty());

    // A service of the same name at another address is another service, and so is one of another name.
    let elsewhere = Service {
        url: "https://elsewhere.example/{z}/{x}/{y}.png?key=secret".into(),
        ..service.clone()
    };
    let renamed = Service {
        name: "Other tiles".into(),
        ..service.clone()
    };
    let other = kept
        .draw(1000, &web, &[elsewhere, renamed], &mut go_on)
        .unwrap();
    assert!(server.requests().is_empty());
    assert_eq!(other.notes, unknown.notes);

    let known = kept
        .draw(1000, &web, std::slice::from_ref(&service), &mut go_on)
        .unwrap();
    assert!(known.notes.is_empty(), "{:?}", known.notes);
    assert_eq!(known.credits, ["© my tiles"]);
    let requests = server.requests();
    assert!(!requests.is_empty());
    assert!(
        requests
            .iter()
            .all(|request| request.path.ends_with("?key=secret"))
    );

    // Beside the raster the tiles show, and on it the raster.
    let crs = project.crs.clone().unwrap();
    let view = project.view.unwrap();
    let picture = &known.drawing.picture;
    let basemap = Basemap::new(service, &crs).unwrap();
    let level = basemap.level(view, picture.width, picture.height).unwrap();
    let mut tiles = Tiles::default();
    for number in basemap.needed(view, picture.width, picture.height, level) {
        let rgba = (0..256)
            .flat_map(|row| (0..256).map(move |column| (column, row)))
            .flat_map(|(column, row)| tile_colour(number.level, number.x, number.y, column, row))
            .collect();
        let tile = Picture {
            width: 256,
            height: 256,
            rgba,
        };
        tiles.insert(number, Some(std::sync::Arc::new(tile)));
    }
    let under = (basemap.draw(view, picture.width, picture.height, level, &tiles)).unwrap();
    let alone = project.layers.remove(1);
    let raster = project
        .draw(1000, &web, &[], &mut go_on)
        .unwrap()
        .drawing
        .picture;
    project.layers.push(alone);
    let (mut beside, mut on) = (0, 0);
    for at in (0..picture.rgba.len()).step_by(4) {
        let expected = match raster.rgba[at + 3] {
            0 => &under.rgba[at..at + 4],
            255 => &raster.rgba[at..at + 4],
            _ => continue,
        };
        assert_eq!(&picture.rgba[at..at + 4], expected, "pixel {}", at / 4);
        match raster.rgba[at + 3] {
            0 => beside += 1,
            _ => on += 1,
        }
    }
    assert!(
        beside > 1000 && on > 1000,
        "{beside} beside, {on} on the raster"
    );

    // A raster alone over the same tiles looks the same.
    let ProjectLayer {
        content: LayerContent::File { file, style },
        ..
    } = &project.layers[0]
    else {
        unreachable!("it is a file");
    };
    let hills = PlacedRaster::new(Raster::open(file).unwrap(), Some(&crs)).unwrap();
    let style = hills.find_ranges(style, view).unwrap();
    let own = own_service(&server);
    let size = (picture.width, picture.height);
    let alone = (hills.draw_over(&own, Some(&crs), &style, view, size, &web, &mut go_on)).unwrap();
    assert!(alone.drawing.picture == *picture && alone.credits == known.credits);

    // Tiles that cannot be downloaded are left out, and said so.
    let failing = TileServer::start(|_| test_files::tile_server::Reply::new(500, Vec::new()));
    let service = own_service(&failing);
    if let LayerContent::Basemap(kept) = &mut project.layers[1].content {
        *kept = service.clone();
    }
    let missing = project.draw(1000, &web, &[service], &mut go_on).unwrap();
    assert_eq!(missing.notes.len(), 1, "{:?}", missing.notes);
    let note = &missing.notes[0];
    assert!(
        note.contains("tiles of My tiles are missing: cannot download tile"),
        "{note}"
    );
    assert!(
        missing.credits.is_empty(),
        "no tile shows, so none is credited"
    );
}

/// A layer of a GeoJSON file in degrees, with one polygon over these corners of the survey's map.
fn field_layer(folder: &Path, corners: &[(f64, f64)]) -> ProjectLayer {
    let (utm, degrees) = (Crs::from_epsg(UTM).unwrap(), Crs::from_epsg(4326).unwrap());
    let mut ring = convert_points(&utm, &degrees, corners).unwrap();
    ring.push(ring[0]);
    let ring: Vec<String> = (ring.iter())
        .map(|corner| {
            let (x, y) = corner.unwrap();
            format!("[{x}, {y}]")
        })
        .collect();
    let file = folder.join("field.geojson");
    let text = format!(
        r#"{{"type": "Feature", "properties": {{}}, "geometry": {{"type": "Polygon", "coordinates": [[{}]]}}}}"#,
        ring.join(", ")
    );
    fs::write(&file, text).unwrap();
    ProjectLayer {
        content: LayerContent::Vector {
            file,
            style: VectorStyle {
                colour: [255, 0, 255],
                width: 2.0,
                size: 6.0,
                fill: 1.0,
            },
            assumed: None,
        },
        name: "Field".into(),
        is_visible: true,
        opacity: 1.0,
    }
}

/// The west half of what the survey's project has in view.
const WEST_HALF: [(f64, f64); 4] = [
    (500_050.0, 4_499_500.0),
    (500_250.0, 4_499_500.0),
    (500_250.0, 4_499_900.0),
    (500_050.0, 4_499_900.0),
];

#[test]
fn a_project_keeps_its_vector_layers_and_only_then_older_programs_refuse_it() {
    let (folder, file, mut project) = survey();
    project.save(&file, false).unwrap();
    let version = |file: &Path| {
        let text = fs::read_to_string(file).unwrap();
        let document: serde_json::Value = serde_json::from_str(&text).unwrap();
        document["geotiffy_project"].as_u64().unwrap()
    };
    assert_eq!(version(&file), 1);

    project
        .layers
        .insert(0, field_layer(folder.path(), &WEST_HALF));
    let LayerContent::Vector { assumed, .. } = &mut project.layers[0].content else {
        panic!()
    };
    *assumed = Some(Crs::from_epsg(4326).unwrap());
    project.save(&file, true).unwrap();
    assert_eq!(version(&file), 3);
    assert_eq!(Project::load(&file).unwrap(), project);
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(r#""file": "field.geojson""#), "{text}");
    assert!(text.contains("\"colour\": \"#ff00ff\""), "{text}");

    let refused = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut document: serde_json::Value = serde_json::from_str(&text).unwrap();
        change(&mut document["layers"][0]);
        fs::write(&file, document.to_string()).unwrap();
        Project::load(&file).unwrap_err().to_string()
    };
    let named = refused(&|layer| layer["file"] = "field.txt".into());
    assert!(
        named.contains(
            "layer 1 has the look of points, lines and polygons, but its file is not named as one"
        ),
        "{named}"
    );
    let colour = refused(&|layer| layer["vector"]["colour"] = "magenta".into());
    assert!(
        colour.contains("layer 1 has a colour that is not written as #rrggbb"),
        "{colour}"
    );
    for (name, value) in [
        ("fill", 1.5),
        ("line_width", -1.0),
        ("point_size", 1e9),
        ("fill", f64::NAN),
    ] {
        let numbers = refused(&|layer| layer["vector"][name] = value.into());
        assert!(numbers.contains("damaged"), "{name}: {numbers}");
    }
    // What could not be opened again is not written either, and the project that was there stays.
    fs::write(&file, &text).unwrap();
    for change in [
        (|style: &mut VectorStyle, _: &mut f32| style.width = 150.0)
            as fn(&mut VectorStyle, &mut f32),
        |style, _| style.size = f32::NAN,
        |style, _| style.fill = -0.5,
        |_, opacity| *opacity = f32::INFINITY,
    ] {
        let mut project = project.clone();
        let layer = &mut project.layers[0];
        let LayerContent::Vector { style, .. } = &mut layer.content else {
            panic!()
        };
        change(style, &mut layer.opacity);
        let error = project.save(&file, true).unwrap_err().to_string();
        assert!(
            error.contains("layer 1 has an opacity, a width or a size that makes no sense"),
            "{error}"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
    }

    let both = refused(&|layer| layer["style"] = serde_json::json!({}));
    assert!(
        both.contains("damaged") || both.contains("neither"),
        "{both}"
    );
}

#[test]
fn a_project_draws_its_vector_layers_among_the_others_in_the_system_of_the_map() {
    let (folder, _file, mut project) = survey();
    project
        .layers
        .insert(0, field_layer(folder.path(), &WEST_HALF));
    let draw = |project: &Project| {
        let drawn = project.draw(100, &Web::new(None), &[], &mut go_on).unwrap();
        assert_eq!(drawn.notes, [""; 0]);
        drawn.drawing.picture
    };
    let pixel = |picture: &Picture, column: usize, row: usize| {
        let at = (row * picture.width + column) * 4;
        <[u8; 4]>::try_from(&picture.rgba[at..at + 4]).unwrap()
    };
    let field = [255, 0, 255, 255];
    let picture = draw(&project);
    assert_eq!((picture.width, picture.height), (100, 100));
    assert_eq!(pixel(&picture, 25, 50), field);
    assert_ne!(pixel(&picture, 75, 50), field);
    // Its edge lies where the map says, although the file is in degrees: to a pixel, which is 4 m here.
    assert_eq!(pixel(&picture, 48, 50), field);
    assert_ne!(pixel(&picture, 52, 50), field);

    // Below the hills, which hide half of it.
    let below = {
        let mut project = project.clone();
        let layer = project.layers.remove(0);
        project.layers.push(layer);
        draw(&project)
    };
    let [red, green, blue, _] = pixel(&below, 25, 50);
    assert!(red < 255 && green > 0 && blue < 255, "{red} {green} {blue}");

    // Alone and without a view, it sets the system of the map, and all of it is drawn.
    let alone = Project {
        crs: None,
        view: None,
        layers: vec![project.layers[0].clone()],
    };
    let picture = draw(&alone);
    assert_eq!(
        pixel(&picture, picture.width / 2, picture.height / 2),
        field
    );

    // Shown twice, the file is read and placed once, and both layers are drawn.
    let twice = {
        let mut project = alone.clone();
        let mut again = project.layers[0].clone();
        again.opacity = 0.5;
        project.layers.push(again);
        draw(&project)
    };
    // Where the field hides all below it: the soft edge of its outline, in the margin of the picture, is drawn twice.
    let solid = |picture: &Picture| -> Vec<[u8; 4]> { picture.rgba.as_chunks::<4>().0.to_vec() };
    let (once, twice) = (solid(&picture), solid(&twice));
    assert!(once.iter().filter(|it| it[3] == 255).count() > 5000);
    for (once, twice) in once.iter().zip(&twice).filter(|(once, _)| once[3] == 255) {
        assert_eq!(once, twice);
    }

    // Stopped while a file is read, it ends.
    let stopped = alone.draw(100, &Web::new(None), &[], &mut |_| ControlFlow::Break(()));
    assert!(stopped.unwrap_err().is_cancelled());

    fs::remove_file(folder.path().join("field.geojson")).unwrap();
    let gone = project
        .draw(100, &Web::new(None), &[], &mut go_on)
        .unwrap_err();
    assert!(gone.to_string().contains("field.geojson"), "{gone}");
}

/// A single point has neither width nor height, and a project that shows nothing else is still drawn.
#[test]
fn a_project_of_a_single_point_is_drawn_around_it() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("point.geojson");
    fs::write(&file, r#"{"type": "Point", "coordinates": [3.5, 45.25]}"#).unwrap();
    let project = Project {
        crs: None,
        view: None,
        layers: vec![ProjectLayer {
            content: LayerContent::Vector {
                file,
                style: VectorStyle::nth(0),
                assumed: None,
            },
            name: "Point".into(),
            is_visible: true,
            opacity: 1.0,
        }],
    };
    let drawn = project.draw(64, &Web::new(None), &[], &mut go_on).unwrap();
    let picture = drawn.drawing.picture;
    assert_eq!((picture.width, picture.height), (64, 64));
    assert_eq!(picture.rgba[(32 * 64 + 32) * 4 + 3], 255);
    assert_eq!(picture.rgba[3], 0);
}

fn one_vector_layer(file: PathBuf) -> Project {
    Project {
        crs: None,
        view: None,
        layers: vec![ProjectLayer {
            content: LayerContent::Vector {
                file,
                style: VectorStyle::nth(0),
                assumed: None,
            },
            name: "Features".into(),
            is_visible: true,
            opacity: 1.0,
        }],
    }
}

#[test]
fn a_file_without_anything_that_has_a_place_is_named_when_nothing_else_is_drawn() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("empty.geojson");
    fs::write(
        &file,
        r#"{"type": "Feature", "properties": {"name": "nowhere"}, "geometry": null}"#,
    )
    .unwrap();
    let project = one_vector_layer(file);
    let error = project
        .draw(64, &Web::new(None), &[], &mut go_on)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("empty.geojson") && error.contains("it holds no points, lines or polygons"),
        "{error}"
    );
}

/// Points lie on the very edge of all that a file covers, and are as wide as any other.
#[test]
fn a_picture_of_everything_has_room_for_the_points_on_its_edge() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("corners.geojson");
    fs::write(
        &file,
        r#"{"type": "MultiPoint", "coordinates": [[3.0, 45.0], [4.0, 46.0]]}"#,
    )
    .unwrap();
    let drawn = one_vector_layer(file)
        .draw(100, &Web::new(None), &[], &mut go_on)
        .unwrap();
    let picture = drawn.drawing.picture;
    assert_eq!((picture.width, picture.height), (100, 100));
    let is_drawn = |x: usize, y: usize| picture.rgba[(y * 100 + x) * 4 + 3] > 127;
    let covered = |columns: std::ops::Range<usize>, rows: std::ops::Range<usize>| {
        (rows.clone())
            .flat_map(|y| columns.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| is_drawn(x, y))
            .count()
    };
    // A disc 6 pixels across covers about 28 of them: each point is whole, in its corner.
    let (south_west, north_east) = (covered(0..50, 50..100), covered(50..100, 0..50));
    assert!(
        (24..=34).contains(&south_west) && (24..=34).contains(&north_east),
        "{south_west} {north_east}"
    );
    // And nothing of them touches the edge.
    let on_edge = covered(0..100, 0..1)
        + covered(0..100, 99..100)
        + covered(0..1, 0..100)
        + covered(99..100, 0..100);
    assert_eq!(on_edge, 0);
}
