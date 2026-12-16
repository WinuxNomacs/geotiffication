//! Making one file from several, and filling the gaps in one.

use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use geotiffy_core::{
    Area, Compression, ConvertOptions, Crs, Cut, FillGaps, Joining, Layout, Numbers, Raster,
    Resampling, Shape, Window, convert, join, preview_joined,
};
use tempfile::TempDir;
use test_files::{HEIGHT, Hiding, NODATA, WIDTH, hill};

const CORNER: (f64, f64) = (500_000.0, 4_983_000.0);

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn folder() -> (TempDir, impl Fn(&str) -> PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_owned();
    (folder, move |name: &str| path.join(name))
}

fn open(files: &[PathBuf]) -> Vec<Raster> {
    (files.iter())
        .map(|file| Raster::open(file).unwrap())
        .collect()
}

/// Joins, and checks that the result is as large as was foretold.
fn joined(files: &[PathBuf], joining: Joining, options: &ConvertOptions) -> (TempDir, Raster) {
    let folder = tempfile::tempdir().unwrap();
    let result = folder.path().join("result.tif");
    let sources = open(files);
    let outlook = preview_joined(&sources, joining, options).unwrap();
    join(&sources, joining, &result, options, &mut go_on).unwrap();
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    let result = Raster::open(&result).unwrap();
    let info = result.info();
    assert_eq!(
        (outlook.width, outlook.height, outlook.bands),
        (info.width, info.height, info.bands.len())
    );
    (folder, result)
}

/// Why joining fails. It leaves nothing behind.
fn refusal(files: &[PathBuf], joining: Joining, options: &ConvertOptions) -> String {
    let folder = tempfile::tempdir().unwrap();
    let result = folder.path().join("result.tif");
    let error = join(&open(files), joining, &result, options, &mut go_on).unwrap_err();
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    error.to_string()
}

fn pixels(raster: &Raster, band: usize) -> Vec<f64> {
    let (width, height) = (raster.info().width, raster.info().height);
    let everything = Window {
        x: 0,
        y: 0,
        width,
        height,
    };
    raster.read(band, everything, width, height).unwrap()
}

fn shown(raster: &Raster) -> Vec<bool> {
    test_files::visible(&raster.info().path)
}

fn byte(x: usize, y: usize, band: usize) -> u8 {
    (x * 7 + y * 13 + band * 50) as u8 % 200 + 1
}

/// Writes part of one large picture, whose top left corner lies at this pixel of it.
fn write_tile(path: &Path, at: (usize, usize), size: (usize, usize), bands: usize) {
    let corner = (CORNER.0 + at.0 as f64 * 2.0, CORNER.1 - at.1 as f64 * 2.0);
    let size = (size.0, size.1, bands);
    test_files::write_bytes(path, size, corner, 2.0, |x, y, band| {
        byte(at.0 + x, at.1 + y, band)
    });
}

#[test]
fn tiles_become_the_picture_they_were_cut_from() {
    let (_folder, at) = folder();
    let files = ["a.tif", "b.tif", "c.tif", "d.tif"].map(&at);
    // Two of them share some columns.
    write_tile(&files[0], (70, 40), (50, 60), 3);
    write_tile(&files[1], (0, 0), (80, 40), 3);
    write_tile(&files[2], (80, 0), (40, 40), 3);
    write_tile(&files[3], (0, 40), (75, 60), 3);
    for layout in [Layout::Tiles, Layout::CloudOptimized] {
        let options = ConvertOptions {
            layout,
            ..Default::default()
        };
        let (_result_folder, result) = joined(&files, Joining::OnTop, &options);
        let info = result.info();
        assert_eq!((info.width, info.height), (120, 100));
        // They leave no gap, so nothing has to mark one.
        assert!(!info.has_mask && info.bands.iter().all(|band| band.nodata.is_none()));
        let place = info.placement.unwrap();
        assert_eq!((place.west, place.north), CORNER);
        assert_eq!(info.crs.as_ref().unwrap().epsg, Some(32631));
        for band in 1..=3 {
            for (index, value) in pixels(&result, band).into_iter().enumerate() {
                let expected = byte(index % 120, index / 120, band);
                assert_eq!(value, f64::from(expected), "{band} {index}");
            }
        }
    }
}

