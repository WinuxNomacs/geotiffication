//! Synthetic GeoTIFF files for the tests, with a value in each pixel that can be worked out from its position.

use std::path::Path;

pub mod tile_server;

use gdal::raster::{
    Buffer, ColorEntry, ColorTable, GdalType, PaletteInterpretation, RasterBand,
    RasterCreationOptions,
};
use gdal::spatial_ref::SpatialRef;
use gdal::vector::{FieldDefn, LayerAccess, LayerOptions, OGRwkbGeometryType};
use gdal::{Dataset, DatasetOptions, DriverManager, GdalOpenFlags, Metadata};

pub const WIDTH: usize = 300;
pub const HEIGHT: usize = 200;
pub const NODATA: f64 = -9999.0;

/// The value of a pixel. Exact in a 32-bit float.
pub fn value(x: usize, y: usize) -> f32 {
    (3 * x + 7 * y) as f32 * 0.25
}

/// Writes a tiled GeoTIFF in UTM zone 31N with 10 m pixels, whose top left corner is at (500000, 4983000).
pub fn write(path: &Path, compression: &str) {
    let options = RasterCreationOptions::from_iter([
        "TILED=YES",
        "BLOCKXSIZE=128",
        "BLOCKYSIZE=128",
        &format!("COMPRESS={compression}"),
    ]);
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut dataset = driver
        .create_with_band_type_with_options::<f32, _>(path, WIDTH, HEIGHT, 1, &options)
        .unwrap();
    place(&mut dataset, 10.0, -10.0);
    let values = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| value(x, y)))
        .collect();
    let mut band = dataset.rasterband(1).unwrap();
    band.set_no_data_value(Some(NODATA)).unwrap();
    band.write(
        (0, 0),
        (WIDTH, HEIGHT),
        &mut Buffer::new((WIDTH, HEIGHT), values),
    )
    .unwrap();
    dataset.close().unwrap();
}

/// How a file says that a pixel is not to be seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hiding {
    /// A last band with the opacity of each pixel.
    Opacity,
    /// A mask stored inside the file, which is not one of its bands.
    Mask,
}

/// Writes a one-band 16-bit GeoTIFF whose left half is hidden and holds 60000. The right half holds 100 in its first
/// column and 200 in the others. With an opacity band, the last column is half see-through. No position.
pub fn write_half_hidden(path: &Path, hiding: Hiding) {
    let opacity = hiding == Hiding::Opacity;
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut options = RasterCreationOptions::new();
    if opacity {
        options.set_name_value("ALPHA", "YES").unwrap();
    }
    let dataset = driver
        .create_with_band_type_with_options::<u16, _>(
            path,
            WIDTH,
            HEIGHT,
            if opacity { 2 } else { 1 },
            &options,
        )
        .unwrap();
    let rows = |value: fn(usize) -> u16| {
        let values = (0..HEIGHT).flat_map(|_| (0..WIDTH).map(value)).collect();
        Buffer::new((WIDTH, HEIGHT), values)
    };
    let size = (WIDTH, HEIGHT);
    let mut grey = rows(|x| match x {
        _ if x < WIDTH / 2 => 60_000,
        _ if x == WIDTH / 2 => 100,
        _ => 200,
    });
    let mut band = dataset.rasterband(1).unwrap();
    band.write((0, 0), size, &mut grey).unwrap();
    if opacity {
        let mut opacity = rows(|x| match x {
            _ if x < WIDTH / 2 => 0,
            _ if x == WIDTH - 1 => 32_768,
            _ => 65_535,
        });
        let mut band = dataset.rasterband(2).unwrap();
        band.write((0, 0), size, &mut opacity).unwrap();
    } else {
        band.create_mask_band(true).unwrap();
        let mut mask = rows(|x| if x < WIDTH / 2 { 0 } else { 255 });
        let mut band = band.open_mask_band().unwrap();
        band.write((0, 0), size, &mut mask).unwrap();
    }
    dataset.close().unwrap();
}

/// Writes five 8-bit bands as a multispectral camera does: red, green, blue, near infrared and opacity. Each band holds
/// its own number in every pixel, and the opacity is 0 in the left half and 255 in the right.
pub fn write_multispectral(path: &Path) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let dataset = driver
        .create_with_band_type_with_options::<u8, _>(
            path,
            WIDTH,
            HEIGHT,
            5,
            &RasterCreationOptions::from_iter(["PHOTOMETRIC=RGB"]),
        )
        .unwrap();
    // The `gdal` crate has no name for near infrared.
    const NEAR_INFRARED: i32 = 20;
    const OPACITY: i32 = 6;
    for (number, role) in [(4, NEAR_INFRARED), (5, OPACITY)] {
        let band = dataset.rasterband(number).unwrap();
        // SAFETY: the handle belongs to `band`, which outlives the call.
        let outcome =
            unsafe { gdal_sys::GDALSetRasterColorInterpretation(band.c_rasterband(), role as _) };
        assert_eq!(outcome, gdal_sys::CPLErr::CE_None);
    }
    for number in 1..=5 {
        let pixel = |x: usize| match number {
            5 if x < WIDTH / 2 => 0,
            5 => 255,
            _ => number as u8,
        };
        let values = (0..HEIGHT).flat_map(|_| (0..WIDTH).map(pixel)).collect();
        let mut band = dataset.rasterband(number).unwrap();
        band.write(
            (0, 0),
            (WIDTH, HEIGHT),
            &mut Buffer::new((WIDTH, HEIGHT), values),
        )
        .unwrap();
    }
    dataset.close().unwrap();
}

