use std::fs;
use std::path::PathBuf;

use geotiffy_core::{MAX_PIXELS_PER_READ, Raster, Window};
use tempfile::TempDir;
use test_files::{HEIGHT, Hiding, NODATA, WIDTH, value};

fn sample(compression: &str) -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.tif");
    test_files::write(&path, compression);
    (folder, path)
}

fn everything(raster: &Raster) -> Window {
    Window {
        x: 0,
        y: 0,
        width: raster.info().width,
        height: raster.info().height,
    }
}

#[test]
fn reads_every_pixel_in_each_lossless_compression() {
    for compression in [
        "NONE",
        "PACKBITS",
        "LZW",
        "DEFLATE",
        "ZSTD",
        "LERC",
        "LERC_DEFLATE",
        "LERC_ZSTD",
    ] {
        let (_folder, path) = sample(compression);
        let raster = Raster::open(&path).unwrap();
        let expected = (compression != "NONE").then_some(compression);
        assert_eq!(raster.info().compression.as_deref(), expected);
        let values = raster.read(1, everything(&raster), WIDTH, HEIGHT).unwrap();
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                assert_eq!(
                    values[y * WIDTH + x],
                    f64::from(value(x, y)),
                    "{compression} at {x}, {y}"
                );
            }
        }
    }
}

#[test]
fn describes_the_file() {
    let (_folder, path) = sample("DEFLATE");
    let raster = Raster::open(&path).unwrap();
    let info = raster.info();
    assert_eq!((info.width, info.height), (WIDTH, HEIGHT));
    assert_eq!(info.bands.len(), 1);
    assert_eq!(info.bands[0].data_type, "Float32");
    assert_eq!(info.bands[0].nodata, Some(NODATA));
    assert_eq!(info.bands[0].block_size, (128, 128));
    let crs = info.crs.as_ref().unwrap();
    assert_eq!(
        (crs.name.as_str(), crs.epsg),
        ("WGS 84 / UTM zone 31N", Some(32631))
    );
    let place = info.placement.unwrap();
    assert_eq!((place.west, place.east), (500_000.0, 503_000.0));
    assert_eq!((place.south, place.north), (4_981_000.0, 4_983_000.0));
    assert_eq!((place.pixel_width, place.pixel_height), (10.0, 10.0));
}

#[test]
fn a_smaller_result_is_resampled_from_the_window() {
    let (_folder, path) = sample("DEFLATE");
    let raster = Raster::open(&path).unwrap();
    let window = Window {
        x: 100,
        y: 50,
        width: 40,
        height: 20,
    };
    let values = raster.read(1, window, 4, 2).unwrap();
    assert_eq!(values.len(), 8);
    let (lowest, highest) = (f64::from(value(100, 50)), f64::from(value(139, 69)));
    assert!(
        values
            .iter()
            .all(|value| (lowest..=highest).contains(value)),
        "{values:?}"
    );
}

#[test]
fn impossible_reads_are_errors() {
    let (_folder, path) = sample("DEFLATE");
    let raster = Raster::open(&path).unwrap();
    let inside = Window {
        x: 0,
        y: 0,
        width: 10,
        height: 10,
    };
    assert!(raster.read(0, inside, 10, 10).is_err());
    assert!(raster.read(2, inside, 10, 10).is_err());
    assert!(
        raster
            .read(
                1,
                Window {
                    x: WIDTH - 5,
                    ..inside
                },
                10,
                10
            )
            .is_err()
    );
    assert!(
        raster
            .read(
                1,
                Window {
                    x: usize::MAX,
                    ..inside
                },
                10,
                10
            )
            .is_err()
    );
    assert!(raster.read(1, inside, 0, 10).is_err());
    assert!(raster.read(1, inside, MAX_PIXELS_PER_READ, 2).is_err());
    assert!(raster.read(1, inside, usize::MAX, usize::MAX).is_err());
}

#[test]
fn what_is_not_a_raster_is_named_in_the_error() {
    let folder = tempfile::tempdir().unwrap();
    let text = folder.path().join("notes.tif");
    fs::write(&text, "just some text").unwrap();
    let missing = folder.path().join("missing.tif");
    for path in [text.as_path(), missing.as_path(), folder.path()] {
        let error = Raster::open(path).err().unwrap().to_string();
        assert!(error.contains(&path.display().to_string()), "{error}");
    }
    assert!(Raster::open(&text).err().unwrap().to_string().ends_with(
        "not one of the kinds that can be opened: GeoTIFF, PNG, JPEG, ERDAS Imagine, ASCII grid"
    ));
}

/// A file cut short anywhere is refused when opened, or when the missing pixels are read, and never read as if whole.
#[test]
fn a_truncated_file_is_an_error() {
    let (folder, path) = sample("DEFLATE");
    let whole = fs::read(&path).unwrap();
    let cut = folder.path().join("cut.tif");
    for length in (0..whole.len()).step_by(whole.len() / 150) {
        fs::write(&cut, &whole[..length]).unwrap();
        let outcome = Raster::open(&cut)
            .and_then(|raster| raster.read(1, everything(&raster), WIDTH, HEIGHT));
        assert!(outcome.is_err(), "cut to {length} of {} bytes", whole.len());
    }
}