#[test]
fn what_no_file_covers_is_hidden_by_a_mask() {
    let (_folder, at) = folder();
    let files = ["a.tif", "b.tif"].map(&at);
    write_tile(&files[0], (0, 0), (30, 20), 3);
    write_tile(&files[1], (35, 10), (30, 20), 3);
    let (_result_folder, result) = joined(&files, Joining::OnTop, &Default::default());
    assert!(result.info().has_mask);
    assert_eq!((result.info().width, result.info().height), (65, 30));
    for (index, shown) in shown(&result).into_iter().enumerate() {
        let (x, y) = (index % 65, index / 65);
        assert_eq!(shown, x < 30 && y < 20 || x >= 35 && y >= 10, "{x}, {y}");
    }
}

/// Each file names another value for pixels without data, and holds that of the other as real data.
#[test]
fn a_later_file_lies_over_an_earlier_one_and_shows_it_through_its_gaps() {
    let (_folder, at) = folder();
    let files = ["below.tif", "above.tif"].map(&at);
    let write = |path: &Path, nodata: u8, others: u8| {
        test_files::write_bytes(path, (4, 1, 1), CORNER, 10.0, |x, _, _| match x {
            0 | 1 => nodata,
            2 => others,
            _ => nodata + 100,
        });
        test_files::set_nodata(path, f64::from(nodata));
    };
    // Below: -, -, 7, 100. Above: -, -, 0, 107. Neither of the two values can mark missing pixels of both.
    write(&files[0], 0, 7);
    write(&files[1], 7, 0);
    let (_result_folder, result) = joined(&files, Joining::OnTop, &Default::default());
    assert_eq!(shown(&result), [false, false, true, true]);
    assert_eq!(pixels(&result, 1)[2..], [0.0, 107.0]);

    let turned = [files[1].clone(), files[0].clone()];
    let (_result_folder, result) = joined(&turned, Joining::OnTop, &Default::default());
    assert_eq!(shown(&result), [false, false, true, true]);
    assert_eq!(pixels(&result, 1)[2..], [7.0, 100.0]);
}

#[test]
fn a_pixel_is_replaced_in_all_bands_or_in_none() {
    let (_folder, at) = folder();
    let files = ["below.tif", "above.tif"].map(&at);
    test_files::write_bytes(&files[0], (2, 1, 2), CORNER, 10.0, |_, _, band| band as u8);
    // Its first pixel holds data in the first band only, its second in none.
    test_files::write_bytes(&files[1], (2, 1, 2), CORNER, 10.0, |x, _, band| {
        if x == 0 && band == 1 { 9 } else { 0 }
    });
    test_files::set_nodata(&files[0], 0.0);
    test_files::set_nodata(&files[1], 0.0);
    let (_result_folder, result) = joined(&files, Joining::OnTop, &Default::default());
    assert_eq!(pixels(&result, 1), [9.0, 1.0]);
    assert_eq!(pixels(&result, 2), [0.0, 2.0]);

    // Beside them, 0 is a real value. So another one marks the pixel that misses a value in one band only.
    let beside = (CORNER.0 + 20.0, CORNER.1);
    for (third, marks) in [(5, Some(255.0)), (255, None)] {
        let write = |_: usize, _: usize, band: usize| if band == 1 { 0 } else { third };
        let (free, all) = (at("free.tif"), [files[1].clone(), at("free.tif")]);
        test_files::write_bytes(&free, (1, 1, 2), beside, 10.0, write);
        let (_result_folder, result) = joined(&all, Joining::OnTop, &Default::default());
        assert_eq!(result.info().bands[1].nodata, marks);
        assert_eq!(result.info().has_mask, marks.is_none());
        assert_eq!(shown(&result)[..], [true, false, true]);
        assert_eq!(pixels(&result, 1)[2], 0.0);
        assert_eq!(pixels(&result, 2)[0], marks.unwrap_or(0.0));
        assert_eq!(pixels(&result, 2)[2], f64::from(third));
    }
}

#[test]
fn only_what_all_files_say_is_said_of_the_result() {
    let (_folder, at) = folder();
    let files = ["a.tif", "b.tif"].map(&at);
    for (file, day) in files.iter().zip(["1", "2"]) {
        write_tile(file, (0, 0), (20, 20), 1);
        test_files::describe(file, &[("CAMERA", "A"), ("DAY", day)]);
    }
    let (_result_folder, result) = joined(&files, Joining::OnTop, &Default::default());
    let said = |key| test_files::description(&result.info().path, key);
    assert_eq!(said("CAMERA").as_deref(), Some("A"));
    assert_eq!(said("DAY"), None);
}

