//! Giving pixels new values by a table, such as 1 for all heights from 0 to 100.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use crate::classes::Classes;
use crate::error::{Error, Result, printable};
use crate::numbers::Numbers;
use crate::raster::BandInfo;

/// The most rows in a table.
pub const MOST_ROWS: usize = 1000;

/// The largest file with a table. It is read into memory whole.
const MOST_BYTES: u64 = 1024 * 1024;

/// New values for ranges of old ones.
#[derive(Debug, Clone, PartialEq)]
pub struct Reclassification {
    rows: Vec<Row>,
    /// Whether values that no row is about stay as they are. Otherwise their pixels hold no data.
    keeps_others: bool,
}

/// Old values that become one new value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row {
    /// The lowest value. Without one, there is no lower limit.
    pub from: Option<f64>,
    /// Where the values end: as for the classes of a style, this value belongs to the next range. Without one, there is no
    /// upper limit. Where it is the same as `from`, the row is about that value alone.
    pub to: Option<f64>,
    /// Without one, the pixels hold no data.
    pub new: Option<f64>,
}

impl Row {
    fn limits(&self) -> (f64, f64) {
        (
            self.from.unwrap_or(f64::NEG_INFINITY),
            self.to.unwrap_or(f64::INFINITY),
        )
    }

    /// Whether it is about one value.
    fn is_single(&self) -> bool {
        self.from.is_some() && self.from == self.to
    }
}

impl Reclassification {
    /// Fails when the rows contradict each other.
    pub fn new(rows: Vec<Row>, keeps_others: bool) -> Result<Self> {
        if rows.is_empty() {
            return Err(Error::new("the table has no rows"));
        }
        if rows.len() > MOST_ROWS {
            return Err(Error::new(format!(
                "the table has more than {MOST_ROWS} rows"
            )));
        }
        for (index, row) in rows.iter().enumerate() {
            let number = index + 1;
            let numbers = [row.from, row.to, row.new];
            if numbers.iter().flatten().any(|value| !value.is_finite()) {
                return Err(Error::new(format!(
                    "row {number} of the table holds something that is not a number"
                )));
            }
            let (low, high) = row.limits();
            if low > high {
                return Err(Error::new(format!(
                    "row {number} of the table goes from {low} to {high}: the lower value comes first"
                )));
            }
        }
        // Sorted by where they begin, only neighbours can share a value. A single one comes before a range from there on.
        let mut order: Vec<(usize, &Row)> = rows.iter().enumerate().collect();
        order.sort_by(|(_, one), (_, other)| {
            let (one, other) = (one.limits(), other.limits());
            one.0.total_cmp(&other.0).then(one.1.total_cmp(&other.1))
        });
        for pair in order.windows(2) {
            let [(first, one), (second, other)] = [pair[0], pair[1]];
            let begins = other.limits().0;
            if begins < one.limits().1 || one.limits().0 == begins {
                let (first, second) = (first.min(second) + 1, first.max(second) + 1);
                return Err(Error::new(format!(
                    "rows {first} and {second} of the table are about the same values"
                )));
            }
        }
        Ok(Reclassification { rows, keeps_others })
    }

    /// Numbers the classes of a style from 1 on. A style is about the numbers in the file, and a table about what they stand
    /// for, so it takes the scale and the offset of the band.
    pub fn rows_of(classes: &Classes, band: &BandInfo) -> Vec<Row> {
        let is_whole = Numbers::named(&band.data_type).is_some_and(Numbers::is_whole);
        Self::numbered(classes, band.conversion, is_whole)
    }

    fn numbered(classes: &Classes, (scale, offset): (f64, f64), is_whole: bool) -> Vec<Row> {
        let limits = classes
            .limits()
            .iter()
            .map(|&limit| match scale < 0.0 && is_whole {
                // A number on the limit belongs to the class above it, and what that stands for to the row below it. Between two
                // whole numbers there is none to fall on the wrong side.
                true => limit.ceil() - 0.5,
                false => limit,
            });
        let limits: Vec<f64> = limits.map(|limit| limit * scale + offset).collect();
        (0..=limits.len())
            .map(|index| Row {
                from: index.checked_sub(1).map(|below| limits[below]),
                to: limits.get(index).copied(),
                new: Some((index + 1) as f64),
            })
            // Such a class holds nothing, but such a row is about one value.
            .filter(|row| row.from.is_none() || row.from != row.to)
            .map(|row| match scale < 0.0 {
                // The lowest number stands for the highest value.
                true => Row {
                    from: row.to,
                    to: row.from,
                    ..row
                },
                false => row,
            })
            .collect()
    }

