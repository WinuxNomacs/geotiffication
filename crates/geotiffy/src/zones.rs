//! The commands that sum up parts of a file: zones, and volumes.

use std::error::Error;
use std::fmt::Write as _;
use std::path::PathBuf;

use clap::{Args, ValueEnum};
use geotiffy_core::{Base, Crs, Outlines, Raster, Rim, Values, Volumes, ZoneName, Zoned, Zones};
use serde_json::{Value, json};

use crate::convert::{epsg, wrong};
use crate::output::{self, number};
use crate::profile::Corners;
use crate::progress::Progress;

#[derive(Args)]
pub struct Zoning {
    file: PathBuf,
    /// A GeoJSON file or a Shapefile whose polygons are the zones
    #[arg(long, value_name = "FILE", required_unless_present = "zones")]
    polygons: Option<PathBuf>,
    /// The column of that file that names the zones. Without it they have numbers
    #[arg(
        long,
        value_name = "COLUMN",
        requires = "polygons",
        conflicts_with = "zones"
    )]
    name: Option<String>,
    /// A file in which the pixels of a zone have the same value
    #[arg(long, value_name = "FILE", conflicts_with = "polygons")]
    zones: Option<PathBuf>,
    /// The band of that file, counted from 1
    #[arg(
        long,
        value_name = "BAND",
        default_value_t = 1,
        requires = "zones",
        conflicts_with = "polygons"
    )]
    zones_band: usize,
    /// The band to sum up, counted from 1
    #[arg(long, default_value_t = 1)]
    band: usize,
    #[command(flatten)]
    form: Form,
}

#[derive(Args)]
struct Form {
    /// Print JSON, for scripts
    #[arg(long)]
    json: bool,
    /// Print a table with commas, for spreadsheets
    #[arg(long, conflicts_with = "json")]
    csv: bool,
}

#[derive(Args)]
#[group(id = "what", required = true, multiple = false, args = ["level", "base", "against"])]
pub struct Measuring {
    /// The surface
    file: PathBuf,
    /// Compare with this height, in the unit of the surface
    #[arg(long, value_name = "HEIGHT", allow_hyphen_values = true)]
    level: Option<f64>,
    /// Compare with a base that follows from the heights along the outline
    #[arg(long)]
    base: Option<Along>,
    /// Compare with another surface, such as the ground or an earlier survey
    #[arg(long, value_name = "FILE")]
    against: Option<PathBuf>,
    /// The band of that file, counted from 1
    #[arg(
        long,
        value_name = "BAND",
        default_value_t = 1,
        requires = "against",
        conflicts_with_all = ["level", "base"]
    )]
    against_band: usize,
    /// Only inside the polygons of a GeoJSON file or a Shapefile, each on its own
    #[arg(long, value_name = "FILE")]
    polygons: Option<PathBuf>,
    /// The column of that file that names the polygons. Without it they have numbers
    #[arg(
        long,
        value_name = "COLUMN",
        requires = "polygons",
        conflicts_with = "outline"
    )]
    name: Option<String>,
    /// Only inside this outline: its corners, each as easting and northing, or longitude and latitude
    #[arg(
        long,
        value_name = "X,Y,X,Y...",
        conflicts_with = "polygons",
        allow_hyphen_values = true
    )]
    outline: Option<Corners>,
    /// The EPSG code of the coordinate system that the outline is given in, if it is another than that of the file
    #[arg(
        long,
        value_name = "EPSG",
        value_parser = epsg,
        requires = "outline",
        conflicts_with = "polygons"
    )]
    outline_crs: Option<u32>,
    /// The band of the surface, counted from 1
    #[arg(long, default_value_t = 1)]
    band: usize,
    #[command(flatten)]
    form: Form,
}

#[derive(Clone, Copy, ValueEnum)]
enum Along {
    /// The tilted plane that comes closest to them, as under a pile on a slope
    Plane,
    /// The lowest of them
    Lowest,
    /// Their mean
    Mean,
}

pub fn zones(arguments: &Zoning) -> Result<(), Box<dyn Error>> {
    let raster = Raster::open(&arguments.file)?;
    let outlines = (arguments.polygons.as_ref())
        .map(|file| Outlines::load(file, arguments.name.as_deref()))
        .transpose()?;
    let other = arguments.zones.as_ref().map(Raster::open).transpose()?;
    let zones = match (&outlines, &other) {
        (Some(outlines), _) => Zones::Outlines(outlines),
        (None, Some(raster)) => Zones::Values {
            raster,
            band: arguments.zones_band,
        },
        (None, None) => unreachable!("clap asks for one of them"),
    };
    let zoned = {
        let mut progress = Progress::new("Reading");
        raster.zones(arguments.band, &zones, &mut |done| progress.update(done))?
    };
    if arguments.form.csv {
        return output::print(&zoned.table().csv());
    }
    let unit = raster.info().bands[arguments.band - 1].unit.as_deref();
    if arguments.form.json {
        return output::print_json(&json!({
            "file": raster.info().path.display().to_string(),
            "band": arguments.band,
            "unit": unit,
            "area_in_square_metres": zoned.in_metres,
            "zones": zones_as_json(&zoned),
        }));
    }
    output::print(&describe_zones(&zoned))
}

/// The names are documented in docs/command-line.md: scripts depend on them.
fn zones_as_json(zoned: &Zoned) -> Vec<Value> {
    (zoned.zones.iter())
        .map(|zone| {
            let value = |pick: fn(&Values) -> f64| zone.values.as_ref().map(pick).map(number);
            json!({
                "zone": match &zone.name {
                    ZoneName::Text(name) => name.as_str().into(),
                    ZoneName::Value(value) => number(*value),
                },
                "pixels": zone.pixels,
                "area": zone.area,
                "area_without_data": zone.area_without_data,
                "sum": number(zone.sum),
                "mean": value(|values| values.mean),
                "lowest": value(|values| values.lowest),
                "highest": value(|values| values.highest),
                "standard_deviation": value(|values| values.standard_deviation),
                "most_common": zone.most_common.map(number),
            })
        })
        .collect()
}

