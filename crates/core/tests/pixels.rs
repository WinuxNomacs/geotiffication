//! Pixels that another program reads, or makes a file of. The Python package tests the rest, against rasterio.

use std::fs;
use std::iter;
use std::ops::ControlFlow;

use geotiffy_core::{
    BandDescription, Blank, Compression, Crs, Description, Layout, NewRaster, Numbers, Raster,
    Window,
};
use test_files::{HEIGHT, Hiding, WIDTH};

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// 30 x 20 pixels of 16 bits.
fn blank() -> Blank {
    Blank {
        width: 30,
        height: 20,
        numbers: Numbers::Int16,
        position: None,
        about: Description {
            crs: None,
            nodata: None,
            bands: vec![BandDescription::default()],
            metadata: Vec::new(),
        },
        has_opacity: false,
        compression: Compression::Deflate,
        layout: Layout::Tiles,
        overwrite: false,
    }
}

fn window(x: usize, y: usize, width: usize, height: usize) -> Window {
    Window {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn what_a_mask_or_an_opacity_band_hides_is_not_a_number_but_is_still_stored() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("half.tif");
    for hiding in [Hiding::Mask, Hiding::Opacity] {
        test_files::write_half_hidden(&path, hiding);
        let raster = Raster::open(&path).unwrap();
        let all = window(0, 0, WIDTH, HEIGHT);
        let data = raster.read_data(&[1], all, WIDTH, HEIGHT).unwrap();
        let stored = raster.read_stored(&[1], all, WIDTH, HEIGHT).unwrap();
        assert_eq!(stored.numbers, Numbers::UInt16);
        let stored = stored.bytes.as_chunks().0;
        for (place, (value, bytes)) in iter::zip(data, stored).enumerate() {
            let (expected, is_hidden) = match place % WIDTH {
                x if x < WIDTH / 2 => (60_000, true),
                x if x == WIDTH / 2 => (100, false),
                _ => (200, false),
            };
            assert_eq!(u16::from_ne_bytes(*bytes), expected);
            assert_eq!(value.is_nan(), is_hidden, "{hiding:?} at {place}");
            assert!(is_hidden || value == f64::from(expected));
        }
    }
}

#[test]
fn a_part_with_too_few_or_too_many_bytes_is_refused_and_spoils_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("new.tif");
    let mut new = NewRaster::create(&path, blank(), &[]).unwrap();
    let pixels: Vec<u8> = (0..600_i16).flat_map(i16::to_ne_bytes).collect();
    new.write(1, window(0, 0, 30, 20), &pixels).unwrap();
    for (band, part, bytes) in [
        (1, window(0, 0, 30, 20), 1199),
        (1, window(0, 0, 30, 19), 1200),
        (0, window(0, 0, 30, 20), 1200),
        (2, window(0, 0, 30, 20), 1200),
        (1, window(1, 0, 30, 20), 1200),
        (1, window(usize::MAX, 0, 30, 20), 1200),
        (1, window(0, 0, 0, 20), 0),
    ] {
        let refused = new.write(band, part, &vec![0; bytes]);
        assert!(refused.is_err(), "{part:?} of band {band}");
    }
    new.finish(&mut go_on).unwrap();
    let raster = Raster::open(&path).unwrap();
    let stored = raster.read_stored(&[1], window(0, 0, 30, 20), 30, 20);
    assert_eq!(stored.unwrap().bytes, pixels);
}

#[test]
fn sizes_that_no_file_has_are_refused_before_anything_is_written() {
    let folder = tempfile::tempdir().unwrap();
    let about = |bands: usize| Description {
        bands: vec![BandDescription::default(); bands],
        ..blank().about
    };
    for (width, height, bands) in [
        (0, 20, 1),
        (30, 0, 1),
        (1 << 31, 1, 1),
        (usize::MAX, usize::MAX, 1),
        (30, 20, 0),
        (30, 20, 65_536),
        // More than any disk holds.
        ((1 << 31) - 1, (1 << 31) - 1, 1000),
    ] {
        let blank = Blank {
            width,
            height,
            about: about(bands),
            ..blank()
        };
        let new = NewRaster::create(&folder.path().join("new.tif"), blank, &[]);
        assert!(new.is_err(), "{width} x {height} x {bands}");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }
}

#[test]
fn a_system_that_bears_a_code_of_epsg_but_differs_from_it_keeps_what_it_says() {
    let registered = Crs::from_epsg(25832).unwrap();
    let definition = registered.definition().unwrap();
    assert_eq!(Crs::from_projjson(definition).unwrap(), registered);
    let moved = definition.replace("500000", "400000");
    assert_ne!(moved, definition);
    let moved = Crs::from_projjson(&moved).unwrap();
    assert!(moved.definition().unwrap().contains("400000"));

    let place = [(400_000.0, 5_400_000.0)];
    let found = geotiffy_core::convert_points(&moved, &registered, &place).unwrap();
    let (x, y) = found[0].unwrap();
    assert!((x - 500_000.0).abs() < 1e-6 && (y - 5_400_000.0).abs() < 1e-6);
}

#[test]
fn a_definition_names_no_file_to_open() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("crs.json");
    let registered = Crs::from_epsg(25832).unwrap();
    fs::write(&path, registered.definition().unwrap()).unwrap();
    assert!(Crs::from_projjson(&path.display().to_string()).is_err());
    assert!(Crs::from_projjson(&format!("@{}", path.display())).is_err());
}