    /// Reads the rows of a CSV file.
    pub fn load(file: &Path) -> Result<Vec<Row>> {
        let load = || {
            let cannot = |error: std::io::Error| Error::new(error.to_string());
            let mut bytes = Vec::new();
            let opened = File::open(file).map_err(cannot)?;
            (opened.take(MOST_BYTES + 1).read_to_end(&mut bytes)).map_err(cannot)?;
            if bytes.len() as u64 > MOST_BYTES {
                return Err(Error::new("the file is too large"));
            }
            let text = String::from_utf8(bytes)
                .map_err(|_| Error::new("it is not a text file in UTF-8"))?;
            Self::read(&text)
        };
        load().map_err(|error: Error| {
            error.context(format_args!("cannot use the table in {}", file.display()))
        })
    }

    /// Reads rows from text: on each line the lower limit, the upper limit and the new value, or only an old and a new value.
    /// Between them are commas, semicolons or tabs. A limit that is empty is none, and a new value that is empty or `nodata` is
    /// no data. The first line may hold titles.
    pub fn read(text: &str) -> Result<Vec<Row>> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        // Where a comma separates the digits of a number, programs write other signs between the cells.
        let separator = [';', '\t'].into_iter().find(|it| text.contains(*it));
        let mut rows = Vec::new();
        let mut is_first = true;
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let wrong = |problem: String| Error::new(format!("line {}: {problem}", index + 1));
            let cells: Vec<String> = line
                .split(separator.unwrap_or(','))
                .map(|cell| cell.trim().trim_matches('"').trim().to_owned())
                .collect();
            let number = |cell: &String| match separator {
                Some(_) => cell.replace(',', ".").parse::<f64>(),
                None => cell.parse(),
            };
            let is_title = |cell: &String| !cell.is_empty() && number(cell).is_err();
            if std::mem::take(&mut is_first) && cells.iter().all(is_title) {
                continue;
            }
            let read = |cell: &String| match number(cell) {
                Ok(value) if value.is_finite() => Ok(value),
                _ => Err(wrong(format!("\"{}\" is not a number", printable(cell)))),
            };
            let limit = |cell: &String| match cell.is_empty() {
                true => Ok(None),
                false => read(cell).map(Some),
            };
            let new = |cell: &String| match cell.is_empty() || cell.eq_ignore_ascii_case("nodata") {
                true => Ok(None),
                false => read(cell).map(Some),
            };
            rows.push(match &cells[..] {
                [from, to, new_value] => Row {
                    from: limit(from)?,
                    to: limit(to)?,
                    new: new(new_value)?,
                },
                [old, new_value] => {
                    let old = Some(read(old)?);
                    Row {
                        from: old,
                        to: old,
                        new: new(new_value)?,
                    }
                }
                _ => {
                    return Err(wrong(
                        "it takes the lower limit, the upper limit and the new value".into(),
                    ));
                }
            });
            if rows.len() > MOST_ROWS {
                return Err(Error::new(format!("it has more than {MOST_ROWS} rows")));
            }
        }
        Ok(rows)
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Whether a pixel with data can lose it.
    pub(crate) fn can_make_gaps(&self) -> bool {
        !self.keeps_others || self.rows.iter().any(|row| row.new.is_none())
    }

    /// Whether the new values are whole numbers, and no others stay.
    pub(crate) fn gives_classes(&self) -> bool {
        !self.keeps_others && self.news().all(|value| value.fract() == 0.0)
    }

    fn news(&self) -> impl Iterator<Item = f64> {
        self.rows.iter().filter_map(|row| row.new)
    }

    /// The smallest kind of number that holds the result. `old` is that of the values, if they are plain ones, which stays when
    /// it can.
    pub(crate) fn numbers(&self, old: Option<Numbers>) -> Numbers {
        let holds = |numbers: Numbers| {
            let (lowest, highest) = numbers.limits();
            let has_old = |old: Numbers| {
                let (low, high) = old.limits();
                old.is_whole() && lowest <= low && high <= highest
            };
            numbers.is_whole()
                && (!self.keeps_others || old == Some(numbers) || old.is_some_and(has_old))
                && self
                    .news()
                    .all(|value| value.fract() == 0.0 && (lowest..=highest).contains(&value))
        };
        let own = old.filter(|_| self.keeps_others);
        let wide = [
            Numbers::Float64,
            Numbers::Int32,
            Numbers::UInt32,
            Numbers::Int64,
            Numbers::UInt64,
        ];
        (own.into_iter().chain(Numbers::COMMON))
            .find(|numbers| holds(*numbers))
            .unwrap_or(match own.is_some_and(|own| wide.contains(&own)) {
                true => Numbers::Float64,
                false => Numbers::Float32,
            })
    }

    /// For values that a file stores as such numbers, and that stand for these times the first number plus the second one.
    pub(crate) fn lookup(&self, numbers: Option<Numbers>, (scale, offset): (f64, f64)) -> Lookup {
        // What a stored number stands for is seldom exactly what somebody types: 0.3 is 3 times 0.1 but for a rounding error,
        // and 32 bits hold no 0.1. So a limit that is meant to be a stored number becomes what that one stands for.
        let as_stored = |limit: f64| {
            let stored = (limit - offset) / scale;
            let (nearest, is_near) = match numbers {
                Some(Numbers::Float32) => (f64::from(stored as f32), true),
                Some(numbers) if numbers.is_whole() => {
                    let nearest = stored.round();
                    let error = 1e-6 * nearest.abs().clamp(1.0, 1e4);
                    (nearest, (stored - nearest).abs() <= error)
                }
                _ => (stored, false),
            };
            match is_near && nearest.is_finite() {
                true => nearest * scale + offset,
                false => limit,
            }
        };
        let new = |row: &Row| row.new.unwrap_or(f64::NAN);
        let single = self.rows.iter().filter(|row| row.is_single());
        let mut singles: Vec<(f64, f64)> = single
            .map(|row| {
                // So that 0 and -0 are the same.
                (as_stored(row.limits().0) + 0.0, new(row))
            })
            .collect();
        singles.sort_by(|one, other| one.0.total_cmp(&other.0));
        let range = self.rows.iter().filter(|row| !row.is_single());
        let mut ranges: Vec<(f64, f64, f64)> = range
            .map(|row| {
                let (from, to) = row.limits();
                (as_stored(from), as_stored(to), new(row))
            })
            .collect();
        ranges.sort_by(|one, other| one.0.total_cmp(&other.0));
        Lookup {
            singles,
            ranges,
            keeps_others: self.keeps_others,
        }
    }
}

