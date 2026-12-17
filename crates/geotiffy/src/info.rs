use std::error::Error;
use std::fmt::Write as _;
use std::path::Path;

use geotiffy_core::{Crs, Description, Features, Holds, Raster, RasterInfo, VectorInfo};
use serde_json::{Map, Value, json};

use crate::output::{self, number};
use crate::progress::Progress;

pub fn run(file: &Path, json: bool) -> Result<(), Box<dyn Error>> {
    if Features::is_named_so(file) {
        let features = {
            let mut progress = Progress::new("Reading");
            Features::open(file, &mut |done| progress.update(done))?
        };
        return match json {
            true => output::print_json(&vector_as_json(features.info())),
            false => output::print(&describe_vector(features.info())),
        };
    }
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
        "crs": crs_as_json(info.crs.as_ref()),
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

fn crs_as_json(crs: Option<&Crs>) -> Value {
    crs.map_or(
        Value::Null,
        |crs| json!({ "name": crs.name, "epsg": crs.epsg }),
    )
}

fn crs_text(crs: Option<&Crs>) -> String {
    match crs {
        Some(Crs {
            name,
            epsg: Some(code),
            ..
        }) => format!("{name} (EPSG:{code})"),
        Some(crs) => crs.name.clone(),
        None => "none".into(),
    }
}

/// The names are documented in docs/command-line.md, as those for rasters.
fn vector_as_json(info: &VectorInfo) -> Value {
    let columns = info.columns.iter().map(|column| {
        json!({
            "name": column.name,
            "type": match column.holds {
                Holds::Text => "text",
                Holds::Whole => "whole number",
                Holds::Number => "number",
            },
        })
    });
    json!({
        "file": info.path.display().to_string(),
        "format": info.format,
        "file_size": info.file_size,
        "crs": crs_as_json(info.crs.as_ref()),
        "extent": info.extent.map(|extent| json!({
            "west": number(extent.west),
            "south": number(extent.south),
            "east": number(extent.east),
            "north": number(extent.north),
        })),
        "features": info.features,
        "points": info.points,
        "lines": info.lines,
        "polygons": info.polygons,
        "without_place": info.without_place,
        "corners": info.corners,
        "heights": info.heights.map(|(lowest, highest)| json!({
            "lowest": number(lowest),
            "highest": number(highest),
        })),
        "columns": columns.collect::<Vec<_>>(),
    })
}

fn describe_vector(info: &VectorInfo) -> String {
    let mut text = String::new();
    let mut line = |label: &str, value: String| {
        writeln!(text, "{label:<14}{value}").expect("a String takes any text")
    };

    line("File", info.path.display().to_string());
    line("Kind", info.format.into());
    line("Size", format!("{} bytes", info.file_size));
    line("CRS", crs_text(info.crs.as_ref()));
    line("Features", info.features.to_string());
    for (label, count) in [
        ("  Points", info.points),
        ("  Lines", info.lines),
        ("  Polygons", info.polygons),
        ("  Nowhere", info.without_place),
    ] {
        if count > 0 {
            line(label, count.to_string());
        }
    }
    line("Corners", info.corners.to_string());
    if let Some(extent) = info.extent {
        line("West, east", format!("{}, {}", extent.west, extent.east));
        line(
            "South, north",
            format!("{}, {}", extent.south, extent.north),
        );
    }
    if let Some((lowest, highest)) = info.heights {
        line("Heights", format!("{lowest} to {highest}"));
    }
    for (index, column) in info.columns.iter().enumerate() {
        let holds = match column.holds {
            Holds::Text => "text",
            Holds::Whole => "whole numbers",
            Holds::Number => "numbers",
        };
        line(
            &format!("Column {}", index + 1),
            format!("{}, {holds}", column.name),
        );
    }
    text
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
    line("CRS", crs_text(info.crs.as_ref()));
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
