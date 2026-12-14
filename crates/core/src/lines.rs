//! Files that hold lines, each at one height.

use std::fs;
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
    /// there are.
    pub(crate) fn write(
        self,
        file: &Path,
        crs: Option<&Crs>,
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
        let count = self.draw(&written, reference.as_ref(), conversion.as_ref(), draw_all)?;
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
        let mut options = RasterCreationOptions::new();
        if self == LineFile::Dxf {
            // Beside the new file, in a folder that goes when it is finished.
            for (name, text) in [
                ("HEADER", gdal_src::DXF_HEADER),
                ("TRAILER", gdal_src::DXF_TRAILER),
            ] {
                let part = file.with_file_name(name);
                fs::write(&part, text).map_err(|error| Error::new(error.to_string()))?;
                options.set_name_value(name, &part.to_string_lossy())?;
            }
            let (unit, system) = drawing_units(crs);
            options.set_name_value("INSUNITS", unit)?;
            options.set_name_value("MEASUREMENT", system)?;
        }
        let mut dataset = DriverManager::get_driver_by_name(self.driver())?
            .create_with_band_type_with_options::<u8, _>(file, 0, 0, 0, &options)
            .map_err(|error| engine::failure().unwrap_or_else(|| error.into()))?;
        // A tenth of a millimetre on the ground.
        let precise = ["RFC7946=YES", "COORDINATE_PRECISION=9"];
        let layer = dataset.create_layer(LayerOptions {
            name: "contours",
            srs: crs,
            ty: OGRwkbGeometryType::wkbLineString25D,
            options: (self == LineFile::GeoJson).then_some(&precise),
        })?;
        let field = match self {
            // It has fields of its own. The height is that of the points.
            LineFile::Dxf => layer.defn().field_index("Layer")?,
            _ => {
                FieldDefn::new(HEIGHT, OGRFieldType::OFTReal)?.add_to_layer(&layer)?;
                layer.defn().field_index(HEIGHT)?
            }
        };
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
            match self {
                LineFile::Dxf => feature.set_field_string(field, DXF_LAYER)?,
                _ => feature.set_field_double(field, height)?,
            }
            feature.set_geometry(line)?;
            let written = feature.create(&layer);
            written.map_err(|error| engine::failure().unwrap_or_else(|| error.into()))?;
            count += 1;
            Ok(())
        })?;
        dataset.close()?;
        // Not every driver reports that the disk is full.
        if let Some(error) = engine::failure() {
            return Err(error);
        }
        match self.count(file)? == count {
            true => Ok(count),
            false => Err(Error::new("the new file does not hold all its lines")),
        }
    }

    /// Reads every line.
    fn count(self, file: &Path) -> Result<usize> {
        let options = DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_READONLY | GdalOpenFlags::GDAL_OF_VECTOR,
            allowed_drivers: Some(&[self.driver()]),
            ..Default::default()
        };
        let count = Dataset::open_ex(file, options).map(|dataset| {
            let layer = dataset.layer(0);
            layer.map_or(0, |mut layer| layer.features().count())
        });
        match (count, engine::failure()) {
            (_, Some(error)) => Err(error.context("the new file cannot be read back")),
            (count, None) => Ok(count?),
        }
    }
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