/// Writes 48 MB of pixels that do not compress, so that converting them takes long enough to interrupt.
pub fn write_large(path: &Path) {
    let (width, height) = (6000, 4000);
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let dataset = driver
        .create_with_band_type::<u16, _>(path, width, height, 1)
        .unwrap();
    // A small random number generator (xorshift), the same on every run.
    let mut state = 1_u32;
    let values = std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u16
    })
    .take(width * height)
    .collect();
    let mut band = dataset.rasterband(1).unwrap();
    band.write(
        (0, 0),
        (width, height),
        &mut Buffer::new((width, height), values),
    )
    .unwrap();
    dataset.close().unwrap();
}

/// What [`write_rows`] writes in a pixel.
pub fn value_in_rows(x: usize, y: usize) -> u8 {
    ((x / 3 + y * 5) % 256) as u8
}

/// Writes 8-bit pixels in blocks of this many whole rows, as many large images on the web are stored.
pub fn write_rows(path: &Path, (width, height): (usize, usize), rows_in_block: usize) {
    let block = format!("BLOCKYSIZE={rows_in_block}");
    let options = RasterCreationOptions::from_iter([&block, "COMPRESS=DEFLATE", "ZLEVEL=1"]);
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let dataset = driver
        .create_with_band_type_with_options::<u8, _>(path, width, height, 1, &options)
        .unwrap();
    let mut band = dataset.rasterband(1).unwrap();
    for y in 0..height {
        let row = (0..width).map(|x| value_in_rows(x, y)).collect();
        let size = (width, 1);
        band.write((0, y as isize), size, &mut Buffer::new(size, row))
            .unwrap();
    }
    dataset.close().unwrap();
}

/// The side of the raster that [`write_survey`] writes.
pub const SURVEY_SIDE: usize = 8192;

/// Writes a raster of 67 million 8-bit pixels without overviews, too many to read all of them for one picture. In the
/// left half every pixel is 40, in the right half 200, and the top left 2048 x 2048 pixels hold no data.
pub fn write_survey(path: &Path) {
    let options =
        RasterCreationOptions::from_iter(["TILED=YES", "COMPRESS=DEFLATE", "NUM_THREADS=ALL_CPUS"]);
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut dataset = driver
        .create_with_band_type_with_options::<u8, _>(path, SURVEY_SIDE, SURVEY_SIDE, 1, &options)
        .unwrap();
    place(&mut dataset, 0.05, -0.05);
    let mut band = dataset.rasterband(1).unwrap();
    band.set_no_data_value(Some(0.0)).unwrap();
    let rows = 256;
    for top in (0..SURVEY_SIDE).step_by(rows) {
        let row: Vec<u8> = (0..SURVEY_SIDE)
            .map(|x| match x {
                _ if x < 2048 && top < 2048 => 0,
                _ if x < SURVEY_SIDE / 2 => 40,
                _ => 200,
            })
            .collect();
        let size = (SURVEY_SIDE, rows);
        let mut values = Buffer::new(size, row.repeat(rows));
        band.write((0, top as isize), size, &mut values).unwrap();
    }
    dataset.close().unwrap();
}

/// Writes a raster that claims a million million pixels and holds none of them.
pub fn write_empty_giant(path: &Path) {
    write_empty(path, (1_000_000, 1_000_000));
}

/// Writes a small file that claims this size and holds no pixels.
pub fn write_empty(path: &Path, (width, height): (usize, usize)) {
    let options = RasterCreationOptions::from_iter([
        "TILED=YES",
        "BLOCKXSIZE=8192",
        "BLOCKYSIZE=8192",
        "SPARSE_OK=TRUE",
        "BIGTIFF=YES",
    ]);
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    driver
        .create_with_band_type_with_options::<u8, _>(path, width, height, 1, &options)
        .unwrap()
        .close()
        .unwrap();
}

fn class_colours() -> ColorTable<'static> {
    let mut colours = ColorTable::new(PaletteInterpretation::Rgba);
    for (class, [r, g, b, a]) in [(10, [0, 90, 200, 255]), (90, [60, 160, 60, 255])] {
        colours.set_color_entry(class, &ColorEntry::rgba(r, g, b, a));
    }
    colours
}

/// Writes classes with a colour table: 10 in the columns with an even number, 90 in the others.
pub fn write_classes(path: &Path) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let dataset = driver
        .create_with_band_type::<u8, _>(path, WIDTH, HEIGHT, 1)
        .unwrap();
    let mut band = dataset.rasterband(1).unwrap();
    band.set_color_table(&class_colours());
    let values = (0..HEIGHT)
        .flat_map(|_| (0..WIDTH).map(|x| if x % 2 == 0 { 10 } else { 90 }))
        .collect();
    let mut values: Buffer<u8> = Buffer::new((WIDTH, HEIGHT), values);
    band.write((0, 0), (WIDTH, HEIGHT), &mut values).unwrap();
    dataset.close().unwrap();
}

