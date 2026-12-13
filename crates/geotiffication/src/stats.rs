use std::error::Error;
use std::fmt::Write as _;
use std::path::Path;

use geotiffication_core::{Raster, Statistics};
use serde_json::{Value, json};

use crate::output::{self, number};
use crate::progress::Progress;

pub fn run(file: &Path, json: bool) -> Result<(), Box<dyn Error>> {
    let raster = Raster::open(file)?;
    let count = raster.info().bands.len();
    let mut bands = Vec::new();
    {
        let mut progress = Progress::new("Reading");
        for band in 1..=count {
            bands.push(raster.statistics(band, &mut |done| {
                progress.update(((band - 1) as f64 + done) / count as f64)
            })?);
        }
    }
    if json {
        output::print_json(&json!({
            "file": raster.info().path.display().to_string(),
            "bands": bands.iter().map(as_json).collect::<Vec<_>>(),
        }))
    } else {
        output::print(&describe(&bands, raster.info().opacity_band))
    }
}

/// The names are documented in docs/command-line.md: scripts depend on them.
fn as_json(band: &Statistics) -> Value {
    let value =
        |pick: fn(&geotiffication_core::Values) -> f64| band.values.as_ref().map(pick).map(number);
    json!({
        "pixels": band.pixels,
        "pixels_with_data": band.pixels_with_data,
        "lowest": value(|values| values.lowest),
        "highest": value(|values| values.highest),
        "mean": value(|values| values.mean),
        "standard_deviation": value(|values| values.standard_deviation),
    })
}

fn describe(bands: &[Statistics], opacity_band: Option<usize>) -> String {
    let mut text = String::new();
    let mut line = |label: &str, value: String| {
        writeln!(text, "{label:<22}{value}").expect("a String takes any text")
    };
    for (index, band) in bands.iter().enumerate() {
        let note = match opacity_band == Some(index + 1) {
            true => "opacity",
            false => "",
        };
        line(&format!("Band {}", index + 1), note.into());
        let share = band.pixels_with_data as f64 / band.pixels.max(1) as f64 * 100.0;
        line(
            "  Pixels with data",
            format!("{} of {} ({share:.2}%)", band.pixels_with_data, band.pixels),
        );
        if let Some(values) = &band.values {
            line("  Lowest", values.lowest.to_string());
            line("  Highest", values.highest.to_string());
            line("  Mean", values.mean.to_string());
            line(
                "  Standard deviation",
                values.standard_deviation.to_string(),
            );
        }
    }
    // A label without a value would end in spaces.
    text.lines()
        .map(|line| line.trim_end().to_owned() + "\n")
        .collect()
}