#[test]
fn files_on_other_grids_and_in_other_systems_are_converted_as_gdalwarp_does() {
    let (_folder, at) = folder();
    let files = ["utm.tif", "other_zone.tif", "coarse.tif"].map(&at);
    test_files::write_hills(&files[0], 32631, (500_000.0, 4_983_000.0), (10.0, -10.0));
    // The same place in the next zone.
    test_files::write_hills(&files[1], 32632, (28_000.0, 4_999_000.0), (10.0, -10.0));
    test_files::write_hills(&files[2], 32631, (501_003.0, 4_984_007.0), (17.0, -17.0));
    let (_result_folder, result) = joined(&files, Joining::OnTop, &Default::default());
    let info = result.info();
    let place = info.placement.unwrap();
    // The grid is that of the first file, which has the smallest pixels.
    assert_eq!((place.pixel_width, place.pixel_height), (10.0, 10.0));
    assert_eq!((place.west - 500_000.0) % 10.0, 0.0);

    let area = [place.west, place.south, place.east, place.north].map(|it| it.to_string());
    let mut options = vec!["-te"];
    options.extend(area.iter().map(String::as_str));
    options.extend(["-tr", "10", "10", "-t_srs", "EPSG:32631"]);
    options.extend(["-r", "bilinear", "-ovr", "NONE", "-et", "0"]);
    let paths: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    let reference = test_files::gdalwarp_all(&paths, &options);
    assert_eq!(reference.size, (info.width, info.height));
    let found = pixels(&result, 1);
    let (mut differing, mut missing) = (0, 0);
    for (&found, &expected) in found.iter().zip(&reference.bands[0]) {
        missing += usize::from(expected == NODATA);
        // Here places are found in a quicker way that is up to an eighth of a pixel off.
        let is_same = (found == NODATA) == (expected == NODATA) && (found - expected).abs() < 1.5;
        differing += usize::from(!is_same);
    }
    assert!(missing > 1000, "{missing}");
    // Only along edges, where one of the two finds a pixel just inside.
    assert!(differing < 60, "{differing} of {}", found.len());
}

#[test]
fn a_merge_can_also_change_the_grid_the_area_and_the_numbers() {
    let (_folder, at) = folder();
    let files = ["a.tif", "b.tif"].map(&at);
    write_tile(&files[0], (0, 0), (40, 40), 1);
    write_tile(&files[1], (40, 0), (40, 40), 1);
    let options = ConvertOptions {
        cut: Some(Cut {
            shape: Shape::Area(Area {
                west: CORNER.0 + 40.0,
                south: CORNER.1 - 40.0,
                east: CORNER.0 + 120.0,
                north: CORNER.1,
            }),
            crs: None,
        }),
        pixel_size: Some(4.0),
        resampling: Some(Resampling::Average),
        numbers: Some(Numbers::Float32),
        ..Default::default()
    };
    let (_result_folder, result) = joined(&files, Joining::OnTop, &options);
    let info = result.info();
    assert_eq!((info.width, info.height), (20, 10));
    assert_eq!(info.bands[0].data_type, "Float32");
    for (index, value) in pixels(&result, 1).into_iter().enumerate() {
        let (x, y) = (20 + index % 20 * 2, index / 20 * 2);
        let four = [(0, 0), (1, 0), (0, 1), (1, 1)];
        let sum: f64 = (four.iter())
            .map(|(right, down)| f64::from(byte(x + right, y + down, 1)))
            .sum();
        assert!((value - sum / 4.0).abs() < 1e-3, "{index}: {value}");
    }
}

#[test]
fn opacity_bands_and_masks_decide_what_is_seen_below() {
    let (_folder, at) = folder();
    let files = ["opacity.tif", "mask.tif"].map(&at);
    test_files::write_half_hidden(&files[0], Hiding::Opacity);
    test_files::write_half_hidden(&files[1], Hiding::Mask);
    files
        .iter()
        .for_each(|file| test_files::give_position(file));
    for (order, has_band) in [([0, 1], true), ([1, 0], false)] {
        let sources = order.map(|index| files[index].clone());
        let (_result_folder, result) = joined(&sources, Joining::OnTop, &Default::default());
        // The first file says whether a band or a mask holds it.
        assert_eq!(result.info().opacity_band.is_some(), has_band);
        assert_eq!(result.info().has_mask, !has_band);
        let shown = shown(&result);
        assert!(
            shown
                .iter()
                .enumerate()
                .all(|(index, shown)| { *shown == (index % WIDTH >= WIDTH / 2) })
        );
        let values = pixels(&result, 1);
        assert_eq!((values[WIDTH / 2], values[WIDTH - 1]), (100.0, 200.0));
        if has_band {
            // The last column is half see-through in the first file, and the second hides it.
            assert_eq!(pixels(&result, 2)[WIDTH - 1], 65_535.0);
        }
    }
}