/// Writes 8-bit pixels that are all 100, one degree each, from pole to pole. The coordinate system is WGS 84.
pub fn write_world(path: &Path) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut dataset = driver
        .create_with_band_type::<u8, _>(path, 360, 180, 1)
        .unwrap();
    dataset
        .set_spatial_ref(&SpatialRef::from_epsg(4326).unwrap())
        .unwrap();
    dataset
        .set_geo_transform(&[-180.0, 1.0, 0.0, 90.0, 0.0, -1.0])
        .unwrap();
    let mut band = dataset.rasterband(1).unwrap();
    let mut values: Buffer<u8> = Buffer::new((360, 180), vec![100; 360 * 180]);
    band.write((0, 0), (360, 180), &mut values).unwrap();
    dataset.close().unwrap();
}

/// Turns the raster that [`write`] wrote by 30 degrees around its top left corner.
pub fn turn(path: &Path) {
    let mut dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    let (sin, cos) = 30_f64.to_radians().sin_cos();
    dataset
        .set_geo_transform(&[
            500_000.0,
            10.0 * cos,
            10.0 * sin,
            4_983_000.0,
            10.0 * sin,
            -10.0 * cos,
        ])
        .unwrap();
    dataset.close().unwrap();
}

/// What GDAL's own warping makes of the first band, for part of a map in another coordinate system: values between those
/// of the pixels, and [`NODATA`] outside the raster. `corner` is the top left one, and `pixel` the side of a pixel.
pub fn warped(
    path: &Path,
    epsg: u32,
    corner: (f64, f64),
    pixel: f64,
    size: (usize, usize),
) -> Vec<f64> {
    let source = Dataset::open(path).unwrap();
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut result = driver
        .create_with_band_type::<f64, _>(folder.path().join("warped.tif"), size.0, size.1, 1)
        .unwrap();
    result
        .set_spatial_ref(&SpatialRef::from_epsg(epsg).unwrap())
        .unwrap();
    result
        .set_geo_transform(&[corner.0, pixel, 0.0, corner.1, 0.0, -pixel])
        .unwrap();
    let mut band = result.rasterband(1).unwrap();
    band.set_no_data_value(Some(NODATA)).unwrap();
    band.fill(NODATA, None).unwrap();
    gdal::raster::reproject(&source, &result).unwrap();
    band.read_as::<f64>((0, 0), size, size, None)
        .unwrap()
        .data()
        .to_vec()
}

fn place(dataset: &mut Dataset, pixel_width: f64, pixel_height: f64) {
    dataset
        .set_spatial_ref(&SpatialRef::from_epsg(32631).unwrap())
        .unwrap();
    dataset
        .set_geo_transform(&[500_000.0, pixel_width, 0.0, 4_983_000.0, 0.0, pixel_height])
        .unwrap();
}

/// Spoils some bytes in the middle of the pixels, leaving the description of the file whole.
pub fn damage_pixels(path: &Path) {
    let mut bytes = std::fs::read(path).unwrap();
    let middle = bytes.len() * 3 / 4;
    bytes[middle..middle + 64].fill(0xff);
    std::fs::write(path, bytes).unwrap();
}

/// Moves a raster to coordinates that lie on no map.
pub fn move_to_nowhere(path: &Path) {
    let mut dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    dataset
        .set_geo_transform(&[1e30, 10.0, 0.0, 1e30, 0.0, -10.0])
        .unwrap();
    dataset.close().unwrap();
}

/// Writes one pixel with `bands` bands of the type of `value`, which is in each of them.
pub fn write_pixel<T: GdalType + Copy>(path: &Path, bands: usize, value: T) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let dataset = driver
        .create_with_band_type::<T, _>(path, 1, 1, bands)
        .unwrap();
    for number in 1..=bands {
        let mut band = dataset.rasterband(number).unwrap();
        band.write((0, 0), (1, 1), &mut Buffer::new((1, 1), vec![value]))
            .unwrap();
    }
    dataset.close().unwrap();
}

/// Has the first band say that its values are tenths of degrees above -20.
pub fn describe_band(path: &Path) {
    let dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    let mut band = dataset.rasterband(1).unwrap();
    band.set_scale(0.1).unwrap();
    band.set_offset(-20.0).unwrap();
    band.set_description("warmth").unwrap();
    dataset.close().unwrap();
}

/// Writes four 16-bit bands in the order of many satellites: blue, green, red and near infrared. A pixel holds 1000 times the
/// number of its band, and its column.
pub fn write_satellite(path: &Path) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let dataset = driver
        .create_with_band_type::<u16, _>(path, WIDTH, HEIGHT, 4)
        .unwrap();
    for (number, role) in [(1, 5), (2, 4), (3, 3), (4, 20)] {
        let mut band = dataset.rasterband(number).unwrap();
        // SAFETY: the handle belongs to `band`, which outlives the call.
        unsafe { gdal_sys::GDALSetRasterColorInterpretation(band.c_rasterband(), role) };
        let values = (0..HEIGHT)
            .flat_map(|_| (0..WIDTH).map(|x| (1000 * number + x) as u16))
            .collect();
        let mut values = Buffer::new((WIDTH, HEIGHT), values);
        band.write((0, 0), (WIDTH, HEIGHT), &mut values).unwrap();
    }
    dataset.close().unwrap();
}