fn describe_zones(zoned: &Zoned) -> String {
    let area = match zoned.in_metres {
        true => "Square metres",
        false => "Square units",
    };
    let mut rows = vec![["Zone", "Pixels", area, "Mean", "Lowest", "Highest"].map(str::to_owned)];
    rows.extend(zoned.zones.iter().map(|zone| {
        let value = |pick: fn(&Values) -> f64| {
            let value = zone.values.as_ref().map(pick);
            value.map_or_else(|| "no data".into(), |value| value.to_string())
        };
        [
            zone.name.to_string(),
            zone.pixels.to_string(),
            format!("{:.3}", zone.area),
            value(|values| values.mean),
            value(|values| values.lowest),
            value(|values| values.highest),
        ]
    }));
    let widths: [usize; 6] = std::array::from_fn(|column| {
        let lengths = rows.iter().map(|row| row[column].chars().count());
        lengths.max().unwrap_or_default()
    });
    let mut text = String::new();
    for row in rows {
        let mut line = String::new();
        for (cell, width) in row.iter().zip(widths) {
            write!(line, "{cell:<width$}  ").expect("a String takes any text");
        }
        text += line.trim_end();
        text.push('\n');
    }
    text
}

pub fn volume(arguments: &Measuring) -> Result<(), Box<dyn Error>> {
    let outline_of = |corners: &Corners| match corners.0.len() {
        0..3 => wrong("--outline takes three corners or more"),
        _ => vec![corners.0.clone()],
    };
    let outline = arguments.outline.as_ref().map(outline_of);
    if arguments.base.is_some() && outline.is_none() && arguments.polygons.is_none() {
        wrong("--base needs --outline or --polygons: it follows from the heights along them");
    }
    let raster = Raster::open(&arguments.file)?;
    let outlines = match (&arguments.polygons, outline) {
        (Some(file), _) => Some(Outlines::load(file, arguments.name.as_deref())?),
        (None, Some(polygon)) => {
            let crs = arguments.outline_crs.map(Crs::from_epsg).transpose()?;
            Some(Outlines::one(polygon, crs))
        }
        (None, None) => None,
    };
    let other = arguments.against.as_ref().map(Raster::open).transpose()?;
    let base = match (arguments.level, arguments.base, &other) {
        (Some(level), ..) => Base::Level(level),
        (None, Some(along), _) => Base::Rim(match along {
            Along::Plane => Rim::Plane,
            Along::Lowest => Rim::Lowest,
            Along::Mean => Rim::Mean,
        }),
        (None, None, Some(raster)) => Base::Raster {
            raster,
            band: arguments.against_band,
        },
        (None, None, None) => unreachable!("clap asks for one of them"),
    };
    let found = {
        let mut progress = Progress::new("Reading");
        raster.volumes(arguments.band, outlines.as_ref(), &base, &mut |done| {
            progress.update(done)
        })?
    };
    if arguments.form.csv {
        return output::print(&found.table().csv());
    }
    let unit = raster.info().bands[arguments.band - 1].unit.as_deref();
    if arguments.form.json {
        return output::print_json(&json!({
            "file": raster.info().path.display().to_string(),
            "band": arguments.band,
            "unit": unit,
            "in_metres": found.in_metres,
            "volumes": volumes_as_json(&found),
        }));
    }
    output::print(&describe_volumes(&found, unit))
}

/// The names are documented in docs/command-line.md: scripts depend on them.
fn volumes_as_json(found: &Volumes) -> Vec<Value> {
    (found.volumes.iter())
        .map(|volume| {
            json!({
                "outline": volume.name,
                "above": number(volume.above),
                "below": number(volume.below),
                "net": number(volume.net()),
                "area": volume.area,
                "area_without_data": volume.area_without_data,
                "base_lowest": volume.base.map(|base| number(base.0)),
                "base_highest": volume.base.map(|base| number(base.1)),
                "outline_with_data": volume.rim_with_data,
            })
        })
        .collect()
}

fn describe_volumes(found: &Volumes, unit: Option<&str>) -> String {
    let (cubic, square) = match found.in_metres {
        true => ("m³", "m²"),
        false => ("cubic units", "square units"),
    };
    let unit = unit.map(|unit| format!(" {unit}")).unwrap_or_default();
    let mut text = String::new();
    let mut line = |label: &str, value: String| {
        writeln!(text, "{label:<21} {value}").expect("a String takes any text")
    };
    for volume in &found.volumes {
        if let Some(name) = volume.name.as_ref().filter(|_| found.volumes.len() > 1) {
            line("Outline", name.clone());
        }
        line("Above the base", format!("{:.3} {cubic}", volume.above));
        line("Below the base", format!("{:.3} {cubic}", volume.below));
        line("Net", format!("{:.3} {cubic}", volume.net()));
        line("Area", format!("{:.3} {square}", volume.area));
        line(
            "Area without data",
            format!("{:.3} {square}", volume.area_without_data),
        );
        if let Some((low, high)) = volume.base {
            let base = match low == high {
                true => format!("{low}{unit}"),
                false => format!("{low} to {high}{unit}"),
            };
            line("Base", base);
        }
        if let Some(share) = volume.rim_with_data {
            line("Outline with data", format!("{:.2}%", share * 100.0));
        }
    }
    text
}
