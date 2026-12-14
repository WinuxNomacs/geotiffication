use std::error::Error;
use std::fmt::Write as _;
use std::path::PathBuf;

use clap::Args;
use geotiffy_core::{Counted, Histogram, Range, Raster, Statistics};
use serde_json::{Value, json};

use crate::output::{self, number};
use crate::progress::Progress;

#[derive(Args)]
pub struct Arguments {
    file: PathBuf,
    /// Also count the pixels in this many equal steps from the lowest value to the highest
    #[arg(long, value_name = "STEPS", value_parser = clap::value_parser!(u32).range(1..=65_536))]
    histogram: Option<u32>,
    /// Also count the pixels of each value, and how much ground they cover
    #[arg(long)]
    values: bool,
    /// Print JSON, for scripts
    #[arg(long)]
    json: bool,
}

/// What is known about one band. The last two only when they were asked for.
struct Band {
    statistics: Statistics,
    /// `None` inside when there is no data.
    histogram: Option<Option<Histogram>>,
    counted: Option<Counted>,
}

pub fn run(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let raster = Raster::open(&arguments.file)?;
    let count = raster.info().bands.len();
    let mut bands = Vec::new();
    {
        let mut progress = Progress::new("Reading");
        let passes = 1 + usize::from(arguments.histogram.is_some()) + usize::from(arguments.values);
        for band in 1..=count {
            let mut pass = (band - 1) * passes;
            let mut update = |done: f64| {
                let progress = progress.update((pass as f64 + done) / (count * passes) as f64);
                // The next number begins where this pass ends.
                pass += usize::from(done >= 1.0);
                progress
            };
            let statistics = raster.statistics(band, &mut update)?;
            let histogram = (arguments.histogram)
                .map(|steps| {
                    let values = statistics.values.as_ref();
                    let range = values.and_then(|it| Range::new(it.lowest, it.highest));
                    range
                        .map(|range| raster.histogram(band, range, steps as usize, &mut update))
                        .transpose()
                })
                .transpose()?;
            let counted = match arguments.values {
                true => Some(raster.count_values(band, &mut update)?),
                false => None,
            };
            bands.push(Band {
                statistics,
                histogram,
                counted,
            });
        }
    }
    if arguments.json {
        output::print_json(&json!({
            "file": raster.info().path.display().to_string(),
            "bands": bands.iter().map(as_json).collect::<Vec<_>>(),
        }))
    } else {
        output::print(&describe(&bands, raster.info().opacity_band))
    }
}

/// The names are documented in docs/command-line.md: scripts depend on them.
fn as_json(
    Band {
        statistics: band,
        histogram,
        counted,
    }: &Band,
) -> Value {
    let value =
        |pick: fn(&geotiffy_core::Values) -> f64| band.values.as_ref().map(pick).map(number);
    let mut json = json!({
        "pixels": band.pixels,
        "pixels_with_data": band.pixels_with_data,
        "lowest": value(|values| values.lowest),
        "highest": value(|values| values.highest),
        "mean": value(|values| values.mean),
        "standard_deviation": value(|values| values.standard_deviation),
    });
    if let Some(histogram) = histogram {
        json["histogram"] = match histogram {
            None => Value::Null,
            Some(histogram) => json!({
                "edges": (0..=histogram.counts.len()).map(|it| histogram.edge(it)).collect::<Vec<_>>(),
                "pixels": histogram.counts,
            }),
        };
    }
    if let Some(counted) = counted {
        let values = counted
            .values
            .iter()
            .map(|it| json!({ "value": number(it.value), "pixels": it.pixels, "area": it.area }));
        json["values"] = values.collect();
        json["area_in_square_metres"] = counted.in_metres.into();
    }
    json
}

fn describe(bands: &[Band], opacity_band: Option<usize>) -> String {
    let mut text = String::new();
    let mut line = |label: &str, value: String| {
        writeln!(text, "{label:<21} {value}").expect("a String takes any text")
    };
    for (index, all) in bands.iter().enumerate() {
        let band = &all.statistics;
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
        if let Some(Some(histogram)) = &all.histogram {
            line("  Values from", "Pixels".into());
            for (step, count) in histogram.counts.iter().enumerate() {
                line(&format!("  {}", histogram.edge(step)), count.to_string());
            }
        }
        if let Some(counted) = &all.counted {
            let area = match counted.in_metres {
                true => "Square metres",
                false => "Square units of the file",
            };
            line("  Value", format!("{:<16}{area}", "Pixels"));
            for value in &counted.values {
                let numbers = format!("{:<16}{:.3}", value.pixels, value.area);
                line(&format!("  {}", value.value), numbers);
            }
        }
    }
    // A label without a value would end in spaces.
    text.lines()
        .map(|line| line.trim_end().to_owned() + "\n")
        .collect()
}