/// Writes the pixels of [`write_classes`] in a raster too large to read whole for one picture, without overviews.
pub fn write_large_classes(path: &Path) {
    let options =
        RasterCreationOptions::from_iter(["TILED=YES", "COMPRESS=DEFLATE", "NUM_THREADS=ALL_CPUS"]);
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let dataset = driver
        .create_with_band_type_with_options::<u8, _>(path, SURVEY_SIDE, SURVEY_SIDE, 1, &options)
        .unwrap();
    let mut band = dataset.rasterband(1).unwrap();
    band.set_color_table(&class_colours());
    let rows = 256;
    for top in (0..SURVEY_SIDE).step_by(rows) {
        let size = (SURVEY_SIDE, rows);
        let mut values = Buffer::new(size, [10_u8, 90].repeat(SURVEY_SIDE / 2 * rows));
        band.write((0, top as isize), size, &mut values).unwrap();
    }
    dataset.close().unwrap();
}

/// Writes a raster in which every pixel holds [`NODATA`].
pub fn write_nothing(path: &Path) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut dataset = driver
        .create_with_band_type::<f32, _>(path, WIDTH, HEIGHT, 1)
        .unwrap();
    place(&mut dataset, 10.0, -10.0);
    let mut band = dataset.rasterband(1).unwrap();
    band.set_no_data_value(Some(NODATA)).unwrap();
    band.fill(NODATA, None).unwrap();
    dataset.close().unwrap();
}

/// Writes two pixels of complex numbers, as radar images have them: 3 + 100i and 5 - 100i.
pub fn write_complex(path: &Path) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let name = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
    let mut values = [3.0_f64, 100.0, 5.0, -100.0];
    // The `gdal` crate knows no complex numbers.
    // SAFETY: the name and the values outlive the calls, and the values are two pixels of two 64-bit numbers.
    unsafe {
        let dataset = gdal_sys::GDALCreate(
            driver.c_driver(),
            name.as_ptr(),
            2,
            1,
            1,
            gdal_sys::GDALDataType::GDT_CFloat32,
            std::ptr::null_mut(),
        );
        assert!(!dataset.is_null());
        let written = gdal_sys::GDALRasterIO(
            gdal_sys::GDALGetRasterBand(dataset, 1),
            gdal_sys::GDALRWFlag::GF_Write,
            0,
            0,
            2,
            1,
            values.as_mut_ptr().cast(),
            2,
            1,
            gdal_sys::GDALDataType::GDT_CFloat64,
            0,
            0,
        );
        assert_eq!(written, gdal_sys::CPLErr::CE_None);
        gdal_sys::GDALClose(dataset);
    }
}

/// The height at a pixel of [`write_hills`], in metres: round hills on a slope. Exact in a 32-bit float.
pub fn hill(x: usize, y: usize) -> f32 {
    let (x, y) = (x as f64, y as f64);
    let hills = (x / 17.0).sin() * (y / 23.0).cos() * 60.0;
    ((hills + x * 0.4 - y * 0.25) * 64.0).round() as f32 / 64.0
}

/// Writes [`hill`] with pixels of this width and height, in the coordinate system with this EPSG code.
pub fn write_hills(path: &Path, epsg: u32, corner: (f64, f64), pixel: (f64, f64)) {
    let options = RasterCreationOptions::from_iter(["TILED=YES", "COMPRESS=DEFLATE"]);
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut dataset = driver
        .create_with_band_type_with_options::<f32, _>(path, WIDTH, HEIGHT, 1, &options)
        .unwrap();
    dataset
        .set_spatial_ref(&SpatialRef::from_epsg(epsg).unwrap())
        .unwrap();
    dataset
        .set_geo_transform(&[corner.0, pixel.0, 0.0, corner.1, 0.0, pixel.1])
        .unwrap();
    let values = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| hill(x, y)))
        .collect();
    let mut band = dataset.rasterband(1).unwrap();
    band.set_no_data_value(Some(NODATA)).unwrap();
    let size = (WIDTH, HEIGHT);
    let mut values = Buffer::new(size, values);
    band.write((0, 0), size, &mut values).unwrap();
    dataset.close().unwrap();
}

/// Has the first band say that its values are feet.
pub fn measure_in_feet(path: &Path) {
    measure_in(path, "ft");
}

/// Says that the values of the first band are in this unit.
pub fn measure_in(path: &Path, unit: &str) {
    let dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    let band = dataset.rasterband(1).unwrap();
    let unit = std::ffi::CString::new(unit).unwrap();
    // SAFETY: the handle belongs to `band`, and the name is copied.
    unsafe { gdal_sys::GDALSetRasterUnitType(band.c_rasterband(), unit.as_ptr()) };
    dataset.close().unwrap();
}

/// What `gdaldem` makes of the first band, such as a `hillshade` or a `slope`, with its own options. By default it leaves out
/// the outermost pixels.
pub fn gdaldem(path: &Path, what: &str, options: &[&str]) -> Vec<f64> {
    let source = Dataset::open(path).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("result.tif");
    let name = std::ffi::CString::new(file.to_str().unwrap()).unwrap();
    let what = std::ffi::CString::new(what).unwrap();
    let options = gdal::cpl::CslStringList::from_iter(options.iter().copied());
    // SAFETY: everything passed outlives the calls, and what they return is freed once.
    unsafe {
        let options = gdal_sys::GDALDEMProcessingOptionsNew(options.as_ptr(), std::ptr::null_mut());
        assert!(!options.is_null());
        let result = gdal_sys::GDALDEMProcessing(
            name.as_ptr(),
            source.c_dataset(),
            what.as_ptr(),
            std::ptr::null(),
            options,
            std::ptr::null_mut(),
        );
        gdal_sys::GDALDEMProcessingOptionsFree(options);
        assert!(!result.is_null());
        gdal_sys::GDALClose(result);
    }
    let result = Dataset::open(&file).unwrap();
    let size = result.raster_size();
    let band = result.rasterband(1).unwrap();
    let pixels = band.read_as::<f64>((0, 0), size, size, None).unwrap();
    pixels.data().to_vec()
}

