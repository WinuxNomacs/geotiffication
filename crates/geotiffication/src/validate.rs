use std::error::Error;
use std::fmt::Write as _;
use std::path::Path;

use geotiffication_core::{Check, Raster};
use serde_json::{Value, json};

use crate::output;
use crate::progress::Progress;

/// Damage is a failure, so that a script can tell from the exit code.
pub fn run(file: &Path, json: bool) -> Result<(), Box<dyn Error>> {
    let raster = Raster::open(file)?;
    let check = {
        let mut progress = Progress::new("Reading");
        raster.check(&mut |done| progress.update(done))?
    };
    if json {
        output::print_json(&as_json(raster.info().path.as_path(), &check))?;
    } else {
        output::print(&describe(&check))?;
    }
    if check.damaged > 0 {
        return Err(format!("{} of {} blocks are damaged", check.damaged, check.blocks).into());
    }
    Ok(())
}

/// The names are documented in docs/command-line.md: scripts depend on them.
fn as_json(file: &Path, check: &Check) -> Value {
    let damage: Vec<Value> = check
        .damage
        .iter()
        .map(|damage| {
            json!({
                "band": damage.band,
                "overview": damage.overview,
                "mask": damage.mask,
                "x": damage.window.x,
                "y": damage.window.y,
                "width": damage.window.width,
                "height": damage.window.height,
                "message": damage.message,
            })
        })
        .collect();
    json!({
        "file": file.display().to_string(),
        "blocks": check.blocks,
        "damaged": check.damaged,
        "damage": damage,
    })
}

fn describe(check: &Check) -> String {
    let mut text = String::new();
    let mut line = |value: String| writeln!(text, "{value}").expect("a String takes any text");
    if check.damaged == 0 {
        line(format!("No damage found in {} blocks", check.blocks));
    }
    for damage in &check.damage {
        let mut place = match damage.band {
            _ if damage.mask => "mask".into(),
            Some(band) => format!("band {band}"),
            None => "all bands".into(),
        };
        if damage.overview > 0 {
            write!(place, ", overview {}", damage.overview).expect("a String takes any text");
        }
        let window = damage.window;
        line(format!(
            "Damaged: {place}, {} x {} pixels from {}, {}: {}",
            window.width, window.height, window.x, window.y, damage.message
        ));
    }
    if check.damaged > check.damage.len() {
        line(format!("and {} more", check.damaged - check.damage.len()));
    }
    text
}