/// In the first file 0 says that there is no data, and in the second it is one of the classes.
#[test]
fn a_value_stays_though_it_marks_missing_pixels_in_another_file() {
    let (_folder, at) = folder();
    let files = ["first.tif", "second.tif"].map(&at);
    let class = |x: usize, y: usize| ((x + y) % 4) as u8;
    let size = (20, 20, 1);
    test_files::write_bytes(&files[0], size, CORNER, 2.0, |x, y, _| class(x, y));
    test_files::set_nodata(&files[0], 0.0);
    let beside = (CORNER.0 + 60.0, CORNER.1);
    test_files::write_bytes(&files[1], size, beside, 2.0, |x, y, _| class(x, y));
    let is_there = |x: usize, y: usize| x < 20 && class(x, y) > 0 || x >= 30;
    for layout in [Layout::Tiles, Layout::CloudOptimized] {
        let options = ConvertOptions {
            layout,
            ..Default::default()
        };
        let (_result_folder, result) = joined(&files, Joining::OnTop, &options);
        assert!(result.info().has_mask && result.info().bands[0].nodata.is_none());
        let (values, shown) = (pixels(&result, 1), shown(&result));
        for (index, (value, shown)) in values.into_iter().zip(shown).enumerate() {
            let (x, y) = (index % 50, index / 50);
            assert_eq!(shown, is_there(x, y), "{x}, {y}");
            if shown {
                let x = if x < 20 { x } else { x - 30 };
                assert_eq!(value, f64::from(class(x, y)), "{x}, {y}");
            }
        }
    }
    let fractions = ConvertOptions {
        numbers: Some(Numbers::Float32),
        ..Default::default()
    };
    let (_result_folder, result) = joined(&files, Joining::OnTop, &fractions);
    assert!(result.info().bands[0].nodata.unwrap().is_nan());
    assert_eq!(pixels(&result, 1)[30], 0.0);

    // Each band of a stack can miss other pixels, so a number has to mark them: one that is free.
    let stack = |highest: u8, options: &ConvertOptions| {
        test_files::write_bytes(&files[1], size, CORNER, 2.0, |x, y, _| match class(x, y) {
            3 => highest,
            class => class,
        });
        joined(&files, Joining::AsBands, options)
    };
    let (_result_folder, result) = stack(3, &Default::default());
    assert_eq!(result.info().bands[1].nodata, Some(255.0));
    assert_eq!(pixels(&result, 1)[..4], [255.0, 1.0, 2.0, 3.0]);
    assert_eq!(pixels(&result, 2)[..4], [0.0, 1.0, 2.0, 3.0]);
    let larger = ConvertOptions {
        numbers: Some(Numbers::Int16),
        ..Default::default()
    };
    let (_result_folder, result) = stack(255, &larger);
    assert_eq!(result.info().bands[1].nodata, Some(-32_768.0));
    assert_eq!(pixels(&result, 2)[..4], [0.0, 1.0, 2.0, 255.0]);
    let error = refusal(&files, Joining::AsBands, &Default::default());
    assert!(error.contains("holds more values"), "{error}");
    // The highest is in use here, and the lowest is free.
    test_files::write_bytes(&files[0], size, CORNER, 2.0, |x, y, _| class(x, y) + 1);
    test_files::set_nodata(&files[0], 1.0);
    test_files::write_bytes(&files[1], size, CORNER, 2.0, |x, y, _| {
        [1, 2, 3, 255][usize::from(class(x, y))]
    });
    let (_result_folder, result) = joined(&files, Joining::AsBands, &Default::default());
    assert_eq!(result.info().bands[1].nodata, Some(0.0));
    assert_eq!(pixels(&result, 1)[..4], [0.0, 2.0, 3.0, 4.0]);
    assert_eq!(pixels(&result, 2)[..4], [1.0, 2.0, 3.0, 255.0]);
}

