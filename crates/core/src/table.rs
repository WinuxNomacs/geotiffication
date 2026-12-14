//! Tables of results, for spreadsheets and scripts.

use std::fmt::Write as _;
use std::fs::File;
use std::io::Write as _;
use std::path::Path;

use crate::error::{Error, Result};
use crate::new_file::NewFile;

/// Rows of numbers and text beneath titles.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    titles: Vec<String>,
    rows: Vec<Vec<Cell>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Cell {
    Number(f64),
    Count(u64),
    Text(String),
    Nothing,
}

impl From<Option<f64>> for Cell {
    fn from(value: Option<f64>) -> Self {
        value.map_or(Cell::Nothing, Cell::Number)
    }
}

impl Table {
    pub(crate) fn new(titles: Vec<String>, rows: Vec<Vec<Cell>>) -> Self {
        Table { titles, rows }
    }

    /// With a comma between two cells and a point in numbers, whatever the language of the system.
    pub fn csv(&self) -> String {
        let mut csv = String::new();
        let titles: Vec<String> = self.titles.iter().map(|title| quoted(title)).collect();
        csv += &titles.join(",");
        csv += "\n";
        for row in &self.rows {
            for (index, cell) in row.iter().enumerate() {
                if index > 0 {
                    csv += ",";
                }
                match cell {
                    Cell::Number(value) => write!(csv, "{value}"),
                    Cell::Count(count) => write!(csv, "{count}"),
                    Cell::Text(text) => write!(csv, "{}", quoted(text)),
                    Cell::Nothing => Ok(()),
                }
                .expect("a String takes any text");
            }
            csv += "\n";
        }
        csv
    }

    /// Writes it as a CSV file. A failure leaves an existing one as it was. `sources` are never replaced.
    pub fn save(&self, file: &Path, sources: &[&Path], overwrite: bool) -> Result<()> {
        let save = || {
            let new = NewFile::create(file, sources, overwrite)?;
            // With the mark that tells Excel how the letters are written.
            let text = format!("\u{feff}{}", self.csv());
            File::create_new(new.path())
                .and_then(|mut file| file.write_all(text.as_bytes()))
                .map_err(|error| Error::new(error.to_string()))?;
            new.finish()
        };
        save().map_err(|error: Error| error.context(format_args!("cannot save {}", file.display())))
    }
}

/// Text from a file that begins like a formula is one to a spreadsheet, which could do harm. With a quote before it, it is not.
fn quoted(text: &str) -> String {
    let is_formula = text.starts_with(['=', '+', '-', '@', '\t', '\r']);
    let text = format!("{}{text}", if is_formula { "'" } else { "" });
    match text.contains([',', '"', '\n', '\r', ';']) {
        true => format!("\"{}\"", text.replace('"', "\"\"")),
        false => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_in_a_table_stays_text() {
        let titles = ["plain", "a, b", "say \"hi\"", "=HYPERLINK(1)", "-5"];
        let titles = titles.map(str::to_owned).to_vec();
        let row = vec![
            Cell::Number(-0.5),
            Cell::Count(7),
            Cell::Nothing,
            Cell::Number(1e21),
            Cell::Nothing,
        ];
        let expected = "plain,\"a, b\",\"say \"\"hi\"\"\",'=HYPERLINK(1),'-5\n\
                        -0.5,7,,1000000000000000000000,\n";
        assert_eq!(Table::new(titles, vec![row]).csv(), expected);
    }
}