/// Writes whole numbers that stand for classes, without a colour table: 10 left of the middle, 30 right of it, and 77 in the
/// one pixel at the top left.
pub fn write_codes(path: &Path, width: usize, height: usize) {
    let options = RasterCreationOptions::from_iter(["TILED=YES", "COMPRESS=DEFLATE"]);
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut dataset = driver
        .create_with_band_type_with_options::<u8, _>(path, width, height, 1, &options)
        .unwrap();
    place(&mut dataset, 10.0, -10.0);
    let mut row = vec![10_u8; width];
    // Not at the edge of a block, so that means of neighbours would mix both.
    row[width / 2 + 1..].fill(30);
    let mut band = dataset.rasterband(1).unwrap();
    let rows = 256;
    for top in (0..height).step_by(rows) {
        let size = (width, rows.min(height - top));
        let mut values = row.repeat(size.1);
        if top == 0 {
            values[0] = 77;
        }
        let mut values = Buffer::new(size, values);
        band.write((0, top as isize), size, &mut values).unwrap();
    }
    dataset.close().unwrap();
}

/// Gives these pixels the value [`NODATA`].
pub fn make_holes(path: &Path, pixels: &[(usize, usize)]) {
    let dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    let mut band = dataset.rasterband(1).unwrap();
    for &(x, y) in pixels {
        let mut value = Buffer::new((1, 1), vec![NODATA as f32]);
        band.write((x as isize, y as isize), (1, 1), &mut value)
            .unwrap();
    }
    dataset.close().unwrap();
}

/// A raster that one of GDAL's own tools made, to compare with.
pub struct Reference {
    pub size: (usize, usize),
    pub transform: [f64; 6],
    pub bands: Vec<Vec<f64>>,
}

/// What `gdalwarp` makes of a file with these options.
pub fn gdalwarp(path: &Path, options: &[&str]) -> Reference {
    gdalwarp_all(&[path], options)
}

/// What it makes of several files, of which each lies over those before it.
pub fn gdalwarp_all(paths: &[&Path], options: &[&str]) -> Reference {
    let opened: Vec<_> = (paths.iter())
        .map(|path| Dataset::open(path).unwrap())
        .collect();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("warped.tif");
    let name = std::ffi::CString::new(file.to_str().unwrap()).unwrap();
    let options = gdal::cpl::CslStringList::from_iter(options.iter().copied());
    let mut sources: Vec<_> = opened.iter().map(Dataset::c_dataset).collect();
    // SAFETY: everything passed outlives the calls, and what they return is freed once.
    unsafe {
        let options = gdal_sys::GDALWarpAppOptionsNew(options.as_ptr(), std::ptr::null_mut());
        assert!(!options.is_null());
        let warped = gdal_sys::GDALWarp(
            name.as_ptr(),
            std::ptr::null_mut(),
            sources.len() as _,
            sources.as_mut_ptr(),
            options,
            std::ptr::null_mut(),
        );
        gdal_sys::GDALWarpAppOptionsFree(options);
        assert!(!warped.is_null());
        gdal_sys::GDALClose(warped);
    }
    let warped = Dataset::open(&file).unwrap();
    let size = warped.raster_size();
    let read = |number| {
        let band = warped.rasterband(number).unwrap();
        let pixels = band.read_as::<f64>((0, 0), size, size, None).unwrap();
        pixels.data().to_vec()
    };
    Reference {
        size,
        transform: warped.geo_transform().unwrap(),
        bands: (1..=warped.raster_count()).map(read).collect(),
    }
}