#[test]
fn files_that_do_not_fit_together_are_named() {
    let (_folder, at) = folder();
    let first = at("first.tif");
    let other = at("other.tif");
    write_tile(&first, (0, 0), (20, 20), 1);
    let refused = |joining, options: &ConvertOptions, reason: &str| {
        let error = refusal(&[first.clone(), other.clone()], joining, options);
        assert!(error.contains(reason), "{error}");
        assert!(error.contains("other.tif"), "{error}");
    };
    let plain = ConvertOptions::default();

    write_tile(&other, (0, 0), (20, 20), 3);
    refused(Joining::OnTop, &plain, "3 bands");
    test_files::write(&other, "DEFLATE");
    refused(Joining::OnTop, &plain, "Float32");
    refused(Joining::AsBands, &plain, "Float32");
    test_files::write_classes(&other);
    refused(Joining::OnTop, &plain, "colours");
    write_tile(&other, (0, 0), (20, 20), 1);
    test_files::describe_band(&other);
    refused(Joining::OnTop, &plain, "scale");
    test_files::write_complex(&other);
    let numbers = ConvertOptions {
        numbers: Some(Numbers::Float32),
        ..Default::default()
    };
    refused(Joining::AsBands, &numbers, "complex");
    // No position and no coordinate system.
    test_files::write_pixel(&other, 1, 5_u8);
    refused(Joining::OnTop, &plain, "no coordinate system");

    let error = refusal(std::slice::from_ref(&first), Joining::OnTop, &plain);
    assert!(error.contains("two files"), "{error}");
    let unplaced = [other.clone(), other.clone()];
    let error = refusal(&unplaced, Joining::OnTop, &plain);
    assert!(error.contains("do not say where they lie"), "{error}");
}

#[test]
fn other_kinds_of_number_are_merged_when_the_result_has_a_kind_of_its_own() {
    let (_folder, at) = folder();
    let files = ["bytes.tif", "heights.tif"].map(&at);
    test_files::write_bytes(&files[0], (310, 10, 1), CORNER, 10.0, |_, _, _| 9);
    test_files::write(&files[1], "DEFLATE");
    let options = ConvertOptions {
        numbers: Some(Numbers::Float64),
        ..Default::default()
    };
    let (_result_folder, result) = joined(&files, Joining::OnTop, &options);
    let values = pixels(&result, 1);
    assert_eq!(values[299], f64::from(test_files::value(299, 0)));
    assert_eq!(values[300], 9.0);
    assert_eq!(values[310 * 10 + 300], NODATA);
}

#[test]
fn no_source_is_ever_replaced() {
    let (_folder, at) = folder();
    let files = ["a.tif", "b.tif"].map(&at);
    write_tile(&files[0], (0, 0), (20, 20), 1);
    write_tile(&files[1], (20, 0), (20, 20), 1);
    let before = files.each_ref().map(|file| fs::read(file).unwrap());
    let options = ConvertOptions {
        overwrite: true,
        ..Default::default()
    };
    for (file, before) in files.iter().zip(&before) {
        let error = join(&open(&files), Joining::OnTop, file, &options, &mut go_on).unwrap_err();
        assert!(error.to_string().contains("the file being read"), "{error}");
        assert_eq!(&fs::read(file).unwrap(), before);
    }
}

#[test]
fn a_damaged_source_is_named_and_there_is_no_result() {
    let (_folder, at) = folder();
    let files = ["good.tif", "bad.tif"].map(&at);
    test_files::write(&files[0], "DEFLATE");
    test_files::write(&files[1], "DEFLATE");
    test_files::damage_pixels(&files[1]);
    for joining in [Joining::OnTop, Joining::AsBands] {
        let error = refusal(&files, joining, &Default::default());
        assert!(error.contains(files[1].to_str().unwrap()), "{error}");
        assert!(!error.contains("good.tif"), "{error}");
    }
}

#[test]
fn stacked_files_become_bands_with_their_names_and_the_finest_pixels() {
    let (_folder, at) = folder();
    let files = ["B02.tif", "B08.tif", "B11.tif"].map(&at);
    write_tile(&files[0], (0, 0), (40, 30), 1);
    write_tile(&files[1], (0, 0), (40, 30), 2);
    // Pixels twice as wide over the same area.
    test_files::write_bytes(&files[2], (20, 15, 1), CORNER, 4.0, |x, _, _| x as u8 * 10);
    let options = ConvertOptions {
        resampling: Some(Resampling::Nearest),
        ..Default::default()
    };
    let (_result_folder, result) = joined(&files, Joining::AsBands, &options);
    let info = result.info();
    assert_eq!((info.width, info.height), (40, 30));
    let names: Vec<_> = info
        .bands
        .iter()
        .map(|it| it.name.clone().unwrap())
        .collect();
    assert_eq!(names, ["B02", "B08 1", "B08 2", "B11"]);
    for (number, expected) in [(1, 1), (2, 1), (3, 2)] {
        for (index, value) in pixels(&result, number).into_iter().enumerate() {
            assert_eq!(value, f64::from(byte(index % 40, index / 40, expected)));
        }
    }
    for (index, value) in pixels(&result, 4).into_iter().enumerate() {
        assert_eq!(value, (index % 40 / 2 * 10) as f64, "{index}");
    }

    // Also when the first file has the larger ones.
    let turned = [files[2].clone(), files[0].clone()];
    let (_result_folder, result) = joined(&turned, Joining::AsBands, &options);
    assert_eq!((result.info().width, result.info().height), (40, 30));

    let picked = ConvertOptions {
        bands: vec![4, 1],
        ..options
    };
    let (_result_folder, result) = joined(&files, Joining::AsBands, &picked);
    let names: Vec<_> = (result.info().bands.iter())
        .map(|band| band.name.clone().unwrap())
        .collect();
    assert_eq!(names, ["B11", "B02"]);
    assert_eq!(pixels(&result, 2)[0], f64::from(byte(0, 0, 1)));
}

