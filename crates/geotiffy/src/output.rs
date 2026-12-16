//! What the commands print.

use std::error::Error;
use std::fmt::Display;
use std::io::{self, ErrorKind, Write as _};

use serde_json::Value;

pub fn print(text: &str) -> Result<(), Box<dyn Error>> {
    match io::stdout().lock().write_all(text.as_bytes()) {
        // The reader has seen enough, as with `| head`.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        outcome => Ok(outcome?),
    }
}

/// Something that the user should know besides the result.
pub fn note(text: impl Display) {
    say(format_args!("note: {text}"));
}

/// Writes a line to stderr. When nobody reads that any more, it is no reason to fail, as `eprintln!` would.
pub fn say(line: impl Display) {
    let _ = writeln!(io::stderr(), "{line}");
}

pub fn print_json(value: &Value) -> Result<(), Box<dyn Error>> {
    print(&format!("{value:#}\n"))
}

/// JSON has no way to write these three as numbers, and leaving them out would hide a nodata value of NaN.
pub fn number(value: f64) -> Value {
    if value.is_finite() {
        value.into()
    } else if value.is_nan() {
        "NaN".into()
    } else if value > 0.0 {
        "Infinity".into()
    } else {
        "-Infinity".into()
    }
}