/// The first band of a file after `GDALFillNodata` has filled its gaps, from data up to this many pixels away.
pub fn gdal_fill(path: &Path, reach: f64) -> Vec<f64> {
    let folder = tempfile::tempdir().unwrap();
    let copy = folder.path().join("filled.tif");
    std::fs::copy(path, &copy).unwrap();
    let dataset = Dataset::open_ex(
        &copy,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    let band = dataset.rasterband(1).unwrap();
    // On Linux its work files would be written to the current folder.
    let work = folder.path().to_str().unwrap();
    gdal::config::set_thread_local_config_option("CPL_TMPDIR", work).unwrap();
    // SAFETY: the handle belongs to `band`, which outlives the call. Without a mask, that of the band is used.
    let outcome = unsafe {
        gdal_sys::GDALFillNodata(
            band.c_rasterband(),
            std::ptr::null_mut(),
            reach,
            0,
            0,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(outcome, gdal_sys::CPLErr::CE_None);
    gdal::config::clear_thread_local_config_option("CPL_TMPDIR").unwrap();
    let size = band.size();
    let pixels = band.read_as::<f64>((0, 0), size, size, None).unwrap();
    pixels.data().to_vec()
}

/// Writes a Shapefile with one polygon for each of these outlines.
pub fn write_shapefile(path: &Path, outlines: &[&[(f64, f64)]], epsg: Option<u32>) {
    use gdal::vector::{Geometry, LayerAccess, LayerOptions, OGRwkbGeometryType};

    let driver = DriverManager::get_driver_by_name("ESRI Shapefile").unwrap();
    let mut dataset = driver.create_vector_only(path).unwrap();
    let srs = epsg.map(|code| SpatialRef::from_epsg(code).unwrap());
    let mut layer = dataset
        .create_layer(LayerOptions {
            name: "areas",
            srs: srs.as_ref(),
            ty: OGRwkbGeometryType::wkbPolygon,
            ..Default::default()
        })
        .unwrap();
    for outline in outlines {
        let corners = outline.iter().chain(outline.first());
        let corners: Vec<_> = corners.map(|(x, y)| format!("{x} {y}")).collect();
        let polygon = format!("POLYGON (({}))", corners.join(", "));
        let polygon = Geometry::from_wkt(&polygon).unwrap();
        layer.create_feature(polygon).unwrap();
    }
    dataset.close().unwrap();
}

/// Adds a mask that hides the left half, inside the file or beside it.
pub fn hide_left_half(path: &Path, beside: bool) {
    let dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: match beside {
                true => GdalOpenFlags::GDAL_OF_READONLY,
                false => GdalOpenFlags::GDAL_OF_UPDATE,
            },
            ..Default::default()
        },
    )
    .unwrap();
    let size = dataset.raster_size();
    let mut band = dataset.rasterband(1).unwrap();
    band.create_mask_band(true).unwrap();
    let mut mask = band.open_mask_band().unwrap();
    let values = (0..size.1)
        .flat_map(|_| (0..size.0).map(|x| if x < size.0 / 2 { 0_u8 } else { 255 }))
        .collect();
    mask.write((0, 0), size, &mut Buffer::new(size, values))
        .unwrap();
    dataset.close().unwrap();
}

/// Gives the first band a scale and an offset, which turn its values into what they mean.
pub fn give_meaning(path: &Path, scale: f64, offset: f64) {
    let options = DatasetOptions {
        open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
        ..Default::default()
    };
    let dataset = Dataset::open_ex(path, options).unwrap();
    let mut band = dataset.rasterband(1).unwrap();
    band.set_scale(scale).unwrap();
    band.set_offset(offset).unwrap();
    dataset.close().unwrap();
}

/// The scale and the offset that a band names, which turn its values into what they mean.
pub fn meaning(path: &Path, band: usize) -> (f64, f64) {
    let dataset = Dataset::open(path).unwrap();
    let band = dataset.rasterband(band).unwrap();
    (band.scale().unwrap_or(1.0), band.offset().unwrap_or(0.0))
}

/// Builds overviews with GDAL, inside the file or beside it.
pub fn build_overviews(path: &Path, method: &str, factors: &[i32], beside: bool) {
    let mut dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: match beside {
                true => GdalOpenFlags::GDAL_OF_READONLY,
                false => GdalOpenFlags::GDAL_OF_UPDATE,
            },
            ..Default::default()
        },
    )
    .unwrap();
    dataset.build_overviews(method, factors, &[]).unwrap();
    dataset.close().unwrap();
}

/// Replaces what the overviews of the first band hold, which are in the file or beside it.
pub fn spoil_overviews(path: &Path, value: f64) {
    let dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    let count = dataset.rasterband(1).unwrap().overview_count().unwrap() as usize;
    assert!(count > 0);
    for number in 0..count {
        let band = dataset.rasterband(1).unwrap();
        band.overview(number).unwrap().fill(value, None).unwrap();
    }
    dataset.close().unwrap();
}

/// The values of the smallest overview of the first band.
pub fn smallest_overview(path: &Path) -> Vec<f64> {
    let dataset = Dataset::open(path).unwrap();
    let band = dataset.rasterband(1).unwrap();
    let last = band.overview_count().unwrap() as usize - 1;
    let overview = band.overview(last).unwrap();
    let size = overview.size();
    let pixels = overview.read_as::<f64>((0, 0), size, size, None).unwrap();
    pixels.data().to_vec()
}

/// An overview of a band, both counted from 1, or of the mask, which is band 0. Overview 0 is the raster itself.
pub fn overview(path: &Path, band: usize, number: usize) -> Vec<f64> {
    fn pixels(band: &RasterBand, number: usize) -> Vec<f64> {
        if number > 0 {
            return pixels(&band.overview(number - 1).unwrap(), 0);
        }
        let size = band.size();
        let pixels = band.read_as::<f64>((0, 0), size, size, None).unwrap();
        pixels.data().to_vec()
    }
    let dataset = Dataset::open(path).unwrap();
    let source = dataset.rasterband(band.max(1)).unwrap();
    match band {
        0 => pixels(&source.open_mask_band().unwrap(), number),
        _ => pixels(&source, number),
    }
}

/// What a file says about how it is stored, such as `LAYOUT`.
pub fn storage(path: &Path, key: &str) -> Option<String> {
    let dataset = Dataset::open(path).unwrap();
    dataset.metadata_item(key, "IMAGE_STRUCTURE")
}

/// How many images a file holds, and the first pixel of the last one.
pub fn images(path: &Path) -> (usize, f64) {
    let dataset = Dataset::open(path).unwrap();
    let names: Vec<String> = (dataset.metadata_domain("SUBDATASETS").unwrap_or_default())
        .into_iter()
        .filter_map(|entry| Some(entry.split_once("_NAME=")?.1.to_owned()))
        .collect();
    let last = Dataset::open(names.last().unwrap()).unwrap();
    let pixel = (last.rasterband(1).unwrap())
        .read_as::<f64>((0, 0), (1, 1), (1, 1), None)
        .unwrap();
    (names.len(), pixel.data()[0])
}

