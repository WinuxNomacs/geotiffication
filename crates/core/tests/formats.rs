//! Files that are not GeoTIFFs: what they say, and what happens when they are damaged.

use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use geotiffy_core::{ConvertOptions, Raster, Window, convert};
use tempfile::TempDir;

/// The name GDAL has for each kind, ours, the ending of its file, and the options to write it with.
const KINDS: [(&str, &str, &str, &[&str]); 5] = [
    ("PNG", "PNG", "png", &[]),
    ("JPEG", "JPEG", "jpg", &["QUALITY=100"]),
    ("HFA", "ERDAS Imagine", "img", &[]),
    ("HFA", "ERDAS Imagine", "img", &["COMPRESSED=YES"]),
    ("AAIGrid", "ASCII grid", "asc", &[]),
];

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// Neighbours differ a little, as in a photograph.
fn level(x: usize, y: usize, _: usize) -> u8 {
    (x * 2 / 3 + y / 4) as u8
}

/// The same picture as each kind of file.
fn samples(bands: usize) -> (TempDir, Vec<PathBuf>) {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("source.tif");
    test_files::write_bytes(
        &source,
        (300, 200, bands),
        (500_000.0, 4_983_000.0),
        10.0,
        level,
    );
    let files = (KINDS.iter().enumerate())
        .filter(|(_, kind)| bands == 1 || kind.0 != "AAIGrid")
        .map(|(index, (driver, _, ending, options))| {
            let path = folder.path().join(format!("sample{index}.{ending}"));
            test_files::write_as(&source, driver, options, &path);
            path
        })
        .collect();
    (folder, files)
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

#[test]
fn every_kind_of_file_opens_and_converts_to_a_geotiff_with_the_same_pixels() {
    for bands in [1, 3] {
        let (folder, files) = samples(bands);
        for file in &files {
            let raster = Raster::open(file).unwrap();
            let info = raster.info();
            let kind = KINDS.iter().find(|kind| kind.1 == info.format).unwrap();
            assert_eq!(file.extension().unwrap(), kind.2);
            assert_eq!((info.width, info.height), (300, 200), "{}", info.format);
            assert_eq!(info.bands.len(), bands, "{}", info.format);
            let place = info.placement.unwrap();
            assert_eq!((place.west, place.north), (500_000.0, 4_983_000.0));
            assert_eq!(place.pixel_width, 10.0);
            let crs = info.crs.as_ref().unwrap();
            assert!(crs.name.contains("UTM"), "{}: {}", info.format, crs.name);

            let result = folder.path().join("result.tif");
            let options = ConvertOptions {
                overwrite: true,
                ..Default::default()
            };
            convert(&raster, &result, &options, &mut go_on).unwrap();
            let copy = Raster::open(&result).unwrap();
            assert_eq!(copy.info().format, "GeoTIFF");
            let most = if info.format == "JPEG" { 2.0 } else { 0.0 };
            for band in 1..=bands {
                let (old, new) = (pixels(&raster, band), pixels(&copy, band));
                assert_eq!(old, new, "{}", info.format);
                for (index, value) in old.iter().enumerate() {
                    let expected = f64::from(level(index % 300, index / 300, band));
                    assert!((value - expected).abs() <= most, "{} {index}", info.format);
                }
            }
        }
    }
}

#[test]
fn the_name_of_a_file_does_not_matter() {
    let (folder, files) = samples(1);
    for file in files {
        let format = Raster::open(&file).unwrap().info().format;
        let other = folder.path().join("other.data");
        fs::copy(&file, &other).unwrap();
        assert_eq!(Raster::open(&other).unwrap().info().format, format);
    }
}

/// GDAL has other formats that this program needs inside, or that a later build could bring by mistake. A virtual raster can
/// name any file on the computer.
#[test]
fn no_other_kind_of_file_is_opened() {
    let (folder, files) = samples(1);
    let path = folder.path().join("virtual.tif");
    test_files::write_as(&files[0], "VRT", &[], &path);
    let error = Raster::open(&path).err().unwrap().to_string();
    assert!(error.contains("not one of the kinds"), "{error}");
}

/// Reads all of a file as `validate` and `convert` do. `Ok` when neither noticed anything.
fn read_all(path: &Path) -> Result<(), String> {
    let raster = Raster::open(path).map_err(|error| error.to_string())?;
    let check = (raster.check(&mut go_on)).map_err(|error| error.to_string())?;
    match check.damage.first() {
        Some(damage) => Err(damage.message.clone()),
        None => Ok(()),
    }
}

#[test]
fn a_file_cut_short_is_an_error_and_never_read_as_if_whole() {
    let (folder, files) = samples(1);
    let mut cases = Vec::new();
    for file in &files {
        let format = Raster::open(file).unwrap().info().format;
        assert_eq!(read_all(file), Ok(()), "{format}");
        let whole = fs::read(file).unwrap();
        // The last bytes of some formats hold no pixels.
        let parts = (0..38).map(|part| whole.len() * part / 40);
        cases.extend(parts.map(|part| (format, file.extension().unwrap(), whole[..part].to_vec())));
    }
    test_files::in_parallel(&cases, |thread, (format, ending, bytes)| {
        let cut = folder
            .path()
            .join(format!("cut{thread}"))
            .with_extension(ending);
        let result = folder.path().join(format!("result{thread}.tif"));
        fs::write(&cut, bytes).unwrap();
        let found = read_all(&cut);
        assert!(found.is_err(), "{format}, {} bytes", bytes.len());
        if let Ok(raster) = Raster::open(&cut) {
            let outcome = convert(&raster, &result, &Default::default(), &mut go_on);
            assert!(outcome.is_err(), "{format}, {} bytes", bytes.len());
        }
        assert!(!result.exists());
    });
}

/// Damage in the middle can make any size or offset in the file wrong. The test is that this ends, without a crash, and that
/// nothing is made of a file in which damage is found.
#[test]
fn damaged_files_do_not_crash() {
    let rounds: u32 = std::env::var("DAMAGE_ROUNDS").map_or(60, |rounds| rounds.parse().unwrap());
    let (folder, files) = samples(1);
    let mut state = 1_u32;
    let mut random = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize % below
    };
    let mut cases = Vec::new();
    for (index, file) in files.iter().enumerate() {
        let whole = fs::read(file).unwrap();
        for _ in 0..rounds {
            let mut bytes = whole.clone();
            for _ in 0..1 + random(4) {
                // Most of what can go wrong is in the first bytes.
                let reach = if random(2) == 0 { 400 } else { bytes.len() };
                let place = random(reach.min(bytes.len()));
                bytes[place] = match random(3) {
                    0 => 0,
                    1 => 255,
                    _ => bytes[place] ^ (1 << random(8)),
                };
            }
            cases.push((index, bytes));
        }
    }
    let noticed: Vec<_> = files
        .iter()
        .map(|_| std::sync::atomic::AtomicUsize::new(0))
        .collect();
    test_files::in_parallel(&cases, |thread, (index, bytes)| {
        let file = &files[*index];
        let damaged = folder
            .path()
            .join(format!("damaged{thread}"))
            .with_extension(file.extension().unwrap());
        let result = folder.path().join(format!("result{thread}.tif"));
        fs::write(&damaged, bytes).unwrap();
        if let Err(damage) = read_all(&damaged) {
            noticed[*index].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if let Ok(raster) = Raster::open(&damaged) {
                let outcome = convert(&raster, &result, &Default::default(), &mut go_on);
                assert!(outcome.is_err(), "{}: {damage}", file.display());
                assert!(!result.exists());
            }
        }
    });
    for (file, noticed) in files.iter().zip(noticed) {
        assert!(noticed.into_inner() > 0, "{}", file.display());
    }
}

/// Large ones keep their pixels in a second file.
#[test]
fn an_imagine_file_whose_pixels_are_cut_short_is_an_error_and_not_zeros() {
    let folder = tempfile::tempdir().unwrap();
    let [source, large, pixels] =
        ["source.tif", "large.img", "large.ige"].map(|name| folder.path().join(name));
    test_files::write_bytes(&source, (300, 200, 1), (500_000.0, 4_983_000.0), 2.0, level);
    test_files::write_as(&source, "HFA", &["USE_SPILL=YES"], &large);
    assert_eq!(read_all(&large), Ok(()));
    let whole = fs::read(&pixels).unwrap();
    fs::write(&pixels, &whole[..whole.len() / 2]).unwrap();
    let damage = read_all(&large).unwrap_err();
    assert!(damage.contains("ends inside a block"), "{damage}");
}
