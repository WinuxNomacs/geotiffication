//! Files that hold lines, each at one height.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::Path;

use gdal::raster::RasterCreationOptions;
use gdal::spatial_ref::SpatialRef;
use gdal::vector::{
    Feature, FieldDefn, Geometry, LayerAccess, LayerOptions, OGRFieldType, OGRwkbGeometryType,
};
use gdal::{Dataset, DatasetOptions, DriverManager, GdalOpenFlags};

use crate::crs::{Conversion, Crs};
use crate::engine;
use crate::error::{Error, Result};
use crate::new_file::SHAPEFILE;

/// What the height of a line is called, as GDAL's own contours have it.
const HEIGHT: &str = "ELEV";

/// The layer of the lines in a drawing.
const DXF_LAYER: &str = "CONTOURS";

/// The number of the first line in a drawing. GDAL gives out those from 0x20000 on to what else a drawing consists of.
const FIRST_HANDLE: u32 = 0x100000;

/// The kinds of file that can hold lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineFile {
    GeoJson,
    Shapefile,
    Dxf,
}

/// Takes the height of a line and its points. A line that ends where it begins has that point twice.
pub(crate) type Draw<'a> = &'a mut dyn FnMut(f64, &[(f64, f64)]) -> Result<()>;

impl LineFile {
    pub const ALL: [LineFile; 3] = [LineFile::GeoJson, LineFile::Shapefile, LineFile::Dxf];

    /// What the name of such a file ends in, in small letters and without the dot. The usual one comes first.
    pub fn endings(self) -> &'static [&'static str] {
        match self {
            LineFile::GeoJson => &["geojson", "json"],
            LineFile::Shapefile => &["shp"],
            LineFile::Dxf => &["dxf"],
        }
    }

    /// By the ending of its name.
    pub(crate) fn named(result: &Path) -> Result<Self> {
        let ending = result.extension().unwrap_or_default().to_ascii_lowercase();
        let mut all = LineFile::ALL.into_iter();
        all.find(|file| file.endings().iter().any(|known| ending == *known))
            .ok_or_else(|| Error::new("its name must end in .geojson, .shp or .dxf"))
    }

    /// The endings of the files that belong to it.
    pub(crate) fn others(self) -> &'static [&'static str] {
        match self {
            LineFile::Shapefile => &SHAPEFILE,
            LineFile::GeoJson | LineFile::Dxf => &[],
        }
    }

    fn driver(self) -> &'static str {
        match self {
            LineFile::GeoJson => "GeoJSON",
            LineFile::Shapefile => "ESRI Shapefile",
            LineFile::Dxf => "DXF",
        }
    }

    /// Writes the lines that `draw_all` draws, whose points have coordinates of `crs`, and reads them back. Returns how many
    /// there are. Without any, the file is not complete. `look` fails when the work is to stop.
    pub(crate) fn write(
        self,
        file: &Path,
        crs: Option<&Crs>,
        look: &dyn Fn() -> Result<()>,
        draw_all: impl FnOnce(Draw) -> Result<()>,
    ) -> Result<usize> {
        let (reference, conversion) = match (self, crs) {
            // The standard allows no other system (RFC 7946).
            (LineFile::GeoJson, Some(crs)) => {
                let degrees = Crs::from_epsg(4326)?;
                let conversion = Conversion::between(crs, &degrees)?;
                (Some(degrees.reference()?), conversion)
            }
            (LineFile::GeoJson, None) => {
                return Err(Error::new(
                    "GeoJSON holds longitudes and latitudes, and the file does not say which coordinate system it has: choose a Shapefile or DXF",
                ));
            }
            (_, crs) => (crs.map(Crs::reference).transpose()?, None),
        };
        // GDAL gives a Shapefile this ending in small letters, whatever was asked for.
        let written = match self {
            LineFile::Shapefile => file.with_extension("shp"),
            _ => file.to_owned(),
        };
        let count = match self {
            LineFile::Dxf => draw_dxf(file, reference.as_ref(), draw_all)?,
            _ => self.draw(&written, reference.as_ref(), conversion.as_ref(), draw_all)?,
        };
        if count == 0 {
            // GDAL does not open a drawing without any.
            return Ok(0);
        }
        if self.count(&written, look)? != count {
            return Err(Error::new("the new file does not hold all its lines"));
        }
        if written != file {
            fs::rename(&written, file).map_err(|error| Error::new(error.to_string()))?;
        }
        Ok(count)
    }

    fn draw(
        self,
        file: &Path,
        crs: Option<&SpatialRef>,
        conversion: Option<&Conversion>,
        draw_all: impl FnOnce(Draw) -> Result<()>,
    ) -> Result<usize> {
        engine::forget_error();
        let mut dataset = DriverManager::get_driver_by_name(self.driver())?
            .create_with_band_type::<u8, _>(file, 0, 0, 0)
            .map_err(|error| engine::failure().unwrap_or_else(|| error.into()))?;
        // A tenth of a millimetre on the ground.
        let precise = ["RFC7946=YES", "COORDINATE_PRECISION=9"];
        let layer = dataset.create_layer(LayerOptions {
            name: "contours",
            srs: crs,
            ty: OGRwkbGeometryType::wkbLineString25D,
            options: (self == LineFile::GeoJson).then_some(&precise),
        })?;
        FieldDefn::new(HEIGHT, OGRFieldType::OFTReal)?.add_to_layer(&layer)?;
        let field = layer.defn().field_index(HEIGHT)?;
        let mut count = 0;
        let mut converted = Vec::new();
        draw_all(&mut |height, points| {
            converted.clear();
            converted.extend_from_slice(points);
            if let Some(conversion) = conversion {
                conversion.convert(&mut converted);
                let is_real = |point: &(f64, f64)| point.0.is_finite() && point.1.is_finite();
                if !converted.iter().all(is_real) {
                    return Err(Error::new(
                        "some lines have no longitude and latitude: choose a Shapefile or DXF",
                    ));
                }
            }
            let mut line = Geometry::empty(OGRwkbGeometryType::wkbLineString25D)?;
            // From the last one on, so that the memory for all of them is there at once.
            for (index, &(x, y)) in converted.iter().enumerate().rev() {
                line.set_point(index, (x, y, height));
            }
            let mut feature = Feature::new(layer.defn())?;
            feature.set_field_double(field, height)?;
            feature.set_geometry(line)?;
            let written = feature.create(&layer);
            written.map_err(|error| engine::failure().unwrap_or_else(|| error.into()))?;
            count += 1;
            Ok(())
        })?;
        dataset.close()?;
        // Not every driver reports that the disk is full.
        engine::failure().map_or(Ok(count), Err)
    }

    /// Reads every line.
    fn count(self, file: &Path, look: &dyn Fn() -> Result<()>) -> Result<usize> {
        engine::forget_error();
        let options = DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_READONLY | GdalOpenFlags::GDAL_OF_VECTOR,
            allowed_drivers: Some(&[self.driver()]),
            ..Default::default()
        };
        let count = Dataset::open_ex(file, options).map(|dataset| {
            let mut count = 0;
            if let Ok(mut layer) = dataset.layer(0) {
                for _ in layer.features() {
                    count += 1;
                    if count % 1000 == 0 {
                        look()?;
                    }
                }
            }
            Ok(count)
        });
        match (count, engine::failure()) {
            (Ok(Err(stopped)), _) => Err(stopped),
            (_, Some(error)) => Err(error.context("the new file cannot be read back")),
            (count, None) => count?,
        }
    }
}

