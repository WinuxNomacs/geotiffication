//! Saving edits: what stays in the file, and what happens when something goes wrong.

use std::fs;
use std::path::Path;

use super::*;

const SQUARE: [(f64, f64); 4] = [(40.0, 30.0), (90.0, 30.0), (90.0, 80.0), (40.0, 80.0)];

fn in_square(index: usize, width: usize) -> bool {
    (40..90).contains(&(index % width)) && (30..80).contains(&(index / width))
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn save_failure(editing: &Editing) -> String {
    match editing.prepare_save(&mut go_on) {
        Ok(_) => panic!("it was saved"),
        Err(error) => error.to_string(),
    }
}

/// Writes a colourful raster as the kind of file that these options make.
fn write_colours(path: &Path, kind: &str, options: &[&str]) {
    let plain = path.with_extension("plain");
    let place = (500_000.0, 4_983_000.0);
    test_files::write_bytes(&plain, (1100, 600, 3), place, 10.0, |x, y, band| {
        // With some noise, which JPEG changes a little each time it stores it.
        (60 + x / 10 + y / 10 + band * 10 + (x * (band * 7 + 3) + y * (band * 5 + 1)) % 23) as u8
    });
    test_files::write_as(&plain, kind, options, path);
    fs::remove_file(plain).unwrap();
}

#[test]
fn other_kinds_of_file_are_saved_as_a_new_geotiff() {
    let (folder, path) = folder_with(|path| write_colours(path, "PNG", &[]));
    let original = fs::read(&path).unwrap();
    let mut editing = start(&path);
    assert!(!editing.saving().unwrap().can_replace);
    edit(&mut editing, &set(placed(&SQUARE), &[1.0, 2.0, 3.0]));
    let error = save_failure(&editing);
    assert!(error.contains("of the kind PNG"), "{error}");
    let result = folder.path().join("new.tif");
    editing.save_as(&result, false, &mut go_on).unwrap();
    for band in 1..=3 {
        assert!(saved(&result, band) == unsaved(&editing, band));
        assert_eq!(saved(&result, band)[40 * 1100 + 50], band as f64);
    }
    assert_eq!(Raster::open(&result).unwrap().info().format, "GeoTIFF");
    assert!(fs::read(&path).unwrap() == original);
    assert!(editing.has_unsaved());
}

#[test]
fn saving_under_another_name_leaves_the_file_and_its_edits() {
    let (folder, path) = heights();
    let original = fs::read(&path).unwrap();
    let mut editing = start(&path);
    edit(&mut editing, &set(placed(&SQUARE), &[1.0]));
    let result = folder.path().join("new.tif");
    editing.save_as(&result, false, &mut go_on).unwrap();
    assert!(saved(&result, 1) == unsaved(&editing, 1));
    assert!(fs::read(&path).unwrap() == original && editing.has_unsaved());
    // Neither over another file without permission nor over the one that is edited.
    for (name, overwrite, part) in [
        (&result, false, "exists already"),
        (&path, true, "is the file being read"),
    ] {
        let error = editing.save_as(name, overwrite, &mut go_on).unwrap_err();
        assert!(error.to_string().contains(part), "{error}");
    }
    editing.save_as(&result, true, &mut go_on).unwrap();
    assert_eq!(names(folder.path()), ["new.tif", "sample.tif"]);
}

#[test]
fn a_cloud_optimized_file_stays_one() {
    test_files::in_parallel(&["DEFLATE", "LZW", "NONE", "ZSTD"], |_, &compression| {
        let option = format!("COMPRESS={compression}");
        let (_folder, path) = folder_with(|path| write_colours(path, "COG", &[&option]));
        let before = saved(&path, 2);
        let mut editing = start(&path);
        let saving = editing.saving().unwrap();
        assert!(saving.can_replace && !saving.is_lossy && !saving.loses_layout);
        edit(&mut editing, &set(placed(&SQUARE), &[7.0]));
        let expected = unsaved(&editing, 2);
        save(&mut editing);
        assert!(
            saved(&path, 2) == expected && expected != before,
            "{compression}"
        );
        assert_eq!(test_files::storage(&path, "LAYOUT").as_deref(), Some("COG"));
        let kept = test_files::storage(&path, "COMPRESSION");
        assert_eq!(kept.as_deref().unwrap_or("NONE"), compression);
        assert!(editing.undo());
        save(&mut editing);
        assert!(saved(&path, 2) == before);
    });
}

#[test]
fn a_jpeg_file_changes_only_in_the_blocks_with_edits() {
    for (kind, options) in [
        (
            "GTiff",
            // So good that storing the same pixels once more changes some.
            &[
                "COMPRESS=JPEG",
                "TILED=YES",
                "PHOTOMETRIC=YCBCR",
                "JPEG_QUALITY=98",
            ][..],
        ),
        ("GTiff", &["COMPRESS=JPEG", "TILED=YES", "INTERLEAVE=BAND"]),
        ("COG", &["COMPRESS=JPEG", "BLOCKSIZE=256"]),
    ] {
        let (_folder, path) = folder_with(|path| write_colours(path, kind, options));
        let before = saved(&path, 1);
        let mut editing = start(&path);
        let saving = editing.saving().unwrap();
        assert!(saving.can_replace && saving.is_lossy);
        assert_eq!(saving.loses_layout, kind == "COG");
        edit(&mut editing, &set(placed(&SQUARE), &[200.0]));
        save(&mut editing);
        let info = Raster::open(&path).unwrap().info().clone();
        assert!(info.compression.unwrap().contains("JPEG"));
        for (index, (new, old)) in saved(&path, 1).iter().zip(&before).enumerate() {
            let (x, y) = (index % 1100, index / 1100);
            if in_square(index, 1100) {
                // What JPEG makes of a sharp edge.
                assert!((new - 200.0).abs() < 40.0, "{kind} {x} {y}: {new}");
            } else if x >= 256 || y >= 256 {
                assert_eq!(new, old, "{kind} {x} {y}");
            }
        }
    }
}

#[test]
fn a_jpeg_file_gets_a_mask_rather_than_a_nodata_value() {
    let options = ["COMPRESS=JPEG", "TILED=YES", "PHOTOMETRIC=YCBCR"];
    let (_folder, path) = folder_with(|path| write_colours(path, "GTiff", &options));
    test_files::build_overviews(&path, "AVERAGE", &[2, 4], false);
    let mut editing = start(&path);
    let edited = edit(&mut editing, &remove(placed(&SQUARE)));
    assert_eq!(edited.marking, Some(NewMarking::Mask));
    save(&mut editing);
    let visible = test_files::visible(&path);
    for (index, seen) in visible.into_iter().enumerate() {
        assert_eq!(seen, !in_square(index, 1100));
    }
}

#[test]
fn a_file_that_allows_small_errors_gets_no_more_of_them() {
    let (_folder, path) = folder_with(|path| {
        let plain = path.with_extension("plain");
        test_files::write(&plain, "DEFLATE");
        let options = ["COMPRESS=LERC_DEFLATE", "MAX_Z_ERROR=0.4", "TILED=YES"];
        test_files::write_as(&plain, "GTiff", &options, path);
        fs::remove_file(plain).unwrap();
    });
    test_files::build_overviews(&path, "AVERAGE", &[2], false);
    let before = saved(&path, 1);
    let mut editing = start(&path);
    edit(&mut editing, &remove(placed(&SQUARE)));
    edit(
        &mut editing,
        &set(
            Spot::Pixel {
                column: 50,
                row: 40,
            },
            &[123.456],
        ),
    );
    save(&mut editing);
    for (index, (new, old)) in saved(&path, 1).iter().zip(&before).enumerate() {
        let expected = match in_square(index, WIDTH) {
            true if index == 40 * WIDTH + 50 => f64::from(123.456_f32),
            true => NODATA,
            false => *old,
        };
        assert_eq!(*new, expected, "{index}");
    }
    assert_eq!(
        Raster::open(&path).unwrap().info().compression.as_deref(),
        Some("LERC_DEFLATE")
    );
}

#[test]
fn a_file_that_another_program_has_changed_is_not_replaced() {
    let (folder, path) = heights();
    let mut editing = start(&path);
    edit(&mut editing, &set(placed(&SQUARE), &[1.0]));
    let copy = editing.prepare_save(&mut go_on).unwrap();
    test_files::describe(&path, &[("by", "another program")]);
    let changed = fs::read(&path).unwrap();
    let part = "another program has changed the file";
    let error = editing.finish_save(copy, true).unwrap_err().to_string();
    assert!(error.contains(part), "{error}");
    let error = save_failure(&editing);
    assert!(error.contains(part), "{error}");
    let error = failure(&mut editing, &set(placed(&SQUARE), &[2.0]));
    assert!(error.contains(part), "{error}");
    assert!(fs::read(&path).unwrap() == changed);
    assert_eq!(names(folder.path()), ["sample.tif"]);
}

/// Runs something that can be stopped, and stops it at each of its reports. Returns how many there were.
fn stop_everywhere(mut run: impl FnMut(&mut dyn FnMut(f64) -> ControlFlow<()>) -> bool) -> usize {
    for most in 0.. {
        let mut reports = 0;
        let mut last = 0.0;
        let was_stopped = run(&mut |part| {
            assert!((last..=1.0).contains(&part), "from {last} to {part}");
            last = part;
            reports += 1;
            match reports > most {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            }
        });
        if !was_stopped {
            return most;
        }
    }
    unreachable!()
}

#[test]
fn stopping_at_any_moment_changes_nothing() {
    test_files::in_parallel(
        &[&["TILED=YES"][..], &["COMPRESS=DEFLATE"]],
        |_, &options| {
            let (folder, path) = folder_with(|path| write_colours(path, "GTiff", options));
            test_files::build_overviews(&path, "AVERAGE", &[2, 4], true);
            let files = names(folder.path());
            let original = fs::read(&path).unwrap();
            let mut editing = start(&path);
            edit(&mut editing, &set(placed(&SQUARE), &[1.0]));
            let before = unsaved(&editing, 1);

            // It has to look for a value that no pixel has first.
            let across = remove(placed(&[(100.0, 100.0), (1000.0, 100.0), (900.0, 590.0)]));
            let times = stop_everywhere(|on_progress| match editing.edit(&across, on_progress) {
                Ok(_) => false,
                Err(error) => {
                    assert!(error.is_cancelled(), "{error}");
                    assert!(unsaved(&editing, 1) == before && !editing.can_redo());
                    assert_eq!(editing.description().nodata, None);
                    true
                }
            });
            assert!(times > 5, "{times}");

            let mut copy = None;
            let times = stop_everywhere(|on_progress| match editing.prepare_save(on_progress) {
                Ok(new) => {
                    copy = Some(new);
                    false
                }
                Err(error) => {
                    assert!(error.is_cancelled(), "{error}");
                    assert_eq!(names(folder.path()), files);
                    true
                }
            });
            assert!(times > 3, "{times}");
            // And also when all of it is done.
            drop(copy);
            assert_eq!(names(folder.path()), files);
            assert!(fs::read(&path).unwrap() == original);

            let result = folder.path().join("new.tif");
            stop_everywhere(
                |on_progress| match editing.save_as(&result, false, on_progress) {
                    Ok(()) => false,
                    Err(error) => {
                        assert!(error.is_cancelled(), "{error}");
                        assert_eq!(names(folder.path()), files);
                        true
                    }
                },
            );
            assert!(saved(&result, 1) == unsaved(&editing, 1));
        },
    );
}

#[test]
fn a_damaged_block_is_an_error_where_it_is_needed_and_kept_elsewhere() {
    // Edits change pieces of at least 512 pixels square. The spoiled blocks lie three quarters into the file, pieces below
    // the top.
    let (folder, path) = folder_with(|path| test_files::write_codes(path, 2000, 1500));
    test_files::damage_pixels(&path);
    let damaged = fs::read(&path).unwrap();
    let mut editing = start(&path);
    let error = failure(&mut editing, &set(Spot::Everywhere, &[1.0]));
    assert!(error.contains("sample.tif"), "{error}");
    assert!(!editing.can_undo());
    // Pixels that are whole can be changed, and saved: the copy holds the same damage, which is no reason to refuse.
    let top = [(0.0, 0.0), (50.0, 0.0), (50.0, 5.0)];
    edit(&mut editing, &set(placed(&top), &[1.0]));
    drop(editing.prepare_save(&mut go_on).unwrap());
    assert!(fs::read(&path).unwrap() == damaged);
    assert_eq!(names(folder.path()), ["sample.tif"]);
}

#[test]
fn overviews_in_a_folder_for_temporary_files_show_edits_and_are_not_saved() {
    let (folder, path) = folder_with(|path| write_wide(path, &["COMPRESS=DEFLATE"], 1));
    // A folder of that name keeps them from lying beside the file.
    let in_the_way = folder.path().join("sample.tif.ovr");
    fs::create_dir(&in_the_way).unwrap();
    let plain = Raster::open(&path).unwrap();
    let new = plain.build_overviews(true, &mut go_on).unwrap();
    let temporary = new.install().unwrap().expect("they cannot lie beside it");
    fs::remove_dir(&in_the_way).unwrap();
    let raster = Raster::open_with(&path, &temporary).unwrap();
    assert!(raster.info().bands[0].overviews > 0);

    let mut editing = Editing::new(&raster).unwrap();
    drop((plain, raster));
    edit(&mut editing, &set(placed(&ACROSS), &[250.0]));
    let middle = |raster: &Raster| {
        let whole = Window {
            x: 0,
            y: 0,
            width: 1301,
            height: 901,
        };
        raster.read(1, whole, 13, 9).unwrap()[4 * 13 + 7]
    };
    let view = editing.view().unwrap();
    assert_eq!(middle(&Raster::open_edited(&view).unwrap()), 250.0);
    drop(view);
    let expected = unsaved(&editing, 1);
    save(&mut editing);
    assert_eq!(names(folder.path()), ["sample.tif"]);
    assert_eq!(Raster::open(&path).unwrap().info().bands[0].overviews, 0);
    assert!(saved(&path, 1) == expected);
    // They were made of the old pixels, so the edits still lie over them.
    let view = editing.view().unwrap();
    assert_eq!(middle(&Raster::open_edited(&view).unwrap()), 250.0);
    assert!(!editing.has_unsaved());
    assert!(editing.undo());
    let view = editing.view().unwrap();
    assert_ne!(middle(&Raster::open_edited(&view).unwrap()), 250.0);
}

#[test]
fn what_lies_beside_a_file_stays_with_it() {
    let (folder, path) = folder_with(|path| {
        test_files::write_bytes(path, (300, 200, 1), (0.0, 0.0), 1.0, |x, y, _| {
            ((x + y) % 250) as u8
        });
    });
    let plain = folder.path().join("plain.tif");
    let options = ["PROFILE=BASELINE", "COMPRESS=DEFLATE"];
    test_files::write_as(&path, "GTiff", &options, &plain);
    fs::remove_file(plain.with_extension("tif.aux.xml")).ok();
    fs::write(
        folder.path().join("plain.tfw"),
        "10\n0\n0\n-10\n500005\n4982995\n",
    )
    .unwrap();
    let placement = Raster::open(&plain).unwrap().info().placement;
    assert_eq!(placement.as_ref().unwrap().west, 500_000.0);
    let mut editing = start(&plain);
    let square = SQUARE
        .iter()
        .map(|(x, y)| (500_000.0 + 10.0 * x, 4_983_000.0 - 10.0 * y))
        .collect();
    edit(&mut editing, &set(inside(square), &[251.0]));
    save(&mut editing);
    assert_eq!(Raster::open(&plain).unwrap().info().placement, placement);
    for (index, value) in saved(&plain, 1).into_iter().enumerate() {
        assert_eq!(value == 251.0, in_square(index, 300));
    }
}

#[test]
fn a_mask_that_another_program_has_changed_counts_as_a_change() {
    let (folder, path) = folder_with(|path| write_colours(path, "GTiff", &["TILED=YES"]));
    test_files::hide_left_half(&path, true);
    let mut editing = start(&path);
    edit(&mut editing, &set(placed(&SQUARE), &[9.0]));
    let mask = folder.path().join("sample.tif.msk");
    let mut bytes = fs::read(&mask).unwrap();
    bytes.push(0);
    fs::write(&mask, &bytes).unwrap();
    assert!(save_failure(&editing).contains("another program has changed the file"));
    assert!(fs::read(&mask).unwrap() == bytes);
}

#[test]
fn overviews_beside_a_file_are_not_taken_for_old_ones() {
    let (_folder, path) = folder_with(|path| write_colours(path, "GTiff", &["TILED=YES"]));
    test_files::build_overviews(&path, "AVERAGE", &[2], true);
    let mut editing = start(&path);
    let mut description = editing.description().clone();
    description.bands[0].unit = "m".into();
    // The file is written after its overviews, which stay as they are.
    editing.describe(description, false, &mut go_on).unwrap();
    save(&mut editing);
    let raster = Raster::open(&path).unwrap();
    assert!(raster.info().bands[0].overviews == 1 && !raster.has_old_overviews());
}

#[test]
fn a_file_can_have_a_name_that_means_something_else_in_xml() {
    let (folder, path) = heights();
    let named = folder.path().join("fish & chips; é &lt;.tif");
    fs::rename(&path, &named).unwrap();
    test_files::build_overviews(&named, "AVERAGE", &[2], false);
    let mut editing = start(&named);
    edit(&mut editing, &set(placed(&SQUARE), &[9.0]));
    let expected = unsaved(&editing, 1);
    assert_eq!(expected[40 * WIDTH + 50], 9.0);
    let view = editing.view().unwrap();
    let shown = Raster::open_edited(&view).unwrap();
    let whole = Window {
        x: 0,
        y: 0,
        width: WIDTH,
        height: HEIGHT,
    };
    // Half as large, which comes from the overview in the file but for the edit.
    let half = shown.read(1, whole, WIDTH / 2, HEIGHT / 2).unwrap();
    drop(shown);
    save(&mut editing);
    assert!(half == test_files::overview(&named, 1, 1));
    assert!(saved(&named, 1) == expected);
}

#[test]
fn a_mask_beside_a_file_hides_what_loses_its_data() {
    let (folder, path) = folder_with(|path| write_colours(path, "GTiff", &["TILED=YES"]));
    test_files::hide_left_half(&path, true);
    let files = ["sample.tif", "sample.tif.msk"];
    assert_eq!(names(folder.path()), files);
    let mut editing = start(&path);
    // From the hidden half into the other one, and a part of that is seen again.
    let across = [(500.0, 30.0), (700.0, 30.0), (700.0, 80.0), (500.0, 80.0)];
    edit(&mut editing, &set(placed(&across[..]), &[9.0]));
    let right = across.map(|(x, y)| (x + 100.0, y));
    assert_eq!(edit(&mut editing, &remove(placed(&right))).marking, None);
    save(&mut editing);
    assert_eq!(names(folder.path()), files);
    let is_in = |index: usize, from: usize, to: usize| {
        (from..to).contains(&(index % 1100)) && (30..80).contains(&(index / 1100))
    };
    for (index, seen) in test_files::visible(&path).into_iter().enumerate() {
        let expected = match index % 1100 >= 550 {
            true => !is_in(index, 600, 800),
            false => is_in(index, 500, 550),
        };
        assert_eq!(seen, expected, "{index}");
    }
    assert_eq!(saved(&path, 2)[40 * 1100 + 520], 9.0);
}

#[test]
fn what_other_programs_counted_is_forgotten_when_pixels_change() {
    let (folder, path) = heights();
    test_files::keep_statistics(&path);
    assert!(!test_files::kept_statistics(&path).is_empty());
    let about = folder.path().join("sample.tif.aux.xml");
    let histograms = "<PAMDataset><PAMRasterBand band=\"1\"><Description>kept</Description><Histograms><HistItem>\
        <HistMin>0</HistMin><HistMax>1</HistMax><BucketCount>2</BucketCount><IncludeOutOfRange>0</IncludeOutOfRange>\
        <Approximate>0</Approximate><HistCounts>5|6</HistCounts></HistItem></Histograms></PAMRasterBand></PAMDataset>";
    fs::write(&about, histograms).unwrap();

    // Not when only the description does.
    let mut editing = start(&path);
    let mut description = editing.description().clone();
    description.metadata.push(("a".into(), "b".into()));
    editing.describe(description, false, &mut go_on).unwrap();
    save(&mut editing);
    assert!(!test_files::kept_statistics(&path).is_empty());
    assert!(fs::read_to_string(&about).unwrap().contains("5|6"));

    edit(&mut editing, &set(placed(&SQUARE), &[1.0]));
    save(&mut editing);
    assert!(test_files::kept_statistics(&path).is_empty());
    let left = fs::read_to_string(&about).unwrap();
    assert!(!left.contains("5|6") && left.contains("kept"), "{left}");
}

#[test]
fn the_old_file_is_kept_when_that_is_asked_for() {
    let (folder, path) = heights();
    test_files::build_overviews(&path, "AVERAGE", &[2], true);
    let original = fs::read(&path).unwrap();
    let overviews = fs::read(folder.path().join("sample.tif.ovr")).unwrap();
    let mut editing = start(&path);
    for (value, name) in [(1.0, "sample.old.tif"), (2.0, "sample.old-2.tif")] {
        let before = fs::read(&path).unwrap();
        edit(&mut editing, &set(placed(&SQUARE), &[value]));
        let copy = editing.prepare_save(&mut go_on).unwrap();
        let old = editing.finish_save(copy, true).unwrap().unwrap();
        assert_eq!(old, folder.path().join(name));
        assert!(fs::read(&old).unwrap() == before && fs::read(&path).unwrap() != before);
    }
    let old = folder.path().join("sample.old.tif");
    assert!(fs::read(&old).unwrap() == original);
    assert!(fs::read(folder.path().join("sample.old.tif.ovr")).unwrap() == overviews);
    assert_eq!(saved(&old, 1)[0], f64::from(value(0, 0)));
}

#[test]
fn a_file_that_is_protected_against_writing_is_not_replaced() {
    let (_folder, path) = heights();
    let mut editing = start(&path);
    edit(&mut editing, &set(placed(&SQUARE), &[1.0]));
    let original = fs::metadata(&path).unwrap().permissions();
    let mut protected = original.clone();
    protected.set_readonly(true);
    fs::set_permissions(&path, protected).unwrap();
    let error = save_failure(&editing);
    fs::set_permissions(&path, original).unwrap();
    assert!(error.contains("protected against writing"), "{error}");
    save(&mut editing);
}

#[test]
fn files_beside_a_raster_that_are_protected_against_writing_are_not_replaced() {
    let (folder, path) = heights();
    test_files::build_overviews(&path, "AVERAGE", &[2], true);
    let mut editing = start(&path);
    edit(&mut editing, &set(placed(&SQUARE), &[1.0]));
    let overviews = folder.path().join("sample.tif.ovr");
    protect(&overviews, true);
    let error = save_failure(&editing);
    protect(&overviews, false);
    assert!(
        error.contains("sample.tif.ovr, which belongs to it, is protected"),
        "{error}"
    );
    assert_eq!(names(folder.path()), ["sample.tif", "sample.tif.ovr"]);
    save(&mut editing);
}

#[test]
fn a_file_that_is_protected_against_writing_can_be_saved_under_another_name() {
    let (folder, path) = folder_with(|path| write_colours(path, "GTiff", &["TILED=YES"]));
    protect(&path, true);
    let mut editing = start(&path);
    edit(&mut editing, &set(placed(&SQUARE), &[1.0]));
    let expected = unsaved(&editing, 1);
    let result = folder.path().join("new.tif");
    let outcome = editing.save_as(&result, false, &mut go_on);
    protect(&path, false);
    outcome.unwrap();
    assert!(saved(&result, 1) == expected);
    assert!(!fs::metadata(&result).unwrap().permissions().readonly());
}

#[test]
fn what_other_programs_measure_while_a_file_is_edited_does_not_stop_saving() {
    let (folder, path) = folder_with(|path| write_colours(path, "GTiff", &["TILED=YES"]));
    let mut editing = start(&path);
    edit(&mut editing, &set(placed(&SQUARE), &[1.0]));
    let measured = "<PAMDataset><PAMRasterBand band=\"1\"><Metadata><MDI key=\"STATISTICS_MAXIMUM\">9</MDI></Metadata>\
        </PAMRasterBand></PAMDataset>";
    let about = folder.path().join("sample.tif.aux.xml");
    fs::write(&about, measured).unwrap();
    assert!(!editing.has_changed_outside());
    let expected = unsaved(&editing, 1);
    let result = folder.path().join("new.tif");
    editing.save_as(&result, false, &mut go_on).unwrap();
    save(&mut editing);
    for file in [&path, &result] {
        assert!(saved(file, 1) == expected);
        assert!(test_files::kept_statistics(file).is_empty());
    }
}

#[test]
fn a_file_whose_bands_mark_missing_pixels_differently_is_not_edited() {
    let (folder, path) = folder_with(|path| {
        test_files::write_bytes(path, (20, 10, 3), (0.0, 0.0), 1.0, |x, y, _| (x + y) as u8);
    });
    let about = folder.path().join("sample.tif.aux.xml");
    let mark = |last: f64| {
        let band = |(index, value)| {
            format!(
                "<PAMRasterBand band=\"{index}\"><NoDataValue>{value}</NoDataValue></PAMRasterBand>"
            )
        };
        let bands = [(1, 5.0), (3, last)].map(band).concat();
        fs::write(&about, format!("<PAMDataset>{bands}</PAMDataset>")).unwrap();
        Editing::new(&Raster::open(&path).unwrap())
    };
    let error = mark(7.0).err().unwrap().to_string();
    assert!(error.contains("different values, 5 and 7"), "{error}");
    assert!(mark(5.0).is_ok());
}

#[cfg(unix)]
#[test]
fn a_link_to_a_file_with_others_beside_it_is_not_replaced() {
    let (folder, path) = heights();
    let link = folder.path().join("link.tif");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let mut editing = start(&link);
    edit(&mut editing, &set(placed(&SQUARE), &[1.0]));
    test_files::build_overviews(&path, "AVERAGE", &[2], true);
    let error = save_failure(&editing);
    assert!(error.contains("sample.tif.ovr beside it"), "{error}");
    fs::remove_file(folder.path().join("sample.tif.ovr")).unwrap();
    save(&mut editing);
    assert_eq!(saved(&path, 1)[40 * WIDTH + 50], 1.0);
}

fn protect(file: &Path, is_protected: bool) {
    let mut permissions = fs::metadata(file).unwrap().permissions();
    permissions.set_readonly(is_protected);
    fs::set_permissions(file, permissions).unwrap();
}

#[test]
fn the_other_images_in_a_file_stay() {
    let (folder, path) = folder_with(|path| write_colours(path, "GTiff", &["TILED=YES"]));
    let other = folder.path().join("other.tif");
    test_files::write_numbers(&other, (3, 2), &[42_i16; 6]);
    test_files::append(&path, &other);
    assert_eq!(test_files::images(&path), (2, 42.0));
    let mut editing = start(&path);
    edit(&mut editing, &set(placed(&SQUARE), &[1.0]));
    let expected = unsaved(&editing, 3);
    save(&mut editing);
    assert_eq!(test_files::images(&path), (2, 42.0));
    assert!(saved(&path, 3) == expected);
}

#[test]
fn numbers_with_fewer_bits_keep_their_limits() {
    let (_folder, path) = folder_with(|path| {
        let plain = path.with_extension("plain");
        test_files::write_numbers(&plain, (20, 10), &[7_u16; 200]);
        test_files::write_as(&plain, "GTiff", &["NBITS=12", "COMPRESS=DEFLATE"], path);
        fs::remove_file(plain).unwrap();
    });
    let mut editing = start(&path);
    let pixel = Spot::Pixel { column: 2, row: 1 };
    let error = failure(&mut editing, &set(pixel.clone(), &[4096.0]));
    assert!(error.contains("cannot hold"), "{error}");
    edit(&mut editing, &set(pixel, &[4095.0]));
    let marking = edit(&mut editing, &remove(Spot::Pixel { column: 3, row: 1 })).marking;
    // 4095 is in use now, and nothing above it fits.
    assert_eq!(marking, Some(NewMarking::Nodata(0.0)));
    save(&mut editing);
    assert_eq!(saved(&path, 1)[20..25], [7.0, 7.0, 4095.0, 0.0, 7.0]);
}

#[test]
fn every_kind_of_number_is_saved_as_it_was_edited() {
    fn check<T: gdal::raster::GdalType + Copy>(start_value: T, new: f64) {
        let (_folder, path) = folder_with(|path| {
            test_files::write_numbers(path, (20, 10), &[start_value; 200]);
        });
        let mut editing = start(&path);
        edit(
            &mut editing,
            &set(Spot::Pixel { column: 2, row: 1 }, &[new]),
        );
        save(&mut editing);
        let pixels = saved(&path, 1);
        assert_eq!(pixels[22], new);
        assert_eq!(pixels.iter().filter(|value| **value == new).count(), 1);
    }
    check(1_u8, 255.0);
    check(1_i8, -128.0);
    check(1_u16, 65_535.0);
    check(1_i16, -32_768.0);
    check(1_u32, 4_294_967_295.0);
    check(1_i32, -2_147_483_648.0);
    check(1_f32, -0.25);
    check(1_f64, 1e300);
}

#[cfg(windows)]
#[test]
fn a_file_that_another_program_holds_open_stays_and_so_do_the_edits() {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READING: u32 = 1;
    let (folder, path) = heights();
    test_files::build_overviews(&path, "AVERAGE", &[2], true);
    let files = names(folder.path());
    let original = fs::read(&path).unwrap();
    let mut editing = start(&path);
    edit(&mut editing, &set(placed(&SQUARE), &[1.0]));
    for held in &files {
        let mut options = fs::File::options();
        let held = (options.read(true).share_mode(SHARE_READING))
            .open(folder.path().join(held))
            .unwrap();
        for keep_old in [false, true] {
            let copy = editing.prepare_save(&mut go_on).unwrap();
            assert!(editing.finish_save(copy, keep_old).is_err());
            assert_eq!(names(folder.path()), files);
            assert!(fs::read(&path).unwrap() == original);
            assert!(editing.has_unsaved() && editing.can_undo());
        }
        drop(held);
    }
    save(&mut editing);
    assert_eq!(saved(&path, 1)[40 * WIDTH + 50], 1.0);
}

#[test]
fn a_raster_that_names_another_one_as_its_overviews_never_changes_that_one() {
    let (folder, path) = heights();
    let (width, height) = (WIDTH / 2, HEIGHT / 2);
    let other = folder.path().join("other.tif");
    test_files::write_numbers(&other, (width, height), &vec![77_f32; width * height]);
    test_files::name_overviews(&path, &other);
    let before = fs::read(&other).unwrap();
    let mut editing = start(&path);
    edit(&mut editing, &set(Spot::Everywhere, &[5.0]));
    let new = folder.path().join("new.tif");
    editing.save_as(&new, false, &mut go_on).unwrap();
    save(&mut editing);
    assert_eq!((saved(&path, 1)[0], saved(&new, 1)[0]), (5.0, 5.0));
    assert!(
        fs::read(&other).unwrap() == before,
        "the other file has changed"
    );
}
