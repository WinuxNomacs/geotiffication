use std::error::Error;
use std::fmt::Write as _;
use std::path::PathBuf;

use clap::Args;
use geotiffy_core::{Crs, PlacedRaster, Profile, Raster, Ruler};
use serde_json::{Value, json};

use crate::convert::epsg;
use crate::output::{self, number};

#[derive(Args)]
pub struct Arguments {
    file: PathBuf,
    /// The corners of the line, each as easting and northing, or longitude and latitude
    #[arg(
        long,
        value_name = "X,Y,X,Y...",
        required = true,
        allow_hyphen_values = true
    )]
    line: Corners,
    /// The EPSG code of the coordinate system that the line is given in, if it is another than that of the file
    #[arg(long, value_name = "EPSG", value_parser = epsg)]
    line_crs: Option<u32>,
    /// The band to look at, counted from 1
    #[arg(long, default_value_t = 1)]
    band: usize,
    /// Print JSON, for scripts
    #[arg(long)]
    json: bool,
    /// Print a table with commas, for spreadsheets
    #[arg(long, conflicts_with = "json")]
    csv: bool,
}

#[derive(Debug, Clone)]
pub struct Corners(pub Vec<(f64, f64)>);

impl std::str::FromStr for Corners {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let numbers: Result<Vec<f64>, _> =
            text.split(',').map(|part| part.trim().parse()).collect();
        let numbers = numbers.ok().filter(|numbers| {
            numbers.len() >= 4 && numbers.len() % 2 == 0 && numbers.iter().all(|it| it.is_finite())
        });
        let pairs = numbers.map(|numbers| {
            let pairs = numbers.as_chunks::<2>().0.iter();
            pairs.map(|&[x, y]| (x, y)).collect()
        });
        (pairs.map(Corners))
            .ok_or_else(|| "it takes two numbers for each corner, with commas between all".into())
    }
}

pub fn run(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let raster = Raster::open(&arguments.file)?;
    let map = match arguments.line_crs {
        Some(_) if raster.info().crs.is_none() => {
            return Err(
                "the file names no coordinate system, so the line cannot be converted to it".into(),
            );
        }
        Some(code) => Some(Crs::from_epsg(code)?),
        None => raster.info().crs.clone(),
    };
    let path = raster.info().path.display().to_string();
    let placed = PlacedRaster::new(raster, map.as_ref())?;
    let ruler = Ruler::new(map.as_ref())?;
    let profile = Profile::along(&arguments.line.0, &ruler, placed.shorter_side())?;
    let found = placed.values_along(&profile, arguments.band)?;
    if arguments.csv {
        return output::print(&profile.table(&[("value", &found.values)]).csv());
    }
    let points = profile.points.iter().zip(&found.values);
    if arguments.json {
        // The names are documented in docs/command-line.md: scripts depend on them.
        let points = points.map(|(point, value)| {
            json!({
                "distance": point.distance,
                "x": point.place.0,
                "y": point.place.1,
                "value": value.map(number),
            })
        });
        return output::print_json(&json!({
            "file": path,
            "band": arguments.band,
            "unit": found.unit,
            "distance_in_metres": profile.in_metres,
            "points": points.collect::<Vec<Value>>(),
        }));
    }
    let distance = if profile.in_metres { "Metres" } else { "Units" };
    let mut text = format!("{distance:<16}Value\n");
    for (point, value) in points {
        let value = match (value, &found.unit) {
            (None, _) => "no data".into(),
            (Some(value), None) => value.to_string(),
            (Some(value), Some(unit)) => format!("{value} {unit}"),
        };
        writeln!(text, "{:<16.3}{value}", point.distance).expect("a String takes any text");
    }
    output::print(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_pairs_of_numbers() {
        let parse = |text: &str| text.parse::<Corners>().map(|corners| corners.0);
        assert_eq!(parse("-1, 2,3.5,4"), Ok(vec![(-1.0, 2.0), (3.5, 4.0)]));
        for wrong in ["", "1,2", "1,2,3", "1,2,3,x", "1,2,3,NaN"] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }
}