/// Writes a drawing. GDAL makes everything in it but the lines: on Windows it would hand each of their numbers to the system
/// on its own, which takes minutes for a large surface.
fn draw_dxf(
    file: &Path,
    crs: Option<&SpatialRef>,
    draw_all: impl FnOnce(Draw) -> Result<()>,
) -> Result<usize> {
    let failed = |error: io::Error| Error::new(error.to_string());
    // Beside the new file, in a folder that goes when it is finished.
    let aside = file.with_file_name("LINES");
    let mut lines = BufWriter::new(File::create(&aside).map_err(failed)?);
    // A micrometre, or less than a tenth of a millimetre where the units can be degrees.
    let decimals = match crs.is_some_and(|crs| !crs.is_geographic()) {
        true => 6,
        false => 9,
    };
    let mut count: u32 = 0;
    let mut west_south = (f64::INFINITY, f64::INFINITY);
    let mut east_north = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    draw_all(&mut |height, points| {
        for &(x, y) in points {
            west_south = (west_south.0.min(x), west_south.1.min(y));
            east_north = (east_north.0.max(x), east_north.1.max(y));
        }
        // A ring is closed by what is said about it, and not by a point that is there twice.
        let is_ring = points.len() > 2 && points.first() == points.last();
        let points = &points[..points.len() - usize::from(is_ring)];
        let handle = FIRST_HANDLE + count;
        count += 1;
        let mut write = || {
            write!(
                lines,
                "  0\nLWPOLYLINE\n  5\n{handle:X}\n100\nAcDbEntity\n  8\n{DXF_LAYER}\n100\nAcDbPolyline\n 70\n{}\n 90\n{}\n 38\n{}\n",
                u8::from(is_ring),
                points.len(),
                plain(height),
            )?;
            for (x, y) in points {
                write!(lines, " 10\n{x:.decimals$}\n 20\n{y:.decimals$}\n")?;
            }
            Ok(())
        };
        write().map_err(failed)
    })?;
    lines.flush().map_err(failed)?;
    drop(lines);
    if count == 0 {
        File::create(file).map_err(failed)?;
        return Ok(0);
    }
    let around = [west_south, east_north];
    let frame = frame_of_dxf(&file.with_file_name("FRAME.dxf"), crs, around, count)?;
    let start = "  0\nLWPOLYLINE\n";
    let end = "  0\nENDSEC\n";
    let parts = frame.split_once(start).and_then(|(before, rest)| {
        let (_, after) = rest.split_once(end)?;
        Some((before, after))
    });
    let (before, after) =
        parts.ok_or_else(|| Error::new("GDAL makes drawings in another way now"))?;
    let write = || {
        let mut drawing = File::create(file)?;
        drawing.write_all(before.as_bytes())?;
        io::copy(&mut File::open(&aside)?, &mut drawing)?;
        drawing.write_all(end.as_bytes())?;
        drawing.write_all(after.as_bytes())?;
        fs::remove_file(&aside)
    };
    write().map_err(failed)?;
    Ok(count as usize)
}

