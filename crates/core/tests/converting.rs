use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use geotiffy_core::{Compression, ConvertOptions, Layout, Raster, Window, convert};
use tempfile::TempDir;
use test_files::Hiding;

fn sample() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.tif");
    test_files::write(&path, "ZSTD");
    (folder, path)
}

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn pixels(raster: &Raster, band: usize) -> Vec<u64> {
    let info = raster.info();
    let everything = Window {
        x: 0,
        y: 0,
        width: info.width,
        height: info.height,
    };
    let values = raster.read(band, everything, info.width, info.height);
    values.unwrap().into_iter().map(f64::to_bits).collect()
}

/// Checked here through another way of reading than the one `convert` uses to check itself.
#[test]
fn every_choice_keeps_the_pixels_and_their_meaning() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    test_files::write(&at("heights.tif"), "ZSTD");
    test_files::write_half_hidden(&at("opacity.tif"), Hiding::Opacity);
    test_files::write_half_hidden(&at("mask.tif"), Hiding::Mask);
    test_files::write_multispectral(&at("multispectral.tif"));
    let result = at("result.tif");
    for name in [
        "heights.tif",
        "opacity.tif",
        "mask.tif",
        "multispectral.tif",
    ] {
        let source = Raster::open(at(name)).unwrap();
        for (compression, stored) in [
            (Compression::None, None),
            (Compression::Lzw, Some("LZW")),
            (Compression::Deflate, Some("DEFLATE")),
            (Compression::Zstd, Some("ZSTD")),
        ] {
            for layout in [Layout::Tiles, Layout::Strips, Layout::CloudOptimized] {
                let what = format!("{name} {compression:?} {layout:?}");
                let options = ConvertOptions {
                    compression,
                    layout,
                    overwrite: true,
                    ..Default::default()
                };
                convert(&source, &result, &options, &mut go_on).expect(&what);
                let copy = Raster::open(&result).unwrap();
                let (old, new) = (source.info(), copy.info());
                assert_eq!(new.compression.as_deref(), stored, "{what}");
                assert_eq!((&new.crs, new.placement), (&old.crs, old.placement));
                assert_eq!(new.opacity_band, old.opacity_band, "{what}");
                assert_eq!(new.has_mask, old.has_mask, "{what}");
                let (block_width, _) = new.bands[0].block_size;
                assert_eq!(block_width == new.width, layout == Layout::Strips, "{what}");
                for band in 1..=old.bands.len() {
                    assert_eq!(new.bands[band - 1].nodata, old.bands[band - 1].nodata);
                    assert!(pixels(&copy, band) == pixels(&source, band), "{what}");
                }
            }
        }
    }
}

#[test]
fn progress_runs_from_start_to_end_and_never_back() {
    let (folder, path) = sample();
    let mut steps = Vec::new();
    let source = Raster::open(&path).unwrap();
    convert(
        &source,
        &folder.path().join("a.tif"),
        &ConvertOptions::default(),
        &mut |done| {
            steps.push(done);
            ControlFlow::Continue(())
        },
    )
    .unwrap();
    assert!(steps.is_sorted(), "{steps:?}");
    assert!(steps.iter().all(|done| (0.0..=1.0).contains(done)));
    assert_eq!(steps.last(), Some(&1.0));
}

#[test]
fn cancelling_at_any_point_leaves_no_trace() {
    let (folder, path) = sample();
    let source = Raster::open(&path).unwrap();
    for point in [0.0, 0.3, 0.69, 0.71, 1.0] {
        let error = convert(
            &source,
            &folder.path().join("a.tif"),
            &ConvertOptions::default(),
            &mut |done| match done >= point {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            },
        )
        .unwrap_err();
        assert!(error.is_cancelled(), "at {point}: {error}");
        assert_eq!(names(folder.path()), ["sample.tif"], "at {point}");
    }
}

#[test]
fn a_panic_in_the_callers_code_passes_through_and_leaves_no_trace() {
    let (folder, path) = sample();
    let source = Raster::open(&path).unwrap();
    let result = folder.path().join("a.tif");
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        convert(&source, &result, &ConvertOptions::default(), &mut |_| {
            panic!("from the caller")
        })
    }));
    let panic = outcome.unwrap_err();
    assert_eq!(panic.downcast_ref(), Some(&"from the caller"));
    assert_eq!(names(folder.path()), ["sample.tif"]);
}

