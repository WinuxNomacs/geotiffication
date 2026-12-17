use std::error::Error;
use std::fmt::{self, Write as _};
use std::path::PathBuf;

use clap::Args;
use geotiffy_core::{BandInfo, Comparison, Crs, Raster, RasterInfo};
use serde_json::{Value, json};

use crate::output::{self, number};
use crate::progress::Progress;

#[derive(Args)]
pub struct Arguments {
    /// The first file, such as the older one
    first: PathBuf,
    /// The second file. Differences are its values less those of the first
    second: PathBuf,
    /// How far values may lie apart and still be the same, in the unit of the files
    #[arg(long, value_name = "DIFFERENCE", default_value_t = 0.0, value_parser = distance, allow_hyphen_values = true)]
    tolerance: f64,
    /// Print JSON, for scripts
    #[arg(long)]
    json: bool,
}

fn distance(text: &str) -> Result<f64, String> {
    let number = text.parse().ok();
    (number.filter(|it: &f64| it.is_finite() && *it >= 0.0))
        .ok_or_else(|| "it must be a number, 0 or more".into())
}

/// Not a failure. Scripts tell it from one by the exit code.
#[derive(Debug)]
pub struct FilesDiffer;

impl FilesDiffer {
    pub const EXIT_CODE: u8 = 3;
}

impl fmt::Display for FilesDiffer {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("the files differ")
    }
}

impl Error for FilesDiffer {}

pub fn run(arguments: &Arguments) -> Result<(), Box<dyn Error>> {
    let first = Raster::open(&arguments.first)?;
    let second = Raster::open(&arguments.second)?;
    let found = {
        let mut progress = Progress::new("Reading");
        first.compare(&second, arguments.tolerance, &mut |done| {
            progress.update(done)
        })?
    };
    let infos = [first.info(), second.info()];
    if arguments.json {
        output::print_json(&as_json(&found, infos, arguments.tolerance))?;
    } else {
        output::print(&describe(&found, infos, arguments.tolerance))?;
    }
    match found.is_same() {
        true => Ok(()),
        false => Err(FilesDiffer.into()),
    }
}

/// The names are documented in docs/command-line.md: scripts depend on them.
fn as_json(found: &Comparison, [first, second]: [&RasterInfo; 2], tolerance: f64) -> Value {
    let bands = found.bands.iter().enumerate().map(|(index, band)| {
        let differences = band.differences.as_ref();
        let largest = differences.and_then(|it| it.largest);
        json!({
            "band": index + 1,
            "same": band.is_same(),
            "pixels": band.pixels,
            "different": band.different,
            "only_first": band.only_first,
            "only_second": band.only_second,
            "mean": differences.map(|it| number(it.mean)),
            "root_mean_square": differences.map(|it| number(it.root_mean_square)),
            "largest": largest.map(|it| json!({
                "difference": number(it.difference),
                "column": it.column,
                "row": it.row,
                "x": it.place.map(|place| place.0),
                "y": it.place.map(|place| place.1),
            })),
        })
    });
    json!({
        "first": first.path.display().to_string(),
        "second": second.path.display().to_string(),
        "tolerance": tolerance,
        "same": found.is_same(),
        "same_size": found.same_size,
        "same_place": found.same_place,
        "same_crs": found.same_crs,
        "same_number_of_bands": found.same_number_of_bands,
        "obstacle": found.obstacle,
        "resampled": found.is_resampled,
        "bands": bands.collect::<Vec<_>>(),
    })
}

/// For two that differ, although they may read the same.
fn unlike(first: String, second: String, how: &str) -> String {
    match first == second {
        true => format!("{first} in both, but {how}"),
        false => format!("{first} and {second}"),
    }
}

/// One of them when both say the same.
fn both(first: String, second: String) -> String {
    match first == second {
        true => first,
        false => format!("{first} and {second}"),
    }
}

fn place(info: &RasterInfo) -> String {
    match info.placement {
        Some(place) => format!(
            "from {}, {} in pixels of {} x {}",
            place.west, place.north, place.pixel_width, place.pixel_height
        ),
        None => "not known".into(),
    }
}

fn crs(crs: Option<&Crs>) -> String {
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

fn describe(found: &Comparison, [first, second]: [&RasterInfo; 2], tolerance: f64) -> String {
    let has_differences = (found.bands.iter())
        .filter_map(|band| band.differences.as_ref())
        .any(|it| it.largest.is_some());
    let mut text = match found.is_same() {
        true if has_differences => format!("The files are the same within {tolerance}\n"),
        true => "The files are the same\n".to_owned(),
        false => "The files differ\n".to_owned(),
    };
    let mut line = |label: &str, value: String| {
        writeln!(text, "{label:<21} {value}").expect("a String takes any text");
    };
    let size = |info: &RasterInfo| format!("{} x {} pixels", info.width, info.height);
    line("Size", both(size(first), size(second)));
    // Two that are the same can still be written with other digits or names.
    let place = match found.same_place {
        true => place(first),
        false => unlike(place(first), place(second), "turned or mirrored"),
    };
    line("Place", place);
    let system = match found.same_crs {
        true => crs(first.crs.as_ref()),
        false => unlike(
            crs(first.crs.as_ref()),
            crs(second.crs.as_ref()),
            "with other parameters",
        ),
    };
    line("Coordinate system", system);
    let count = |info: &RasterInfo| info.bands.len().to_string();
    line("Bands", both(count(first), count(second)));
    if let Some(obstacle) = &found.obstacle {
        line("Values not compared", obstacle.clone());
    }
    if found.is_resampled {
        let how = "where both files lie, on the finer pixels of the two";
        line("Values compared", how.into());
    }
    for (index, band) in found.bands.iter().enumerate() {
        line(&format!("Band {}", index + 1), String::new());
        let abouts = [&first.bands[index], &second.bands[index]];
        let mut unequal = |label: &str, of: fn(&BandInfo) -> String| {
            let [first, second] = abouts.map(of);
            if first != second {
                line(label, format!("{first} and {second}"));
            }
        };
        unequal("  Numbers", |band| band.data_type.clone());
        unequal("  Nodata", |band| {
            band.nodata
                .map_or_else(|| "none".into(), |it| it.to_string())
        });
        unequal("  Unit", |band| {
            band.unit.clone().unwrap_or_else(|| "none".into())
        });
        let share = band.different as f64 / band.pixels.max(1) as f64 * 100.0;
        line("  Pixels in both", band.pixels.to_string());
        line("  Different", format!("{} ({share:.2}%)", band.different));
        line("  Only in the first", band.only_first.to_string());
        line("  Only in the second", band.only_second.to_string());
        let Some(differences) = &band.differences else {
            continue;
        };
        let Some(largest) = differences.largest else {
            continue;
        };
        line("  Mean difference", differences.mean.to_string());
        line(
            "  Root mean square",
            differences.root_mean_square.to_string(),
        );
        let pixel = format!("column {}, row {}", largest.column, largest.row);
        let at = match largest.place {
            Some((x, y)) => format!("{x}, {y} ({pixel})"),
            None => pixel,
        };
        line(
            "  Largest difference",
            format!("{} at {at}", largest.difference),
        );
    }
    // A label without a value would end in spaces.
    text.lines()
        .map(|line| line.trim_end().to_owned() + "\n")
        .collect()
}
