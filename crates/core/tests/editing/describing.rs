//! Changing what a file says about itself.

use geotiffy_core::{Description, Raster};

use super::*;

fn describe(editing: &mut Editing, change: impl FnOnce(&mut Description), pixels: bool) -> bool {
    let mut description = editing.description().clone();
    change(&mut description);
    editing.describe(description, pixels, &mut go_on).unwrap()
}

/// What another program reads from the file.
fn description_of(path: &Path) -> Description {
    start(path).description().clone()
}

#[test]
fn what_a_file_says_can_be_changed_and_taken_back() {
    for overviews in [false, true] {
        let (_folder, path) = folder_with(|path| write_wide(path, &["COMPRESS=DEFLATE"], 3));
        if overviews {
            test_files::build_overviews(&path, "AVERAGE", &[2, 4], false);
        }
        test_files::describe(&path, &[("TIFFTAG_SOFTWARE", "a drone"), ("flight", "7")]);
        let original = description_of(&path);
        let pixels = saved(&path, 2);
        let mut editing = start(&path);
        assert!(!describe(&mut editing, |_| (), false));
        assert!(!editing.can_undo() && !editing.has_unsaved());
        let odd = "a <b> & \"c\" = 'd'\n  two lines, höhe ☃ ";
        assert!(describe(
            &mut editing,
            |now| {
                now.crs = Some(Crs::from_epsg(2056).unwrap());
                now.nodata = Some(17.0);
                now.bands[1].name = "ground <1>".into();
                now.bands[1].unit = "ft".into();
                now.bands[2].scale = 0.1;
                now.bands[2].offset = -32.5;
                now.metadata.retain(|entry| entry.0 != "flight");
                now.metadata.push(("pilot".into(), odd.into()));
                for entry in &mut now.metadata {
                    if entry.0 == "TIFFTAG_SOFTWARE" {
                        entry.1 = "geotiffy".into();
                    }
                }
            },
            false
        ));
        let wanted = editing.description().clone();
        assert!(wanted != original && editing.has_unsaved());
        let view = editing.view().unwrap();
        let shown = Raster::open_edited(&view).unwrap();
        assert_eq!(shown.info().crs.as_ref().unwrap().epsg, Some(2056));
        assert_eq!(shown.info().bands[0].nodata, Some(17.0));
        assert_eq!(shown.info().bands[2].conversion, (0.1, -32.5));
        drop(shown);
        save(&mut editing);
        assert!(!editing.has_unsaved());
        assert!(
            description_of(&path) == wanted,
            "{:?}",
            description_of(&path)
        );
        assert_eq!(test_files::meaning(&path, 3), (0.1, -32.5));
        assert_eq!(test_files::description(&path, "pilot").unwrap(), odd);
        assert_eq!(test_files::description(&path, "flight"), None);
        let software = test_files::description(&path, "TIFFTAG_SOFTWARE");
        assert_eq!(software.as_deref(), Some("geotiffy"));
        assert!(saved(&path, 2) == pixels);
        // The raster stays where its numbers say it lies.
        let placement = Raster::open(&path).unwrap().info().placement;
        let placement = placement.unwrap();
        assert_eq!((placement.west, placement.north), (500_000.0, 4_983_000.0));

        assert!(editing.undo() && editing.has_unsaved());
        save(&mut editing);
        assert!(
            description_of(&path) == original,
            "{:?}",
            description_of(&path)
        );
    }
}

#[test]
fn a_new_nodata_value_can_take_the_pixels_of_the_old_one_with_it() {
    let marked = |path: &Path, value: f64| -> Vec<usize> {
        (0..=2)
            .map(|number| {
                let pixels = test_files::overview(path, 1, number);
                pixels.iter().filter(|pixel| **pixel == value).count()
            })
            .collect()
    };
    for pixels in [false, true] {
        let (_folder, path) = heights();
        test_files::build_overviews(&path, "AVERAGE", &[2, 4], false);
        let mut editing = start(&path);
        edit(
            &mut editing,
            &remove(placed(&[(10.0, 10.0), (90.0, 10.0), (90.0, 90.0)])),
        );
        save(&mut editing);
        let before = marked(&path, NODATA);
        assert!(before.iter().all(|&count| count > 0), "{before:?}");

        let mut editing = start(&path);
        assert!(describe(
            &mut editing,
            |now| now.nodata = Some(-1.0),
            pixels
        ));
        save(&mut editing);
        let nodata = Raster::open(&path).unwrap().info().bands[0].nodata;
        assert_eq!(nodata, Some(-1.0));
        let (old, new) = (marked(&path, NODATA), marked(&path, -1.0));
        match pixels {
            true => assert_eq!((old, new), (vec![0; 3], before.clone())),
            false => assert_eq!((old, new), (before.clone(), vec![0; 3])),
        }
        assert!(editing.undo());
        save(&mut editing);
        assert_eq!(marked(&path, NODATA), before);
    }
}

#[test]
fn a_file_can_stop_naming_a_nodata_value() {
    let (_folder, path) = heights();
    let mut editing = start(&path);
    assert!(describe(&mut editing, |now| now.nodata = None, false));
    assert_eq!(
        Raster::open_edited(&editing.view().unwrap())
            .unwrap()
            .info()
            .bands[0]
            .nodata,
        None
    );
    save(&mut editing);
    assert_eq!(Raster::open(&path).unwrap().info().bands[0].nodata, None);
}