/// Opens and reads a copy of the file with each of the bytes damaged in turn. Any answer will do, as long as the process
/// survives to give it. The bytes are shared out among threads, each with a copy of its own.
fn damage(compression: &str, positions: impl Fn(usize) -> Vec<usize>) {
    let (folder, path) = sample(compression);
    let whole = fs::read(&path).unwrap();
    test_files::in_parallel(&positions(whole.len()), |thread, &position| {
        let damaged = folder.path().join(format!("damaged{thread}.tif"));
        for byte in [0xff, whole[position] ^ 0x80] {
            let mut bytes = whole.clone();
            bytes[position] = byte;
            fs::write(&damaged, &bytes).unwrap();
            if let Ok(raster) = Raster::open(&damaged) {
                let _ = raster.read(1, everything(&raster), 64, 64);
            }
        }
    });
}

/// The first 600 bytes hold the header and the tags, where every byte has a meaning.
#[test]
fn damaged_tags_do_not_crash() {
    damage("DEFLATE", |_| (0..600).collect());
}

#[test]
fn damaged_pixels_do_not_crash() {
    for compression in ["NONE", "LZW", "DEFLATE", "ZSTD", "LERC"] {
        damage(compression, |length| {
            (600..length).step_by((length - 600) / 40 + 1).collect()
        });
    }
}

/// A raster of two thousand million pixels on each side, stored as one tile, in a file of a few hundred bytes.
#[test]
fn absurd_dimensions_are_refused_before_memory_is_reserved() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("absurd.tif");
    let huge = 2_000_000_000_u32;
    let tile = 2_000_000_000_u32 / 16 * 16;
    // Tag, type (3 is 16-bit, 4 is 32-bit), value.
    let tags: [(u16, u16, u32); 10] = [
        (256, 4, huge),
        (257, 4, huge),
        (258, 3, 8),
        (259, 3, 1),
        (262, 3, 1),
        (277, 3, 1),
        (322, 4, tile),
        (323, 4, tile),
        (324, 4, 8),
        (325, 4, 100),
    ];
    let mut bytes = b"II*\0\x08\0\0\0".to_vec();
    bytes.extend((tags.len() as u16).to_le_bytes());
    for (tag, kind, value) in tags {
        bytes.extend(tag.to_le_bytes());
        bytes.extend(kind.to_le_bytes());
        bytes.extend(1_u32.to_le_bytes());
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(0_u32.to_le_bytes());
    fs::write(&path, bytes).unwrap();

    let outcome = Raster::open(&path).and_then(|raster| {
        assert_eq!(raster.info().width, huge as usize);
        raster.read(
            1,
            Window {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            1,
            1,
        )
    });
    let error = outcome.unwrap_err().to_string();
    assert!(error.contains("too large"), "{error}");
}

#[test]
fn a_picture_runs_from_black_to_white_and_fits_the_size_asked_for() {
    let (_folder, path) = sample("DEFLATE");
    let raster = Raster::open(&path).unwrap();
    let whole = raster.picture(1000).unwrap();
    assert_eq!((whole.width, whole.height), (WIDTH, HEIGHT));
    assert_eq!(whole.rgba[..4], [0, 0, 0, 255]);
    assert_eq!(whole.rgba[whole.rgba.len() - 4..], [255, 255, 255, 255]);
    let small = raster.picture(30).unwrap();
    assert_eq!(
        (small.width, small.height, small.rgba.len()),
        (30, 20, 30 * 20 * 4)
    );
}

#[test]
fn hidden_pixels_are_see_through_and_do_not_set_the_range_of_greys() {
    for hiding in [Hiding::Opacity, Hiding::Mask] {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("hidden.tif");
        test_files::write_half_hidden(&path, hiding);
        let files = fs::read_dir(folder.path()).unwrap().count();
        assert_eq!(files, 1, "the mask must be inside the file");

        let raster = Raster::open(&path).unwrap();
        assert_eq!(
            raster.info().opacity_band,
            (hiding == Hiding::Opacity).then_some(2)
        );
        assert_eq!(raster.info().has_mask, hiding == Hiding::Mask);
        let picture = raster.picture(WIDTH).unwrap();
        let pixel = |x: usize| &picture.rgba[(HEIGHT / 2 * WIDTH + x) * 4..][..4];
        assert_eq!(pixel(0)[3], 0, "{hiding:?}");
        assert_eq!(pixel(WIDTH / 2 - 1)[3], 0, "{hiding:?}");
        assert_eq!(pixel(WIDTH / 2), [0, 0, 0, 255], "{hiding:?}");
        assert_eq!(pixel(WIDTH / 2 + 1), [255, 255, 255, 255], "{hiding:?}");
        let last = if hiding == Hiding::Opacity { 128 } else { 255 };
        assert_eq!(pixel(WIDTH - 1), [255, 255, 255, last], "{hiding:?}");
    }
}

#[test]
fn a_multispectral_file_opens_and_its_last_band_is_found_to_be_opacity() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("multispectral.tif");
    test_files::write_multispectral(&path);
    let raster = Raster::open(&path).unwrap();
    assert_eq!(raster.info().opacity_band, Some(5));
    let picture = raster.picture(WIDTH).unwrap();
    assert_eq!(picture.rgba[3], 0);
    assert_eq!(picture.rgba[(WIDTH - 1) * 4..][..4], [1, 2, 3, 255]);
}

/// Windows lets a program keep a file to itself. Elsewhere only permissions do this, which do not hold for the user `root`.
#[cfg(windows)]
#[test]
fn a_file_that_the_system_refuses_is_not_called_the_wrong_kind() {
    use std::os::windows::fs::OpenOptionsExt;

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kept.tif");
    test_files::write(&path, "NONE");
    let keeping = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let error = Raster::open(&path).err().unwrap().to_string();
    assert!(!error.contains("not one of the kinds"), "{error}");
    assert!(error.contains("os error 32"), "{error}");
    drop(keeping);
    assert!(Raster::open(&path).is_ok());
}