/// A drawing with one line from the first corner of all lines to the other one, and a number above those of all `count` lines.
fn frame_of_dxf(
    file: &Path,
    crs: Option<&SpatialRef>,
    around: [(f64, f64); 2],
    count: u32,
) -> Result<String> {
    engine::forget_error();
    let failed = |error: io::Error| Error::new(error.to_string());
    let mut options = RasterCreationOptions::new();
    for (name, text) in [
        ("HEADER", gdal_src::DXF_HEADER),
        ("TRAILER", gdal_src::DXF_TRAILER),
    ] {
        let part = file.with_file_name(name);
        fs::write(&part, text).map_err(failed)?;
        options.set_name_value(name, &part.to_string_lossy())?;
    }
    let (unit, system) = drawing_units(crs);
    options.set_name_value("INSUNITS", unit)?;
    options.set_name_value("MEASUREMENT", system)?;
    let mut dataset = DriverManager::get_driver_by_name(LineFile::Dxf.driver())?
        .create_with_band_type_with_options::<u8, _>(file, 0, 0, 0, &options)
        .map_err(|error| engine::failure().unwrap_or_else(|| error.into()))?;
    let layer = dataset.create_layer(LayerOptions {
        name: "contours",
        srs: crs,
        ty: OGRwkbGeometryType::wkbLineString,
        options: None,
    })?;
    let mut line = Geometry::empty(OGRwkbGeometryType::wkbLineString)?;
    for (index, (x, y)) in around.into_iter().enumerate() {
        line.set_point_2d(index, (x, y));
    }
    let mut feature = Feature::new(layer.defn())?;
    feature.set_field_string(layer.defn().field_index("Layer")?, DXF_LAYER)?;
    // SAFETY: the handle belongs to `feature`.
    let numbered =
        unsafe { gdal_sys::OGR_F_SetFID(feature.c_feature(), i64::from(FIRST_HANDLE + count)) };
    if numbered != gdal_sys::OGRErr::OGRERR_NONE {
        return Err(Error::new("a line of the drawing cannot be numbered"));
    }
    feature.set_geometry(line)?;
    let written = feature.create(&layer);
    written.map_err(|error| engine::failure().unwrap_or_else(|| error.into()))?;
    drop(feature);
    dataset.close()?;
    if let Some(error) = engine::failure() {
        return Err(error);
    }
    fs::read_to_string(file).map_err(failed)
}

/// Without what calculating has added in the last digits: 0.3 and not 0.30000000000000004.
fn plain(height: f64) -> f64 {
    format!("{height:.14e}").parse().unwrap_or(height)
}

/// What a drawing calls the units of these coordinates, and the system that they belong to. GDAL knows only those of
/// projected systems, and would call all others inches.
fn drawing_units(crs: Option<&SpatialRef>) -> (&'static str, &'static str) {
    let Some(crs) = crs.filter(|crs| !crs.is_geographic()) else {
        return ("UNITLESS", "METRIC");
    };
    let metres = crs.linear_units();
    [
        (1.0, ("METERS", "METRIC")),
        (0.01, ("CENTIMETERS", "METRIC")),
        (0.001, ("MILLIMETERS", "METRIC")),
        (0.3048, ("FEET", "IMPERIAL")),
        (1200.0 / 3937.0, ("US_SURVEY_FEET", "IMPERIAL")),
    ]
    .into_iter()
    .find(|(known, _)| (known - metres).abs() < 1e-9)
    .map_or(("UNITLESS", "METRIC"), |(_, names)| names)
}