#[test]
fn a_new_scale_changes_what_the_next_edit_stores() {
    let (_folder, path) = folder_with(|path| {
        test_files::write_numbers(path, (20, 10), &[100_i16; 200]);
    });
    let mut editing = start(&path);
    let scale = |now: &mut Description| now.bands[0].scale = 0.01;
    assert!(describe(&mut editing, scale, false));
    let pixel = Spot::Pixel { column: 1, row: 0 };
    edit(&mut editing, &set(pixel, &[2.5]));
    assert_eq!(unsaved(&editing, 1)[..3], [100.0, 250.0, 100.0]);
}

#[test]
fn a_description_that_no_file_can_hold_is_refused() {
    let (_folder, path) = folder_with(|path| write_wide(path, &[], 1));
    let mut editing = start(&path);
    type Change = fn(&mut Description);
    let changes: [(Change, &str); 20] = [
        (
            |now| now.nodata = Some(256.0),
            "cannot hold the nodata value 256",
        ),
        (
            |now| now.nodata = Some(0.5),
            "cannot hold the nodata value 0.5",
        ),
        (|now| now.crs = None, "not taken away"),
        (|now| now.bands[0].scale = 0.0, "a scale is"),
        (|now| now.bands[0].scale = f64::NAN, "a scale is"),
        (|now| now.bands[0].offset = f64::INFINITY, "an offset is"),
        (|now| now.bands.clear(), "has 1 bands"),
        (|now| now.bands[0].name = "x".repeat(32_001), "longer than"),
        (|now| now.bands[0].unit = "a\0b".into(), "number 0"),
        (
            |now| now.metadata.push(("a=b".into(), "c".into())),
            "cannot be the name",
        ),
        (
            |now| now.metadata.push(("AREA_OR_POINT".into(), "Point".into())),
            "cannot be changed",
        ),
        (
            |now| {
                now.metadata
                    .extend([("a".into(), "b".into()), ("a".into(), "c".into())])
            },
            "twice",
        ),
        (
            |now| {
                now.metadata
                    .extend([("a".into(), "b".into()), ("A".into(), "c".into())])
            },
            "A is there twice",
        ),
        // GDAL loses these on the way through the file.
        (
            |now| now.metadata.push(("a ".into(), "b".into())),
            "begins or ends with a space",
        ),
        (
            |now| now.metadata.push(("a".into(), String::new())),
            "cannot keep the text of a",
        ),
        (
            |now| now.metadata.push(("a".into(), " b".into())),
            "cannot keep the text of a",
        ),
        (
            |now| now.metadata.push(("a".into(), "b\u{1}".into())),
            "cannot keep the text of a",
        ),
        (
            |now| now.metadata.push(("a".into(), "b\r\nc".into())),
            "cannot keep the text of a",
        ),
        (|now| now.bands[0].name = " b".into(), "cannot keep \"b\""),
        (
            |now| now.bands[0].unit = "b\u{7f}".into(),
            "cannot keep \"b\"",
        ),
    ];
    for (change, part) in changes {
        let mut description = editing.description().clone();
        change(&mut description);
        let error = editing
            .describe(description, false, &mut go_on)
            .unwrap_err()
            .to_string();
        assert!(error.contains(part), "{error}");
        assert!(!editing.can_undo() && !editing.has_unsaved());
    }
}

#[test]
fn unusual_texts_are_kept_as_they_are() {
    let (_folder, path) = folder_with(|path| write_wide(path, &[], 1));
    let mut editing = start(&path);
    let texts = ["b ", "b\nc", "b\tc", "b=c:d", "<&>\"']]>&amp;", "Höhe 高さ"];
    let expected: Vec<(String, String)> = (texts.iter().enumerate())
        .map(|(index, text)| (format!("a{index}"), (*text).to_owned()))
        .collect();
    let mut description = editing.description().clone();
    description.metadata = expected.clone();
    description.bands[0].name = texts[4].into();
    description.bands[0].unit = texts[5].into();
    assert!(editing.describe(description, false, &mut go_on).unwrap());
    // Fails when the new file says anything else.
    let copy = editing.prepare_save(&mut go_on).unwrap();
    editing.finish_save(copy, false).unwrap();
    let found = start(&path).description().clone();
    assert_eq!(found.metadata, expected);
    assert_eq!(found.bands[0].name, texts[4]);
}

#[test]
fn a_file_that_points_on_the_ground_place_keeps_their_coordinate_system() {
    let (folder, path) = folder_with(|path| write_wide(path, &[], 1));
    let tied = folder.path().join("tied.tif");
    test_files::tie_to_points(&path, &tied);
    let mut editing = start(&tied);
    let mut description = editing.description().clone();
    description.crs = Some(Crs::from_epsg(2056).unwrap());
    let outcome = editing.describe(description, false, &mut go_on);
    let error = outcome.unwrap_err().to_string();
    assert!(error.contains("points on the ground"), "{error}");
    assert!(describe(&mut editing, |now| now.nodata = Some(3.0), false));
}