#[test]
fn a_band_without_data_where_others_have_some_says_so() {
    let (_folder, at) = folder();
    let files = ["a.tif", "b.tif"].map(&at);
    write_tile(&files[0], (0, 0), (20, 10), 1);
    write_tile(&files[1], (10, 0), (20, 10), 1);
    let (_result_folder, result) = joined(&files, Joining::AsBands, &Default::default());
    let info = result.info();
    assert_eq!(info.width, 30);
    assert!(!info.has_mask);
    for band in 1..=2 {
        assert_eq!(info.bands[band - 1].nodata, Some(255.0));
        let columns = if band == 1 { 0..20 } else { 10..30 };
        for (index, value) in pixels(&result, band).into_iter().enumerate() {
            assert_eq!(value != 255.0, columns.contains(&(index % 30)), "{index}");
        }
    }
}

#[test]
fn files_without_a_position_can_be_stacked_when_they_have_the_same_size() {
    let (_folder, at) = folder();
    let files = ["a.tif", "b.tif", "small.tif"].map(&at);
    test_files::write_satellite(&files[0]);
    test_files::write_satellite(&files[1]);
    let (_result_folder, result) = joined(&files[..2], Joining::AsBands, &Default::default());
    assert_eq!(result.info().bands.len(), 8);
    assert_eq!(result.info().placement, None);
    assert_eq!(pixels(&result, 7)[5], 3005.0);
    test_files::write_pixel(&files[2], 1, 5_u16);
    let sources = [files[0].clone(), files[2].clone()];
    let error = refusal(&sources, Joining::AsBands, &Default::default());
    assert!(error.contains("the same size"), "{error}");
}

fn fill(source: &Path, reach: usize) -> Result<(TempDir, Raster), String> {
    fill_smoothly(source, reach, None)
}

fn fill_smoothly(
    source: &Path,
    distance: usize,
    smoothing: Option<usize>,
) -> Result<(TempDir, Raster), String> {
    let folder = tempfile::tempdir().unwrap();
    let result = folder.path().join("filled.tif");
    let options = ConvertOptions {
        fill_gaps: Some(FillGaps {
            distance,
            smoothing,
        }),
        ..Default::default()
    };
    let source = Raster::open(source).unwrap();
    convert(&source, &result, &options, &mut go_on).map_err(|error| error.to_string())?;
    let result = Raster::open(&result).unwrap();
    Ok((folder, result))
}

#[test]
fn gaps_are_filled_as_gdal_does_and_other_pixels_stay() {
    let (_folder, at) = folder();
    let path = at("hills.tif");
    test_files::write_hills(&path, 32631, CORNER, (10.0, -10.0));
    let is_hole = |x: usize, y: usize| {
        // One in the middle, one at the edge, one too large to be filled, and single pixels.
        (40..55).contains(&x) && (30..70).contains(&y)
            || x < 10 && (100..120).contains(&y)
            || x >= 200 && y >= 100
            || (x * 31 + y * 17).is_multiple_of(97)
    };
    let holes: Vec<_> = (0..WIDTH * HEIGHT)
        .map(|index| (index % WIDTH, index / WIDTH))
        .filter(|&(x, y)| is_hole(x, y))
        .collect();
    test_files::make_holes(&path, &holes);
    for reach in [1, 12, 30] {
        let (_result_folder, result) = fill(&path, reach).unwrap();
        let found = pixels(&result, 1);
        let reference = test_files::gdal_fill(&path, reach as f64);
        let mut filled = 0;
        for (index, (&found, &expected)) in found.iter().zip(&reference).enumerate() {
            let (x, y) = (index % WIDTH, index / WIDTH);
            assert!(
                (found - expected).abs() < 1e-3,
                "{x}, {y}: {found} {expected}"
            );
            if is_hole(x, y) {
                filled += usize::from(found != NODATA);
            } else {
                assert_eq!(found, f64::from(hill(x, y)), "{x}, {y}");
            }
        }
        assert!(filled > 0 && filled < holes.len(), "{reach}: {filled}");
    }
}

