use std::fs::{self, File};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use geotiffy_core::{PlacedRaster, Raster, Window};
use tempfile::TempDir;

fn folder_with(write: impl FnOnce(&Path)) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("map.tif");
    write(&path);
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

#[test]
fn a_large_raster_gets_overviews_beside_it_and_is_then_drawn_whole() {
    let (folder, path) = folder_with(test_files::write_survey);
    let before = fs::read(&path).unwrap();
    let raster = Raster::open(&path).unwrap();
    assert!(raster.needs_overviews());
    let mut last = 0.0;
    let new = raster
        .build_overviews(false, &mut |done| {
            assert!((last..=1.0).contains(&done));
            last = done;
            ControlFlow::Continue(())
        })
        .unwrap();
    assert!(last > 0.9, "{last}");
    assert!(new.install().unwrap().is_none());

    assert_eq!(names(folder.path()), ["map.tif", "map.tif.ovr"]);
    assert!(fs::read(&path).unwrap() == before, "the raster has changed");
    let raster = Raster::open(&path).unwrap();
    assert!(!raster.needs_overviews() && !raster.has_old_overviews());
    assert_eq!(raster.info().bands[0].overviews, 5);
    let raster = PlacedRaster::new(raster, None).unwrap();
    let style = raster.raster().first_style().unwrap();
    let drawing = raster.draw(&style, raster.extent(), 512, 512).unwrap();
    assert!(!drawing.is_rough);
    let opacity = |x: usize, y: usize| drawing.picture.rgba[(y * 512 + x) * 4 + 3];
    assert_eq!(opacity(127, 127), 0);
    assert_eq!(opacity(128, 127), 255);
    assert_eq!(opacity(127, 128), 255);
}

#[test]
fn stopping_leaves_no_trace() {
    let (folder, path) = folder_with(test_files::write_survey);
    let raster = Raster::open(&path).unwrap();
    let stopped = raster.build_overviews(false, &mut |done| match done < 0.3 {
        true => ControlFlow::Continue(()),
        false => ControlFlow::Break(()),
    });
    assert!(stopped.err().unwrap().is_cancelled());
    assert_eq!(names(folder.path()), ["map.tif"]);
}

#[test]
fn overviews_of_classes_hold_no_class_that_the_raster_does_not() {
    let (_folder, path) = folder_with(test_files::write_classes);
    let raster = Raster::open(&path).unwrap();
    let new = raster.build_overviews(false, &mut go_on).unwrap();
    new.install().unwrap();
    let raster = Raster::open(&path).unwrap();
    assert_eq!(raster.info().bands[0].overviews, 1);
    let whole = Window {
        x: 0,
        y: 0,
        width: 300,
        height: 200,
    };
    let values = raster.read(1, whole, 150, 100).unwrap();
    assert!(values.iter().all(|value| [10.0, 90.0].contains(value)));
}

#[test]
fn the_second_of_two_windows_leaves_the_overviews_of_the_first() {
    let (folder, path) = folder_with(|path| test_files::write(path, "ZSTD"));
    let (one, other) = (Raster::open(&path).unwrap(), Raster::open(&path).unwrap());
    let late = other.build_overviews(false, &mut go_on).unwrap();
    one.build_overviews(false, &mut go_on)
        .unwrap()
        .install()
        .unwrap();
    let first = fs::read(folder.path().join("map.tif.ovr")).unwrap();
    assert!(late.install().is_err());
    assert_eq!(fs::read(folder.path().join("map.tif.ovr")).unwrap(), first);
    assert_eq!(names(folder.path()), ["map.tif", "map.tif.ovr"]);
    assert!(one.build_overviews(false, &mut go_on).is_err());
}

#[test]
fn overviews_older_than_the_file_are_noticed_and_can_be_replaced() {
    let (folder, path) = folder_with(|path| test_files::write(path, "ZSTD"));
    let overviews = folder.path().join("map.tif.ovr");
    let build = |replace| {
        let raster = Raster::open(&path).unwrap();
        let new = raster.build_overviews(replace, &mut go_on).unwrap();
        drop(raster);
        new.install().unwrap();
    };
    build(false);
    let an_hour_ago = SystemTime::now() - Duration::from_secs(3600);
    let file = File::options().write(true).open(&overviews).unwrap();
    file.set_modified(an_hour_ago).unwrap();
    drop(file);
    assert!(Raster::open(&path).unwrap().has_old_overviews());
    build(true);
    assert!(!Raster::open(&path).unwrap().has_old_overviews());
}