/// Puts an image after those that a file holds already.
pub fn append(path: &Path, image: &Path) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let options = RasterCreationOptions::from_iter(["APPEND_SUBDATASET=YES"]);
    Dataset::open(image)
        .unwrap()
        .create_copy(&driver, path, &options)
        .unwrap()
        .close()
        .unwrap();
}

/// Has GDAL count the values of the first band and keep the result with the file.
pub fn keep_statistics(path: &Path) {
    let dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    let band = dataset.rasterband(1).unwrap();
    band.get_statistics(true, false).unwrap();
    dataset.close().unwrap();
}

/// What a file says about the values of its first band, by the names of the entries.
pub fn kept_statistics(path: &Path) -> Vec<String> {
    let dataset = Dataset::open(path).unwrap();
    let entries = (dataset.rasterband(1).unwrap())
        .metadata_domain("")
        .unwrap_or_default();
    (entries.into_iter())
        .filter(|entry| entry.starts_with("STATISTICS_"))
        .collect()
}

/// Names the value that marks pixels without data.
pub fn set_nodata(path: &Path, nodata: f64) {
    let dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    let mut band = dataset.rasterband(1).unwrap();
    band.set_no_data_value(Some(nodata)).unwrap();
    dataset.close().unwrap();
}

/// Writes a raster of 8-bit bands in UTM zone 31N, whose top left corner is at `corner` and whose pixels have this side.
pub fn write_bytes(
    path: &Path,
    (width, height, bands): (usize, usize, usize),
    corner: (f64, f64),
    side: f64,
    value: impl Fn(usize, usize, usize) -> u8,
) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut dataset = driver
        .create_with_band_type::<u8, _>(path, width, height, bands)
        .unwrap();
    dataset
        .set_spatial_ref(&SpatialRef::from_epsg(32631).unwrap())
        .unwrap();
    dataset
        .set_geo_transform(&[corner.0, side, 0.0, corner.1, 0.0, -side])
        .unwrap();
    for number in 1..=bands {
        let values = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| value(x, y, number))
            .collect();
        let mut band = dataset.rasterband(number).unwrap();
        let size = (width, height);
        band.write((0, 0), size, &mut Buffer::new(size, values))
            .unwrap();
    }
    dataset.close().unwrap();
}

/// Writes one band of these numbers, row after row. No position.
pub fn write_numbers<T: GdalType + Copy>(path: &Path, size: (usize, usize), values: &[T]) {
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let dataset = driver
        .create_with_band_type::<T, _>(path, size.0, size.1, 1)
        .unwrap();
    let mut band = dataset.rasterband(1).unwrap();
    let mut values = Buffer::new(size, values.to_vec());
    band.write((0, 0), size, &mut values).unwrap();
    dataset.close().unwrap();
}

/// Writes these entries into the description of a raster.
pub fn describe(path: &Path, entries: &[(&str, &str)]) {
    let mut dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    for (key, value) in entries {
        dataset.set_metadata_item(key, value, "").unwrap();
    }
    dataset.close().unwrap();
}

/// Has a GeoTIFF file say that its overviews are in some other file.
pub fn name_overviews(path: &Path, other: &Path) {
    let mut dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    let other = other.to_str().unwrap();
    (dataset.set_metadata_item("OVERVIEW_FILE", other, "OVERVIEWS")).unwrap();
    dataset.close().unwrap();
}

/// An entry in the description of a raster.
pub fn description(path: &Path, key: &str) -> Option<String> {
    Dataset::open(path).unwrap().metadata_item(key, "")
}

/// Says where a raster without a position lies: in UTM zone 31N, with pixels of 10 metres.
pub fn give_position(path: &Path) {
    let mut dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    place(&mut dataset, 10.0, -10.0);
    dataset.close().unwrap();
}

/// Has a raster lie somewhere else. `transform` holds GDAL's six numbers.
pub fn lie_at(path: &Path, epsg: u32, transform: &[f64; 6]) {
    let mut dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_UPDATE,
            ..Default::default()
        },
    )
    .unwrap();
    dataset
        .set_spatial_ref(&SpatialRef::from_epsg(epsg).unwrap())
        .unwrap();
    dataset.set_geo_transform(transform).unwrap();
    dataset.close().unwrap();
}

/// Writes a copy of a raster as another kind of file, by GDAL's name for it.
pub fn write_as(source: &Path, kind: &str, options: &[&str], path: &Path) {
    let driver = DriverManager::get_driver_by_name(kind).unwrap();
    let options = RasterCreationOptions::from_iter(options.iter().copied());
    Dataset::open(source)
        .unwrap()
        .create_copy(&driver, path, &options)
        .unwrap()
        .close()
        .unwrap();
}

/// Writes a copy of a raster that four points on the ground place, rather than a position.
pub fn tie_to_points(source: &Path, path: &Path) {
    let points = [
        "0 0 500000 4983000",
        "100 0 501000 4983010",
        "0 100 500010 4982000",
        "100 100 501000 4982000",
    ];
    let mut options = vec!["-a_srs", "EPSG:32631"];
    for point in points {
        options.push("-gcp");
        options.extend(point.split(' '));
    }
    let options = gdal::cpl::CslStringList::from_iter(options);
    let name = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
    let source = Dataset::open(source).unwrap();
    // SAFETY: everything passed outlives the calls, and what they return is freed once.
    unsafe {
        let options = gdal_sys::GDALTranslateOptionsNew(options.as_ptr(), std::ptr::null_mut());
        assert!(!options.is_null());
        let result = gdal_sys::GDALTranslate(
            name.as_ptr(),
            source.c_dataset(),
            options,
            std::ptr::null_mut(),
        );
        gdal_sys::GDALTranslateOptionsFree(options);
        assert!(!result.is_null());
        gdal_sys::GDALClose(result);
    }
}