/// The program works on 2048 columns and 4096 rows at a time here.
#[test]
fn a_gap_across_the_parts_of_a_large_file_has_no_seam() {
    let (_folder, at) = folder();
    let path = at("large.tif");
    let (width, height) = (2100, 4200);
    test_files::write_bytes(&path, (width, height, 1), CORNER, 1.0, |x, y, _| {
        let (near_x, near_y) = ((2030..2070).contains(&x), (4080..4110).contains(&y));
        let is_gap = near_x && near_y
            || near_x && (100..200).contains(&y)
            || near_y && (100..200).contains(&x);
        match is_gap {
            true => 0,
            // Other values on each side of the borders, and enough of them that they are not taken for classes.
            false => {
                let (right, below) = (u8::from(x >= 2048), u8::from(y >= 4096));
                20 + right * 60 + below * 90 + ((x * 7 + y * 3) % 50) as u8
            }
        }
    });
    test_files::set_nodata(&path, 0.0);
    let (_result_folder, result) = fill(&path, 100).unwrap();
    let found = pixels(&result, 1);
    let reference = test_files::gdal_fill(&path, 100.0);
    for (index, (found, expected)) in found.iter().zip(&reference).enumerate() {
        let (x, y) = (index % width, index / width);
        // GDAL rounds in another way.
        assert!(
            *found != 0.0 && (found - expected).abs() <= 1.0,
            "{x}, {y}: {found} {expected}"
        );
    }
}

#[test]
fn filled_pixels_of_masks_and_opacity_bands_are_seen() {
    let (_folder, at) = folder();
    let path = at("hidden.tif");
    for hiding in [Hiding::Opacity, Hiding::Mask] {
        test_files::write_half_hidden(&path, hiding);
        let (_result_folder, result) = fill(&path, 20).unwrap();
        let middle = WIDTH / 2;
        let values = pixels(&result, 1);
        for (index, shown) in shown(&result).into_iter().enumerate() {
            let x = index % WIDTH;
            assert_eq!(shown, x >= middle - 20, "{hiding:?} {x}");
            if shown && x <= middle {
                assert_eq!(values[index], 100.0, "{hiding:?} {x}");
            }
        }
    }
}

#[test]
fn classes_are_filled_with_one_of_them() {
    let (_folder, at) = folder();
    let path = at("codes.tif");
    test_files::write_bytes(&path, (100, 20, 1), CORNER, 10.0, |x, _, _| match x {
        0..48 => 10,
        48..53 => 77,
        _ => 30,
    });
    test_files::set_nodata(&path, 77.0);
    let (_result_folder, result) = fill(&path, 5).unwrap();
    // The one in the middle is as far from both.
    assert_eq!(pixels(&result, 1)[48..50], [10.0, 10.0]);
    assert_eq!(pixels(&result, 1)[51..53], [30.0, 30.0]);
}

#[test]
fn filling_says_when_there_is_nothing_to_fill_or_it_reaches_too_far() {
    let (_folder, at) = folder();
    let path = at("whole.tif");
    write_tile(&path, (0, 0), (20, 20), 1);
    let error = fill(&path, 10).err().unwrap();
    assert!(error.contains("no gaps to fill"), "{error}");
    test_files::set_nodata(&path, 0.0);
    assert!(fill(&path, 10).is_ok());
    for reach in [0, 1001] {
        let error = fill(&path, reach).err().unwrap();
        assert!(error.contains("1 to 1000 pixels"), "{error}");
    }
}