#[test]
fn a_file_that_only_claims_to_be_large_is_refused() {
    let (folder, path) = folder_with(test_files::write_empty_giant);
    let raster = Raster::open(&path).unwrap();
    assert!(raster.needs_overviews());
    let refused = raster.build_overviews(false, &mut go_on);
    assert!(refused.err().unwrap().to_string().contains("almost empty"));
    assert_eq!(names(folder.path()), ["map.tif"]);
    let raster = PlacedRaster::new(raster, None).unwrap();
    let style = raster.raster().first_style().unwrap();
    raster.draw(&style, raster.extent(), 256, 256).unwrap();
}

/// Takes away the right to write in a folder, and gives it back on drop.
struct ReadOnly(PathBuf);

impl ReadOnly {
    #[cfg(windows)]
    fn change(&self, change: &[&str]) {
        let done = std::process::Command::new("icacls")
            .arg(&self.0)
            .args(change)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    fn new(folder: &Path) -> Self {
        let folder = ReadOnly(folder.to_owned());
        // Everyone may no longer add files or folders.
        #[cfg(windows)]
        folder.change(&["/deny", "*S-1-1-0:(WD,AD)"]);
        #[cfg(unix)]
        fs::set_permissions(
            &folder.0,
            std::os::unix::fs::PermissionsExt::from_mode(0o555),
        )
        .unwrap();
        folder
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        #[cfg(windows)]
        self.change(&["/remove:d", "*S-1-1-0"]);
        #[cfg(unix)]
        fs::set_permissions(&self.0, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
}

#[test]
fn in_a_folder_that_cannot_be_written_they_are_kept_elsewhere_for_a_while() {
    let (folder, path) = folder_with(test_files::write_survey);
    let read_only = ReadOnly::new(folder.path());
    // As the program begins. An administrator of Windows may be allowed to make folders, and no files.
    if fs::create_dir(folder.path().join("probe")).is_ok() {
        eprintln!("skipped: this user may write anywhere, as root can");
        return;
    }
    let raster = Raster::open(&path).unwrap();
    let new = raster.build_overviews(false, &mut go_on).unwrap();
    let temporary = new.install().unwrap().expect("nothing can be beside it");
    assert!(temporary.reason.to_string().contains("cannot write in"));
    let with = Raster::open_with(&path, &temporary).unwrap();
    assert_eq!(with.info().path, raster.info().path);
    assert_eq!(with.info().compression, raster.info().compression);
    let drawn = |raster: Raster| {
        let raster = PlacedRaster::new(raster, None).unwrap();
        let style = raster.raster().first_style().unwrap();
        raster.draw(&style, raster.extent(), 512, 512).unwrap()
    };
    assert!(drawn(raster).is_rough);
    assert!(!drawn(with).is_rough);
    assert_eq!(names(folder.path()), ["map.tif"]);
    drop(read_only);
}

/// Says in the description beside a raster that its overviews are in some other file.
fn name_overviews(path: &Path, others: &str) {
    let others = others.replace('&', "&amp;").replace('<', "&lt;");
    let text = format!(
        "<PAMDataset><Metadata domain=\"OVERVIEWS\"><MDI key=\"OVERVIEW_FILE\">{others}</MDI></Metadata></PAMDataset>"
    );
    fs::write(path.with_file_name("map.tif.aux.xml"), text).unwrap();
}

#[test]
fn a_raster_never_opens_files_that_it_names() {
    let (folder, path) = folder_with(|path| test_files::write(path, "NONE"));
    let (width, height) = (test_files::WIDTH / 2, test_files::HEIGHT / 2);
    let other = folder.path().join("other.tif");
    test_files::write_numbers(&other, (width, height), &vec![77_f32; width * height]);
    // What GDAL reads as a raster that shows another one.
    let showing = |width: usize, height: usize| {
        format!(
            "<VRTDataset rasterXSize=\"{width}\" rasterYSize=\"{height}\"><VRTRasterBand dataType=\"Float32\" band=\"1\">\
             <SimpleSource><SourceFilename>{}</SourceFilename><SourceBand>1</SourceBand></SimpleSource></VRTRasterBand></VRTDataset>",
            other.display()
        )
    };
    let opens = |what: &str| {
        let info = Raster::open(&path).unwrap().info().clone();
        assert_eq!(
            (info.bands[0].overviews, info.has_mask),
            (0, false),
            "{what}"
        );
    };
    opens("nothing named");
    name_overviews(&path, &other.display().to_string());
    opens("a file");
    name_overviews(&path, ":::BASE:::other.tif");
    opens("a file beside it");
    name_overviews(&path, &showing(width, height));
    opens("a description of a raster");
    fs::remove_file(folder.path().join("map.tif.aux.xml")).unwrap();
    for (ending, size) in [
        ("ovr", (width, height)),
        ("msk", (test_files::WIDTH, test_files::HEIGHT)),
    ] {
        let beside = folder.path().join(format!("map.tif.{ending}"));
        fs::write(&beside, showing(size.0, size.1)).unwrap();
        opens(ending);
        fs::remove_file(beside).unwrap();
    }
}