/// A table in the order to look values up in.
pub(crate) struct Lookup {
    /// An old value and the new one.
    singles: Vec<(f64, f64)>,
    /// From, to, and the new value.
    ranges: Vec<(f64, f64, f64)>,
    keeps_others: bool,
}

impl Lookup {
    /// The new value. It is not a number where there is none, and where the old one is none.
    pub(crate) fn find(&self, value: f64) -> f64 {
        let single =
            (self.singles).binary_search_by(|(single, _)| single.total_cmp(&(value + 0.0)));
        if let Ok(index) = single {
            return self.singles[index].1;
        }
        let after = self.ranges.partition_point(|(from, _, _)| *from <= value);
        match after.checked_sub(1).map(|index| self.ranges[index]) {
            Some((_, to, new)) if value < to => new,
            _ if self.keeps_others => value,
            _ => f64::NAN,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(from: impl Into<Option<f64>>, to: impl Into<Option<f64>>, new: f64) -> Row {
        Row {
            from: from.into(),
            to: to.into(),
            new: Some(new),
        }
    }

    fn lookup(rows: &[Row], keeps_others: bool) -> Lookup {
        (Reclassification::new(rows.to_vec(), keeps_others).unwrap()).lookup(None, (1.0, 0.0))
    }

    #[test]
    fn a_file_that_is_too_large_for_a_table_is_not_read() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("table.csv");
        // It would be a table but for its size.
        let text = format!("1,2{}", "\n".repeat(MOST_BYTES as usize));
        std::fs::write(&file, text).unwrap();
        let error = Reclassification::load(&file).unwrap_err().to_string();
        assert!(error.contains("the file is too large"), "{error}");
        std::fs::write(&file, "1,2\n").unwrap();
        assert_eq!(Reclassification::load(&file).unwrap(), [row(1.0, 1.0, 2.0)]);
    }

    #[test]
    fn a_missing_value_stays_missing() {
        let rows = [row(None, 10.0, 1.0), row(20.0, 20.0, 2.0)];
        assert!(lookup(&rows, true).find(f64::NAN).is_nan());
    }

    #[test]
    fn the_classes_of_a_style_are_numbered_in_what_the_values_stand_for() {
        use crate::classes::Split;
        use crate::ramps::Ramp;
        use crate::style::{Channel, Rule};

        let channel = Channel::new(1, Rule::Extremes);
        let mut classes = Classes::new(channel, Split::Typed, 1, Ramp::Viridis);
        classes.set_count(3);
        classes.set_limit(1, 5.0);
        assert_eq!(classes.limits(), [0.0, 5.0]);
        let rows = Reclassification::numbered(&classes, (0.5, 10.0), true);
        let expected = [
            row(None, 10.0, 1.0),
            row(10.0, 12.5, 2.0),
            row(12.5, None, 3.0),
        ];
        assert_eq!(rows, expected);
        // Turned around, as depths are.
        let rows = Reclassification::numbered(&classes, (-1.0, 0.0), false);
        let expected = [
            row(0.0, None, 1.0),
            row(-5.0, 0.0, 2.0),
            row(None, -5.0, 3.0),
        ];
        assert_eq!(rows, expected);
        // Whole numbers on a limit stay in the class above it: 0 in the second one, and 5 in the third.
        let rows = Reclassification::numbered(&classes, (-1.0, 0.0), true);
        let table = lookup(&rows, false);
        let found = [-1.0, 0.0, 1.0, 4.0, 5.0].map(|stored: f64| table.find(-stored));
        assert_eq!(found, [1.0, 2.0, 2.0, 2.0, 3.0]);
        // Nothing lies in the second class.
        classes.set_limit(1, 0.0);
        let rows = Reclassification::numbered(&classes, (1.0, 0.0), true);
        assert_eq!(rows, [row(None, 0.0, 1.0), row(0.0, None, 3.0)]);
    }

    #[test]
    fn a_value_on_a_limit_belongs_to_the_range_above_it() {
        let table = lookup(
            &[
                row(10.0, 20.0, 2.0),
                row(None, 10.0, 1.0),
                row(20.0, 20.0, 9.0),
            ],
            false,
        );
        for (old, new) in [
            (-1e300, 1.0),
            (9.999, 1.0),
            (10.0, 2.0),
            (19.999, 2.0),
            (20.0, 9.0),
        ] {
            assert_eq!(table.find(old), new, "{old}");
        }
        assert!(table.find(20.001).is_nan() && table.find(f64::NAN).is_nan());
    }

    #[test]
    fn other_values_stay_or_go_as_was_asked() {
        let rows = [row(3.0, 3.0, 7.0), row(5.0, None, 8.0)];
        for (old, new) in [(3.0, 7.0), (3.5, 3.5), (-0.0, 0.0), (5.0, 8.0), (1e9, 8.0)] {
            assert_eq!(lookup(&rows, true).find(old), new, "{old}");
        }
        assert!(lookup(&rows, false).find(3.5).is_nan());
        let zero = lookup(&[row(0.0, 0.0, 4.0)], false);
        assert_eq!((zero.find(0.0), zero.find(-0.0)), (4.0, 4.0));
    }

    #[test]
    fn a_number_in_a_table_is_the_one_that_the_file_stores_for_it() {
        // 32 bits make 0.1 a little more, and 0.7 a little less.
        let rows = vec![row(0.1, 0.1, 5.0), row(0.5, 0.7, 6.0), row(0.7, 1.0, 7.0)];
        let table = Reclassification::new(rows, false).unwrap();
        let short = table.lookup(Some(Numbers::Float32), (1.0, 0.0));
        assert_eq!(short.find(f64::from(0.1_f32)), 5.0);
        assert_eq!(short.find(f64::from(0.7_f32)), 7.0);
        let long = table.lookup(Some(Numbers::Float64), (1.0, 0.0));
        assert_eq!((long.find(0.1), long.find(0.7)), (5.0, 7.0));
        assert!(long.find(f64::from(0.1_f32)).is_nan());

        // In steps of a tenth, 3 stands for 0.30000000000000004, and 23 for 2.3000000000000003.
        let rows = vec![row(0.3, 0.3, 5.0), row(1.0, 2.3, 6.0), row(2.3, 2.45, 7.0)];
        let table = Reclassification::new(rows, false).unwrap();
        let steps = table.lookup(Some(Numbers::Int16), (0.1, 0.0));
        let found = [3.0, 22.0, 23.0, 24.0].map(|stored| steps.find(stored * 0.1));
        assert_eq!(found, [5.0, 6.0, 7.0, 7.0]);
        // No stored number is meant by 2.45.
        assert!(steps.find(25.0 * 0.1).is_nan());
    }

    #[test]
    fn a_table_that_contradicts_itself_is_refused() {
        let refusal = |rows: &[Row]| {
            let refusal = Reclassification::new(rows.to_vec(), false).unwrap_err();
            refusal.to_string()
        };
        assert!(refusal(&[]).contains("no rows"));
        assert!(refusal(&[row(5.0, 1.0, 1.0)]).contains("row 1 of the table goes from 5 to 1"));
        assert!(refusal(&[row(f64::NAN, 1.0, 1.0)]).contains("not a number"));
        assert!(refusal(&[row(1.0, 2.0, 1.0); 1001]).contains("more than 1000"));
        let same = "rows 1 and 3 of the table are about the same values";
        for (one, other) in [
            (row(0.0, 10.0, 1.0), row(9.0, 12.0, 2.0)),
            (row(0.0, 10.0, 1.0), row(5.0, 5.0, 2.0)),
            (row(0.0, 10.0, 1.0), row(0.0, 0.0, 2.0)),
            (row(4.0, 4.0, 1.0), row(4.0, 4.0, 2.0)),
            (row(None, None, 1.0), row(5.0, 6.0, 2.0)),
            (row(None, 5.0, 1.0), row(None, 2.0, 2.0)),
        ] {
            for (one, other) in [(one, other), (other, one)] {
                assert_eq!(refusal(&[one, row(100.0, 200.0, 0.0), other]), same);
            }
        }
        // Side by side is fine, and so is a single value at the open end.
        let rows = vec![row(0.0, 5.0, 1.0), row(5.0, 9.0, 2.0), row(9.0, 9.0, 3.0)];
        assert!(Reclassification::new(rows, false).is_ok());
    }

    #[test]
    fn a_table_is_read_from_what_spreadsheets_write() {
        let rows = vec![
            row(None, 1.5, 1.0),
            Row {
                new: None,
                ..row(1.5, 3.0, 0.0)
            },
            row(3.0, 3.0, -2.5),
        ];
        for text in [
            "from,to,new\n,1.5,1\n1.5,3,nodata\n3,3,-2.5\n",
            "\u{feff}von;bis;neu\r\n;1,5;1\r\n1,5;3;\r\n3;-2,5\r\n",
            "\"\"\t1.5\t\"1\"\n\n1.5\t3\tNoData\n3\t3\t-2.5",
        ] {
            assert_eq!(Reclassification::read(text).unwrap(), rows, "{text}");
        }
        for (text, problem) in [
            ("1,2,3\n1,x,3", "line 2: \"x\" is not a number"),
            ("1,2,3\na,b,c", "line 2: \"a\" is not a number"),
            ("1,2,inf", "line 1: \"inf\" is not a number"),
            ("1\n", "line 1: it takes the lower limit"),
            ("1,2,3,4\n", "line 1: it takes the lower limit"),
            (",5", "line 1: \"\" is not a number"),
        ] {
            let error = Reclassification::read(text).unwrap_err().to_string();
            assert!(error.contains(problem), "{text}: {error}");
        }
        assert!(Reclassification::read(&"1,2\n".repeat(1001)).is_err());
    }

    #[test]
    fn the_kind_of_number_holds_all_that_the_result_can_hold() {
        let numbers = |news: &[f64], keeps_others: bool, old: Option<Numbers>| {
            let rows = news.iter().enumerate().map(|(index, &new)| {
                let from = index as f64;
                row(from, from + 1.0, new)
            });
            let table = Reclassification::new(rows.collect(), keeps_others).unwrap();
            table.numbers(old)
        };
        let float = Some(Numbers::Float32);
        assert_eq!(numbers(&[1.0, 2.0], false, float), Numbers::UInt8);
        assert_eq!(numbers(&[1.0, 300.0], false, float), Numbers::UInt16);
        assert_eq!(numbers(&[-1.0, 300.0], false, float), Numbers::Int16);
        assert_eq!(numbers(&[-1.0, 1e5], false, float), Numbers::Int32);
        assert_eq!(
            numbers(&[0.5], false, Some(Numbers::UInt8)),
            Numbers::Float32
        );
        // What stays has to fit as well.
        assert_eq!(numbers(&[1.0], true, float), Numbers::Float32);
        assert_eq!(
            numbers(&[1.0], true, Some(Numbers::UInt16)),
            Numbers::UInt16
        );
        assert_eq!(
            numbers(&[300.0], true, Some(Numbers::UInt8)),
            Numbers::UInt16
        );
        assert_eq!(numbers(&[-1.0], true, Some(Numbers::UInt8)), Numbers::Int16);
        assert_eq!(
            numbers(&[-1.0], true, Some(Numbers::UInt32)),
            Numbers::Float64
        );
        assert_eq!(
            numbers(&[0.5], true, Some(Numbers::Int32)),
            Numbers::Float64
        );
        assert_eq!(
            numbers(&[0.5], true, Some(Numbers::Int16)),
            Numbers::Float32
        );
        assert_eq!(numbers(&[1.0], true, Some(Numbers::Int64)), Numbers::Int64);
        // Values that stand for something else can be anything.
        assert_eq!(numbers(&[1.0], true, None), Numbers::Float32);
    }
}