#[test]
fn a_merge_fills_gaps_between_files_and_stores_photographs_as_jpeg() {
    let (_folder, at) = folder();
    let files = ["a.tif", "b.tif"].map(&at);
    for (file, column) in [(&files[0], 0), (&files[1], 44)] {
        let corner = (CORNER.0 + f64::from(column) * 2.0, CORNER.1);
        test_files::write_bytes(file, (40, 32, 3), corner, 2.0, |_, _, band| 60 * band as u8);
    }
    let options = ConvertOptions {
        fill_gaps: Some(FillGaps {
            distance: 3,
            smoothing: None,
        }),
        compression: Compression::Jpeg { quality: 95 },
        ..Default::default()
    };
    let (_result_folder, result) = joined(&files, Joining::OnTop, &options);
    assert_eq!(result.info().compression.as_deref(), Some("YCbCr JPEG"));
    assert!(shown(&result).into_iter().all(|shown| shown));
    for band in 1..=3 {
        for value in pixels(&result, band) {
            assert!((value - 60.0 * band as f64).abs() <= 3.0, "{band}: {value}");
        }
    }
}

#[test]
fn the_accuracy_of_the_least_exact_conversion_counts() {
    let (_folder, at) = folder();
    let files = ["wgs84.tif", "old.tif"].map(&at);
    test_files::write_hills(&files[0], 4326, (-100.0, 40.0), (0.001, -0.001));
    // NAD27.
    test_files::write_hills(&files[1], 4267, (-100.0, 40.0), (0.001, -0.001));
    let sources = open(&files);
    let outlook =
        |options: &ConvertOptions| preview_joined(&sources, Joining::OnTop, options).unwrap();
    let metres = outlook(&Default::default()).accuracy.unwrap().metres;
    assert!(metres.unwrap() > 1.0, "{metres:?}");
    let options = ConvertOptions {
        crs: Some(Crs::from_epsg(4267).unwrap()),
        ..Default::default()
    };
    assert!(outlook(&options).accuracy.unwrap().metres.unwrap() > 1.0);
}

/// The program works on 2048 columns at a time here.
#[test]
fn smoothing_what_is_filled_leaves_the_data_and_no_seam_between_parts() {
    let (_folder, at) = folder();
    let path = at("large.tif");
    let (width, height) = (2200, 300);
    let is_gap = |x: usize, y: usize| (2000..2100).contains(&x) && (100..200).contains(&y);
    // Rough ground, so that the nearest pixels differ a lot from one place in the gap to the next.
    let values: Vec<f32> = (0..width * height)
        .map(|index| (index % width, index / width))
        .map(|(x, y)| match is_gap(x, y) {
            true => -9999.0,
            false => 100.0 + ((x * 31 + y * 17) % 50) as f32,
        })
        .collect();
    test_files::write_numbers(&path, (width, height), &values);
    test_files::give_position(&path);
    test_files::set_nodata(&path, -9999.0);

    // Just far enough for every pixel: what smoothing needs from beyond the border needs its own data from farther still.
    let distance = 50;
    let plain = pixels(&fill(&path, distance).unwrap().1, 1);
    let radius = 6;
    let (_result_folder, result) = fill_smoothly(&path, distance, Some(radius)).unwrap();
    let smooth = pixels(&result, 1);
    let sigma = radius as f64 / 2.0;
    let mut roughness = [0.0_f64; 2];
    for (index, &value) in smooth.iter().enumerate() {
        let (x, y) = (index % width, index / width);
        if !is_gap(x, y) {
            assert_eq!(value, f64::from(values[index]), "{x}, {y}");
            continue;
        }
        let (mut sum, mut total) = (0.0, 0.0);
        for row in y - radius..=y + radius {
            for column in x - radius..=x + radius {
                let distance = column.abs_diff(x).pow(2) + row.abs_diff(y).pow(2);
                let weight = (-(distance as f64) / (2.0 * sigma * sigma)).exp();
                sum += plain[row * width + column] * weight;
                total += weight;
            }
        }
        // Float32 holds about 7 digits.
        assert!((value - sum / total).abs() < 1e-3, "{x}, {y}: {value}");
        for (largest, values) in roughness.iter_mut().zip([&plain, &smooth]) {
            let is_inside = is_gap(x - 1, y) && is_gap(x, y - 1);
            let step = (values[index] - values[index - 1]).abs();
            let step = step.max((values[index] - values[index - width]).abs());
            *largest = largest.max(if is_inside { step } else { 0.0 });
        }
    }
    assert!(roughness[1] < roughness[0] / 2.0, "{roughness:?}");

    for (radius, part) in [(0, "from 1 to 50"), (51, "from 1 to 50")] {
        let error = fill_smoothly(&path, 100, Some(radius)).err().unwrap();
        assert!(error.contains(part), "{error}");
    }
    test_files::write_classes(&path);
    test_files::set_nodata(&path, 10.0);
    let error = fill_smoothly(&path, 5, Some(3)).err().unwrap();
    assert!(error.contains("holds classes"), "{error}");
}