#[test]
fn a_damaged_source_is_an_error_that_names_it_and_keeps_the_old_result() {
    let (folder, path) = sample();
    test_files::damage_pixels(&path);
    let result = folder.path().join("a.tif");
    fs::write(&result, "old").unwrap();
    let options = ConvertOptions {
        overwrite: true,
        ..Default::default()
    };
    let source = Raster::open(&path).unwrap();
    let error = convert(&source, &result, &options, &mut go_on).unwrap_err();
    assert!(error.to_string().contains("sample.tif"), "{error}");
    assert_eq!(names(folder.path()), ["a.tif", "sample.tif"]);
    assert_eq!(fs::read(&result).unwrap(), b"old");
}

#[test]
fn a_result_that_cannot_be_written_is_refused_before_the_work() {
    let (folder, path) = sample();
    let source = Raster::open(&path).unwrap();
    let existing = folder.path().join("existing.tif");
    fs::write(&existing, "old").unwrap();
    for (result, reason) in [
        (existing.clone(), "exists already"),
        (path.clone(), "the file being read"),
        (folder.path().join("a.png"), "must end in .tif"),
        (folder.path().join("missing").join("a.tif"), "no folder"),
    ] {
        let mut begun = false;
        let error = convert(&source, &result, &ConvertOptions::default(), &mut |_| {
            begun = true;
            ControlFlow::Continue(())
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains(reason) && !begun, "{error}");
    }
    assert_eq!(fs::read(&existing).unwrap(), b"old");
}

/// A result held open, as by a viewer that does not share it.
#[cfg(windows)]
#[test]
fn a_result_in_use_stays_as_it_was() {
    use std::os::windows::fs::OpenOptionsExt;

    let (folder, path) = sample();
    let result = folder.path().join("a.tif");
    fs::write(&result, "old").unwrap();
    let in_use = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&result)
        .unwrap();
    let options = ConvertOptions {
        overwrite: true,
        ..Default::default()
    };
    let source = Raster::open(&path).unwrap();
    let error = convert(&source, &result, &options, &mut go_on).unwrap_err();
    assert!(!error.is_cancelled(), "{error}");
    drop(in_use);
    assert_eq!(names(folder.path()), ["a.tif", "sample.tif"]);
    assert_eq!(fs::read(&result).unwrap(), b"old");
}

/// GDAL compresses for all files on the same threads. A file that is given up halfway still waits for its part of that work.
/// It could miss the last signal when other files were written at the same time, and then waited forever.
#[test]
fn files_given_up_at_the_same_time_all_come_to_an_end() {
    const THREADS: usize = 16;
    const ROUNDS: usize = 20;
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("source.tif");
    let corner = (500_000.0, 4_983_000.0);
    test_files::write_bytes(&source, (600, 1200, 1), corner, 1.0, |x, y, _| {
        (x / 7 + y / 5) as u8
    });
    let (sender, ended) = std::sync::mpsc::channel();
    // In rounds, since later files would wake those that missed a signal.
    let start = std::sync::Arc::new(std::sync::Barrier::new(THREADS));
    // Not scoped: a scope would wait for the threads that hang, and the test could not say so.
    for thread in 0..THREADS {
        let (sender, source, start) = (sender.clone(), source.clone(), start.clone());
        let result = folder.path().join(format!("result{thread}.tif"));
        std::thread::spawn(move || {
            for _ in 0..ROUNDS {
                start.wait();
                let raster = Raster::open(&source).unwrap();
                let mut stop = |done: f64| match done > 0.0 {
                    true => ControlFlow::Break(()),
                    false => ControlFlow::Continue(()),
                };
                let outcome = convert(&raster, &result, &Default::default(), &mut stop);
                assert!(outcome.is_err());
                sender.send(()).unwrap();
            }
        });
    }
    drop(sender);
    for count in 0..THREADS * ROUNDS {
        let next = ended.recv_timeout(std::time::Duration::from_secs(15));
        assert!(next.is_ok(), "only {count} files came to an end");
    }
}
