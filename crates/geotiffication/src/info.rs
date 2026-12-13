use std::error::Error;
use std::fmt::Write as _;
use std::io::{self, ErrorKind, Write as _};
use std::path::Path;

use geotiffication_core::{Raster, RasterInfo};

pub fn run(file: &Path) -> Result<(), Box<dyn Error>> {
    let raster = Raster::open(file)?;
    match io::stdout()
        .lock()
        .write_all(describe(raster.info()).as_bytes())
    {
        // The reader has seen enough, as with `| head`.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        outcome => Ok(outcome?),
    }
}

fn describe(info: &RasterInfo) -> String {
    let mut text = String::new();
    let mut line = |label: &str, value: String| {
        writeln!(text, "{label:<12}{value}").expect("a String takes any text")
    };

    line("File", info.path.display().to_string());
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
        }
    }
    for (index, band) in info.bands.iter().enumerate() {
        let (width, height) = band.block_size;
        let mut value = format!("{}, blocks of {width} x {height}", band.data_type);
        if let Some(nodata) = band.nodata {
            write!(value, ", nodata {nodata}").expect("a String takes any text");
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