/// Whether each pixel of the first band is seen, by its nodata value, a mask or an opacity band.
pub fn visible(path: &Path) -> Vec<bool> {
    let dataset = Dataset::open(path).unwrap();
    let band = dataset.rasterband(1).unwrap();
    let mask = band.open_mask_band().unwrap();
    let size = mask.size();
    let pixels = mask.read_as::<f64>((0, 0), size, size, None).unwrap();
    pixels.data().iter().map(|&value| value > 0.0).collect()
}

/// A line in a file, with what the file says about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// In the field `ELEV`, if there is one.
    pub height: Option<f64>,
    /// In the field `Layer`, which drawings have.
    pub layer: Option<String>,
    pub points: Vec<(f64, f64, f64)>,
}

/// The lines of a file, and the EPSG code of its coordinate system.
pub fn read_lines(path: &Path) -> (Vec<Line>, Option<i32>) {
    let dataset = Dataset::open_ex(
        path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_VECTOR,
            ..Default::default()
        },
    )
    .unwrap();
    let mut layer = dataset.layer(0).unwrap();
    let epsg = layer.spatial_ref().and_then(|mut crs| {
        let _ = crs.auto_identify_epsg();
        crs.auth_code().ok()
    });
    let lines = layer.features().map(|feature| {
        let text = |name: &str| {
            let field = feature.field_index(name).ok()?;
            feature.field_as_string(field).unwrap()
        };
        let mut points = Vec::new();
        feature.geometry().unwrap().get_points(&mut points);
        Line {
            height: text("ELEV").map(|height| height.parse().unwrap()),
            layer: text("Layer"),
            points,
        }
    });
    (lines.collect(), epsg)
}

/// The lines that GDAL draws where the first band has one of these heights. They go half a pixel beyond the middle of the
/// outermost pixels.
pub fn gdal_contours(path: &Path, options: &[&str]) -> Vec<Line> {
    let source = Dataset::open(path).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("lines.shp");
    let driver = DriverManager::get_driver_by_name("ESRI Shapefile").unwrap();
    let mut lines = driver.create_vector_only(&file).unwrap();
    let layer = lines
        .create_layer(LayerOptions {
            name: "lines",
            ty: OGRwkbGeometryType::wkbLineString25D,
            ..Default::default()
        })
        .unwrap();
    let field = FieldDefn::new("ELEV", gdal::vector::OGRFieldType::OFTReal).unwrap();
    field.add_to_layer(&layer).unwrap();
    let mut options = gdal::cpl::CslStringList::from_iter(options.iter().copied());
    options.add_string("ELEV_FIELD=0").unwrap();
    let band = source.rasterband(1).unwrap();
    // SAFETY: all that is passed outlives the call.
    let outcome = unsafe {
        gdal_sys::GDALContourGenerateEx(
            band.c_rasterband(),
            layer.c_layer().cast(),
            options.as_ptr(),
            None,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(outcome, gdal_sys::CPLErr::CE_None);
    lines.close().unwrap();
    read_lines(&file).0
}

/// More threads than this are no quicker, since those that open small files wait for each other, and take processors from the other
/// tests while they do.
const MOST_THREADS: usize = 6;

/// Runs `check` for each case, in several threads. It gets the number of its thread too, for names of
/// files that no other thread uses. The cases must not depend on each other.
pub fn in_parallel<T: Sync>(cases: &[T], check: impl Fn(usize, &T) + Sync) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = threads.min(MOST_THREADS);
    std::thread::scope(|scope| {
        for thread in 0..threads.min(cases.len()) {
            let (next, check) = (&next, &check);
            scope.spawn(move || {
                let take = || next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                while let Some(case) = cases.get(take()) {
                    check(thread, case);
                }
            });
        }
    });
}

/// Writes red, green, blue and opacity, as `colour` gives them for each column and row.
pub fn write_rgba(
    path: &Path,
    size: (usize, usize),
    transform: [f64; 6],
    epsg: u32,
    colour: impl Fn(usize, usize) -> [u8; 4],
) {
    let options = RasterCreationOptions::from_iter(["TILED=YES", "COMPRESS=DEFLATE", "ALPHA=YES"]);
    let driver = DriverManager::get_driver_by_name("GTiff").unwrap();
    let mut dataset = driver
        .create_with_band_type_with_options::<u8, _>(path, size.0, size.1, 4, &options)
        .unwrap();
    dataset
        .set_spatial_ref(&SpatialRef::from_epsg(epsg).unwrap())
        .unwrap();
    dataset.set_geo_transform(&transform).unwrap();
    for band in 0..4 {
        let values = (0..size.1)
            .flat_map(|row| (0..size.0).map(move |column| (column, row)))
            .map(|(column, row)| colour(column, row)[band])
            .collect();
        let mut values = Buffer::new(size, values);
        let mut written = dataset.rasterband(band + 1).unwrap();
        written.write((0, 0), size, &mut values).unwrap();
    }
    dataset.close().unwrap();
}
