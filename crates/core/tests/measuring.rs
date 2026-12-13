use std::ops::ControlFlow;
use std::path::Path;

use geotiffication_core::{Raster, Statistics};
use test_files::{HEIGHT, Hiding, WIDTH};

/// File, band, pixels with data, then lowest, highest, mean and standard deviation.
const REFERENCE: [(&str, usize, u64, [f64; 4]); 3] = [
    (
        "dsm.tif",
        1,
        246_349,
        [
            239.908_004_760_742_2,
            261.420_989_990_234_4,
            247.149_007_831_997_12,
            6.836_803_248_825_391,
        ],
    ),
    (
        "orthophoto.tif",
        1,
        246_329,
        [4.0, 255.0, 144.959_387_648_226_57, 40.850_808_287_528_05],
    ),
    (
        "orthophoto.tif",
        4,
        262_144,
        [0.0, 255.0, 239.615_993_499_755_86, 60.714_528_751_878_674],
    ),
];

fn go_on(_: f64) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

fn assert_is(found: &Statistics, with_data: u64, [lowest, highest, mean, deviation]: [f64; 4]) {
    let values = found.values.unwrap();
    assert_eq!(found.pixels_with_data, with_data);
    assert_eq!((values.lowest, values.highest), (lowest, highest));
    assert!((values.mean - mean).abs() < 1e-6, "{}", values.mean);
    let off = (values.standard_deviation - deviation).abs();
    assert!(off < 1e-6, "{}", values.standard_deviation);
}

/// The expected values come from numpy, on the pixels rasterio 1.5.2 read where there is data and opacity is not 0.
#[test]
fn statistics_of_a_real_survey_match_numpy() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/aukerman");
    for (name, band, with_data, expected) in REFERENCE {
        let raster = Raster::open(folder.join(name)).unwrap();
        let found = raster.statistics(band, &mut go_on).unwrap();
        assert_eq!(found.pixels, 512 * 512);
        assert_is(&found, with_data, expected);
    }
}

#[test]
fn hidden_pixels_do_not_count() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("hidden.tif");
    for hiding in [Hiding::Opacity, Hiding::Mask] {
        test_files::write_half_hidden(&path, hiding);
        let raster = Raster::open(&path).unwrap();
        let found = raster.statistics(1, &mut go_on).unwrap();
        assert_eq!(found.pixels_with_data, (WIDTH / 2 * HEIGHT) as u64);
        assert_eq!(found.values.unwrap().highest, 200.0);
    }
}

#[test]
fn reading_a_whole_file_can_be_stopped() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.tif");
    test_files::write(&path, "DEFLATE");
    let raster = Raster::open(&path).unwrap();
    let stop = &mut |_| ControlFlow::Break(());
    assert!(raster.statistics(1, stop).unwrap_err().is_cancelled());
    assert!(raster.check(stop).unwrap_err().is_cancelled());
}

#[test]
fn a_check_finds_the_damaged_block_and_goes_on() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.tif");
    test_files::write(&path, "DEFLATE");
    let whole = Raster::open(&path).unwrap().check(&mut go_on).unwrap();
    // 300 x 200 pixels in tiles of 128 x 128.
    assert_eq!((whole.blocks, whole.damaged), (6, 0));

    test_files::damage_pixels(&path);
    let check = Raster::open(&path).unwrap().check(&mut go_on).unwrap();
    assert_eq!((check.blocks, check.damaged), (6, 1));
    assert_eq!(check.damage.len(), 1);
    assert_eq!(
        (check.damage[0].band, check.damage[0].overview),
        (Some(1), 0)
    );
}

/// Most changes of a single bit still decode, into wrong pixels, so this fails without the checksums.
#[test]
fn a_single_changed_bit_is_found_in_a_deflate_file() {
    let folder = tempfile::tempdir().unwrap();
    let (path, changed) = (folder.path().join("a.tif"), folder.path().join("b.tif"));
    test_files::write(&path, "DEFLATE");
    let whole = std::fs::read(&path).unwrap();
    let (mut tried, mut found) = (0, 0);
    // The first 1000 bytes describe the file.
    for position in (1000..whole.len()).step_by(whole.len() / 200) {
        let mut bytes = whole.clone();
        bytes[position] ^= 1 << (position % 8);
        std::fs::write(&changed, bytes).unwrap();
        let check = Raster::open(&changed).unwrap().check(&mut go_on).unwrap();
        tried += 1;
        found += usize::from(check.damaged == 1);
    }
    assert!(
        tried > 150 && found * 100 >= tried * 98,
        "{found} of {tried}"
    );
}

/// Such a file can claim 65,535 bands in a few bytes. Reading the block again for each took minutes.
#[test]
fn a_damaged_block_shared_by_all_bands_is_reported_once() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sample.tif");
    test_files::write_multispectral(&path);
    let length = std::fs::metadata(&path).unwrap().len();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(length - 1000).unwrap();
    let check = Raster::open(&path).unwrap().check(&mut go_on).unwrap();
    assert!(check.damaged > 0);
    assert_eq!(check.damage.len(), check.damaged);
    assert!(check.damage.iter().all(|damage| damage.band.is_none()));
}
