use std::error::Error;
use std::fmt::Write as _;
use std::path::Path;

use geotiffy_core::{Description, Raster, RasterInfo};
use serde_json::{Map, Value, json};

use crate::output::{self, number};

pub fn run(file: &Path, json: bool) -> Result<(), Box<dyn Error>> {
    let raster = Raster::open(file)?;
    if json {
        output::print_json(&as_json(raster.info(), &raster.description()?))
    } else {
        output::print(&describe(raster.info()))
    }
}

/// The names are documented in docs/command-line.md: scripts depend on them.
fn as_json(info: &RasterInfo, description: &Description) -> Value {
    let metadata: Map<String, Value> = (description.metadata.iter())
        .map(|(name, text)| (name.clone(), text.as_str().into()))
        .collect();
    let accuracy = info.accuracy_of_centre();
    let bands: Vec<Value> = info
        .bands
        .iter()
        .enumerate()
        .map(|(index, band)| {
            json!({
                "type": band.data_type,
                "name": band.name,
                "unit": band.unit,
                "scale": number(band.conversion.0),
                "offset": number(band.conversion.1),
                "nodata": band.nodata.map(number),
                "block_width": band.block_size.0,
                "block_height": band.block_size.1,
                "overviews": band.overviews,
                "opacity": info.opacity_band == Some(index + 1),
            })
        })
        .collect();
    json!({
        "file": info.path.display().to_string(),
        "format": info.format,
        "file_size": info.file_size,
        "width": info.width,
        "height": info.height,
        "compression": info.compression,
        "crs": info.crs.as_ref().map(|crs| json!({ "name": crs.name, "epsg": crs.epsg })),
        "placement": info.placement.map(|place| json!({
            "west": number(place.west),
            "south": number(place.south),
            "east": number(place.east),
            "north": number(place.north),
            "pixel_width": number(place.pixel_width),
            "pixel_height": number(place.pixel_height),
            "centre": place.centre.map(|(longitude, latitude)| json!({
                "longitude": number(longitude),
                "latitude": number(latitude),
                "accuracy": accuracy.as_ref().and_then(|accuracy| accuracy.metres),
                "missing_grid": (accuracy.as_ref())
                    .and_then(|accuracy| accuracy.missing.as_ref())
                    .map(|grid| json!({ "name": grid.name, "accuracy": grid.metres })),
            })),
        })),
        "bands": bands,
        "mask": info.has_mask,
        "metadata": metadata,
    })
}

fn describe(info: &RasterInfo) -> String {
    let mut text = String::new();
    let mut line = |label: &str, value: String| {
        writeln!(text, "{label:<14}{value}").expect("a String takes any text")
    };

    line("File", info.path.display().to_string());
    line("Kind", info.format.into());
    line(
        "Size",
        format!(
            "{} x {} pixels, {} bytes",
            info.width, info.height, info.file_size
        ),
    );
    line(
        "Compression",
        info.compression.clone().unwrap_or_else(|| "none".into()),
    );
    line(
        "CRS",
        match &info.crs {
            Some(crs) => match crs.epsg {
                Some(code) => format!("{} (EPSG:{code})", crs.name),
                None => crs.name.clone(),
            },
            None => "none".into(),
        },
    );
    if let Some(place) = info.placement {
        line(
            "Pixel size",
            format!("{} x {}", place.pixel_width, place.pixel_height),
        );
        line("West, east", format!("{}, {}", place.west, place.east));
        line("South, north", format!("{}, {}", place.south, place.north));
        if let Some((longitude, latitude)) = place.centre {
            line(
                "Centre",
                format!("longitude {longitude:.6}, latitude {latitude:.6}"),
            );
            if let Some(accuracy) = info.accuracy_of_centre().filter(|it| !it.is_exact()) {
                line("", accuracy.to_string());
            }
        }
    }
    for (index, band) in info.bands.iter().enumerate() {
        let (width, height) = band.block_size;
        let mut value = format!("{}, blocks of {width} x {height}", band.data_type);
        if let Some(nodata) = band.nodata {
            write!(value, ", nodata {nodata}").expect("a String takes any text");
        }
        if band.conversion != (1.0, 0.0) {
            let (scale, offset) = band.conversion;
            write!(value, ", scale {scale}, offset {offset}").expect("a String takes any text");
        }
        if let Some(unit) = &band.unit {
            write!(value, ", in {unit}").expect("a String takes any text");
        }
        if let Some(name) = &band.name {
            write!(value, ", named {name}").expect("a String takes any text");
        }
        if info.opacity_band == Some(index + 1) {
            value.push_str(", opacity");
        }
        if band.overviews > 0 {
            write!(value, ", {} overviews", band.overviews).expect("a String takes any text");
        }
        line(&format!("Band {}", index + 1), value);
    }
    if info.has_mask {
        line("Mask", "marks pixels without data".into());
    }
    text
}
