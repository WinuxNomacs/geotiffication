//! Styles as files, to be kept beside a raster or used for another one.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::classes::{Class, Classes, Split, UniqueValue, UniqueValues};
use crate::error::{Error, Result, printable};
use crate::finish::{Finish, Smoothing};
use crate::new_file::{NewFile, with_suffix};
use crate::ramps::Ramp;
use crate::raster::Raster;
use crate::relief::Light;
use crate::style::{Channel, Colours, Range, Rule, Style, Within};

/// What the name of a style file adds to that of its raster.
pub const STYLE_SUFFIX: &str = ".style.json";

/// Raised when an older program could not read the file any more.
const VERSION: u32 = 1;

/// Far more than the largest style that can be made.
const MOST_BYTES: u64 = 4 * 1024 * 1024;

/// The most characters in the name of a class.
const LONGEST_NAME: usize = 200;

impl Style {
    /// Where the style of a raster is kept, so that the raster opens with it.
    pub fn beside(raster: &Path) -> PathBuf {
        with_suffix(raster, STYLE_SUFFIX)
    }

    /// Writes the style as a file. A failure leaves an existing one as it was. `sources` are never replaced.
    pub fn save(&self, file: &Path, sources: &[&Path], overwrite: bool) -> Result<()> {
        let save = || {
            let text = self.to_json()?;
            let new = NewFile::create(file, sources, overwrite)?;
            File::create_new(new.path())
                .and_then(|mut file| {
                    file.write_all(text.as_bytes())?;
                    file.write_all(b"\n")
                })
                .map_err(|error| Error::new(error.to_string()))?;
            new.finish()
        };
        save().map_err(|error: Error| {
            error.context(format_args!("cannot save the style {}", file.display()))
        })
    }

    /// What a file with the style holds.
    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(&Document::of(self))
            .map_err(|error| Error::new(error.to_string()))
    }

    /// Reads what a file with a style holds. Whether it suits a raster is for [`Style::check`] to say.
    pub fn from_json(text: &str) -> Result<Style> {
        parse(text.as_bytes()).map_err(|error| error.context("cannot use the style"))
    }

    /// Reads a style from a file. Whether it suits a raster is for [`Style::check`] to say.
    pub fn load(file: &Path) -> Result<Style> {
        read(file)
            .map_err(|error| error.context(format_args!("cannot use the style {}", file.display())))
    }
}

impl Raster {
    /// The style kept beside the file, with its ranges found again. `None` when there is none.
    pub fn saved_style(&self) -> Option<Result<Style>> {
        let file = Style::beside(&self.info().path);
        if !file.exists() {
            return None;
        }
        let style = Style::load(&file).and_then(|style| {
            style.check(self.info()).map_err(|error| {
                error.context(format_args!("cannot use the style {}", file.display()))
            })?;
            self.find_ranges(&style)
        });
        Some(style)
    }

    /// The style in a file, with its ranges found for this raster. Without a file: the one kept beside the raster, or else the
    /// first look.
    pub fn style(&self, file: Option<&Path>) -> Result<Style> {
        let Some(file) = file else {
            // Another style than the one that was saved would go unnoticed in a script.
            return self.saved_style().unwrap_or_else(|| self.first_style());
        };
        self.find_ranges(&Style::load(file)?).map_err(|error| {
            let (style, raster) = (file.display(), self.info().path.display());
            error.context(format_args!("cannot use the style {style} for {raster}"))
        })
    }
}

fn read(file: &Path) -> Result<Style> {
    let cannot = |error: std::io::Error| Error::new(error.to_string());
    let about = fs::metadata(file).map_err(cannot)?;
    if !about.is_file() {
        return Err(Error::new("it is not a file"));
    }
    let mut text = Vec::new();
    // One byte more than allowed, since the file can grow after it has been looked at.
    let reader = File::open(file).map_err(cannot)?;
    (reader.take(MOST_BYTES + 1).read_to_end(&mut text)).map_err(cannot)?;
    if text.len() as u64 > MOST_BYTES {
        return Err(Error::new("it is too large for a style"));
    }
    parse(&text)
}

fn parse(text: &[u8]) -> Result<Style> {
    let damaged = |error: serde_json::Error| {
        Error::new(format!("it is damaged: {}", printable(&error.to_string())))
    };
    let header: Header = serde_json::from_slice(text).map_err(damaged)?;
    match header.geotiffy_style {
        None => return Err(Error::new("it is not a style made by geotiffy")),
        Some(version) if version > VERSION => {
            return Err(Error::new("it was made by a later version of geotiffy"));
        }
        Some(_) => {}
    }
    let document: Document = serde_json::from_slice(text).map_err(damaged)?;
    document
        .style()
        .ok_or_else(|| Error::new("it is damaged: some of its numbers make no sense"))
}

/// Read first, since a later version may say the rest in another way.
#[derive(Deserialize)]
struct Header {
    #[serde(alias = "geotiffication_style")]
    geotiffy_style: Option<u32>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Document {
    /// The other name is from before the program was renamed.
    #[serde(alias = "geotiffication_style")]
    geotiffy_style: u32,
    show: Show,
    #[serde(default)]
    finish: Finishing,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Show {
    Bands {
        red: Band,
        green: Band,
        blue: Band,
    },
    Ramp {
        band: Band,
        colours: String,
        #[serde(default)]
        reversed: bool,
        #[serde(default)]
        light: Option<Lamp>,
    },
    Classes {
        band: Band,
        limits: Limits,
        count: usize,
        colours: String,
        #[serde(default)]
        reversed: bool,
        classes: Vec<Entry>,
    },
    Values {
        band: usize,
        /// `None` for those that are easy to tell apart.
        colours: Option<String>,
        #[serde(default)]
        reversed: bool,
        values: Vec<Entry>,
        others: String,
    },
    Relief {
        band: usize,
        light: Lamp,
    },
    Palette {
        band: usize,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Band {
    number: usize,
    range: Wanted,
    within: Place,
    /// The range as it was found.
    #[serde(default)]
    low: Option<f64>,
    #[serde(default)]
    high: Option<f64>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Wanted {
    AsStored,
    Extremes,
    /// Of the pixels below the low end, and below the high one.
    Percentiles(f64, f64),
    Deviations(f64),
    Typed,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Place {
    File,
    View,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Limits {
    EqualSteps,
    EqualCounts,
    Typed,
}

/// A class, with the value it begins at unless it is the lowest one, or a single value.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<f64>,
    /// Such as `#1e90ffff`: red, green, blue and opacity.
    colour: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lamp {
    direction: f64,
    height: f64,
    exaggeration: f64,
}

#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Finishing {
    brightness: f64,
    contrast: f64,
    gamma: f64,
    saturation: f64,
    smoothing: Smooth,
    /// The ends of each range of values.
    hidden: Vec<(f64, f64)>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Smooth {
    None,
    Bilinear,
    Cubic,
}

impl Default for Finishing {
    fn default() -> Self {
        Finishing::of(&Finish::default())
    }
}

impl Document {
    pub(crate) fn of(style: &Style) -> Self {
        let name = |ramp: Ramp| ramp.name().to_owned();
        let show = match &style.colours {
            Colours::Bands([red, green, blue]) => Show::Bands {
                red: Band::of(red),
                green: Band::of(green),
                blue: Band::of(blue),
            },
            Colours::Ramp {
                channel,
                ramp,
                is_reversed,
                light,
            } => Show::Ramp {
                band: Band::of(channel),
                colours: name(*ramp),
                reversed: *is_reversed,
                light: light.as_ref().map(Lamp::of),
            },
            Colours::Classes(classes) => {
                let begins =
                    std::iter::once(None).chain(classes.limits().iter().copied().map(Some));
                let entry = |(value, class): (Option<f64>, &Class)| Entry {
                    value,
                    colour: hex(class.colour),
                    name: class.name.clone(),
                };
                Show::Classes {
                    band: Band::of(&classes.channel),
                    limits: match classes.split {
                        Split::EqualSteps => Limits::EqualSteps,
                        Split::EqualCounts => Limits::EqualCounts,
                        Split::Typed => Limits::Typed,
                    },
                    count: classes.count(),
                    colours: name(classes.ramp()),
                    reversed: classes.is_reversed(),
                    classes: begins.zip(classes.classes()).map(entry).collect(),
                }
            }
            Colours::Values(values) => {
                let entry = |value: &UniqueValue| Entry {
                    value: Some(value.value()),
                    colour: hex(value.colour),
                    name: value.name.clone(),
                };
                Show::Values {
                    band: values.band,
                    colours: values.ramp().map(name),
                    reversed: values.is_reversed(),
                    values: values.values().iter().map(entry).collect(),
                    others: hex(values.others),
                }
            }
            Colours::Relief { band, light } => Show::Relief {
                band: *band,
                light: Lamp::of(light),
            },
            Colours::Palette { band, .. } => Show::Palette { band: *band },
        };
        Document {
            geotiffy_style: VERSION,
            show,
            finish: Finishing::of(&style.finish),
        }
    }

    /// `None` when something in it makes no sense.
    /// Whether this version of the program knows what it says.
    pub(crate) fn is_known(&self) -> bool {
        self.geotiffy_style <= VERSION
    }

    pub(crate) fn style(self) -> Option<Style> {
        let colours = match self.show {
            Show::Bands { red, green, blue } => {
                Colours::Bands([red.channel()?, green.channel()?, blue.channel()?])
            }
            Show::Ramp {
                band,
                colours,
                reversed,
                light,
            } => Colours::Ramp {
                channel: band.channel()?,
                ramp: Ramp::named(&colours)?,
                is_reversed: reversed,
                light: light.map(Lamp::light),
            },
            Show::Classes {
                band,
                limits,
                count,
                colours,
                reversed,
                classes,
            } => {
                let split = match limits {
                    Limits::EqualSteps => Split::EqualSteps,
                    Limits::EqualCounts => Split::EqualCounts,
                    Limits::Typed => Split::Typed,
                };
                let begins = classes.iter().map(|class| class.value);
                let (first, limits) = (begins.clone().next()?, begins.skip(1));
                let limits: Vec<f64> = limits.collect::<Option<_>>()?;
                let class = |class: Entry| {
                    Some(Class {
                        colour: from_hex(&class.colour)?,
                        name: short(&class.name)?,
                    })
                };
                let classes: Vec<Class> = classes.into_iter().map(class).collect::<Option<_>>()?;
                let ramp = Ramp::named(&colours)?;
                let classes = Classes::restore(
                    Classes::new(band.channel()?, split, count, ramp),
                    reversed,
                    limits,
                    classes,
                )?;
                if first.is_some() {
                    return None;
                }
                Colours::Classes(classes)
            }
            Show::Values {
                band,
                colours,
                reversed,
                values,
                others,
            } => {
                let ramp = match colours {
                    Some(name) => Some(Ramp::named(&name)?),
                    None => None,
                };
                let value = |entry: Entry| {
                    Some((entry.value?, from_hex(&entry.colour)?, short(&entry.name)?))
                };
                let values = values.into_iter().map(value).collect::<Option<_>>()?;
                let mut restored = UniqueValues::restore(band, ramp, reversed, values)?;
                restored.others = from_hex(&others)?;
                Colours::Values(restored)
            }
            Show::Relief { band, light } => Colours::Relief {
                band,
                light: light.light(),
            },
            Show::Palette { band } => Colours::Palette {
                band,
                found: Vec::new(),
            },
        };
        let style = Style {
            colours,
            finish: self.finish.finish()?,
        };
        style.is_possible().then_some(style)
    }
}

impl Band {
    fn of(channel: &Channel) -> Self {
        Band {
            number: channel.band,
            range: match channel.rule {
                Rule::AsStored => Wanted::AsStored,
                Rule::Extremes => Wanted::Extremes,
                Rule::Percentiles { low, high } => Wanted::Percentiles(low, high),
                Rule::Deviations(count) => Wanted::Deviations(count),
                Rule::Typed => Wanted::Typed,
            },
            within: match channel.within {
                Within::File => Place::File,
                Within::View => Place::View,
            },
            low: channel.range.map(|range| range.low()),
            high: channel.range.map(|range| range.high()),
        }
    }

    fn channel(self) -> Option<Channel> {
        let rule = match self.range {
            Wanted::AsStored => Rule::AsStored,
            Wanted::Extremes => Rule::Extremes,
            Wanted::Percentiles(low, high) if 0.0 <= low && low <= high && high <= 100.0 => {
                Rule::Percentiles { low, high }
            }
            Wanted::Deviations(count) if count > 0.0 && count <= 1000.0 => Rule::Deviations(count),
            Wanted::Typed => Rule::Typed,
            _ => return None,
        };
        let range = match (self.low, self.high) {
            (Some(low), Some(high)) => Some(Range::new(low, high)?),
            (None, None) if rule != Rule::Typed => None,
            _ => return None,
        };
        Some(Channel {
            within: match self.within {
                Place::File => Within::File,
                Place::View => Within::View,
            },
            range,
            ..Channel::new(self.number, rule)
        })
    }
}

impl Lamp {
    fn of(light: &Light) -> Self {
        Lamp {
            direction: light.direction,
            height: light.height,
            exaggeration: light.exaggeration,
        }
    }

    fn light(self) -> Light {
        Light {
            direction: self.direction,
            height: self.height,
            exaggeration: self.exaggeration,
        }
    }
}

impl Finishing {
    fn of(finish: &Finish) -> Self {
        Finishing {
            brightness: finish.brightness,
            contrast: finish.contrast,
            gamma: finish.gamma,
            saturation: finish.saturation,
            smoothing: match finish.smoothing {
                Smoothing::None => Smooth::None,
                Smoothing::Bilinear => Smooth::Bilinear,
                Smoothing::Cubic => Smooth::Cubic,
            },
            hidden: (finish.hidden.iter())
                .map(|range| (range.low(), range.high()))
                .collect(),
        }
    }

    fn finish(self) -> Option<Finish> {
        let hidden = self.hidden.into_iter();
        Some(Finish {
            brightness: self.brightness,
            contrast: self.contrast,
            gamma: self.gamma,
            saturation: self.saturation,
            smoothing: match self.smoothing {
                Smooth::None => Smoothing::None,
                Smooth::Bilinear => Smoothing::Bilinear,
                Smooth::Cubic => Smoothing::Cubic,
            },
            hidden: hidden
                .map(|(low, high)| Range::new(low, high))
                .collect::<Option<_>>()?,
        })
    }
}

fn hex(colour: [u8; 4]) -> String {
    format!("#{:08x}", u32::from_be_bytes(colour))
}

/// Opacity can be left out.
fn from_hex(text: &str) -> Option<[u8; 4]> {
    let digits = text.strip_prefix('#')?;
    if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let number = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        8 => Some(number.to_be_bytes()),
        6 => Some((number << 8 | 0xff).to_be_bytes()),
        _ => None,
    }
}

/// `None` when it is too long for a name.
fn short(name: &str) -> Option<String> {
    (name.chars().count() <= LONGEST_NAME).then(|| printable(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELIEF: &str = r#""show": {"relief": {"band": 1, "light": {"direction": 315, "height": 45, "exaggeration": 1}}}"#;

    fn problem(text: &str) -> String {
        parse(text.as_bytes()).unwrap_err().to_string()
    }

    #[test]
    fn every_style_is_read_as_it_was_written() {
        let found = Channel {
            range: Range::new(-0.1, 1e-300),
            ..Channel::new(2, Rule::USUAL)
        };
        let seen = Channel {
            within: Within::View,
            ..found.clone()
        };
        let mut classes = Classes::new(found.clone(), Split::EqualSteps, 5, Ramp::RomaO);
        classes.set_ramp(Ramp::Batlow, true);
        classes.divide_range();
        classes.classes_mut()[1].name = "\"wet\" Wiesen, 湿地".into();
        classes.set_limit(0, f64::from(0.3_f32));
        let mut values = UniqueValues::new(3);
        // As a 32-bit file holds them. The last digit counts, or no pixel would match.
        values.add_found(vec![f64::from(0.1_f32), 0.1, 1.0 / 3.0, -7.0], false, None);
        values.others = [1, 2, 3, 0];
        values.values_mut()[0].name = "road".into();
        let light = Light {
            direction: 12.5,
            ..Light::USUAL
        };
        for colours in [
            Colours::Bands([found.clone(), seen, Channel::new(1, Rule::Deviations(1.5))]),
            Colours::Ramp {
                channel: Channel::new(1, Rule::AsStored),
                ramp: Ramp::VikO,
                is_reversed: true,
                light: Some(light),
            },
            Colours::Classes(classes),
            Colours::Values(values),
            Colours::Relief { band: 4, light },
            Colours::Palette {
                band: 1,
                found: Vec::new(),
            },
        ] {
            let style = Style {
                colours,
                finish: Finish {
                    brightness: 10.0,
                    contrast: -5.0,
                    gamma: 1.2,
                    saturation: 33.3,
                    smoothing: Smoothing::Cubic,
                    hidden: vec![Range::new(-9999.0, -9999.0).unwrap()],
                },
            };
            let text = serde_json::to_vec(&Document::of(&style)).unwrap();
            let read = parse(&text).unwrap();
            // How many values there were is not kept, since they are looked for again.
            match (&read.colours, &style.colours) {
                (Colours::Values(read), Colours::Values(written)) => {
                    assert_eq!(read.values(), written.values());
                    assert_eq!(read.others, written.others);
                }
                (read, written) => assert_eq!(read, written),
            }
            assert_eq!(read.finish, style.finish);
        }
    }

    #[test]
    fn a_file_that_is_no_style_says_what_is_wrong() {
        assert!(problem("").starts_with("it is damaged"));
        assert!(problem("{\"geotiffy_style\": 1, \"sh").starts_with("it is damaged"));
        assert!(problem("[[[[").starts_with("it is damaged"));
        assert!(problem("{\"type\": \"FeatureCollection\"}").contains("not a style"));
        // Whatever it holds, it is not called damaged.
        let later = problem("{\"geotiffy_style\": 2, \"show\": {\"hologram\": 1}}");
        assert!(later.contains("later version"), "{later}");
        let unknown = format!("{{\"geotiffy_style\": 1, \"shade\": 1, {RELIEF}}}");
        assert!(problem(&unknown).contains("shade"));
        assert!(parse(&vec![b'['; 100_000]).is_err());
    }

    #[test]
    fn a_style_from_before_the_program_was_renamed_can_still_be_read() {
        let named = |mark: &str, version: u32| {
            parse(format!("{{\"{mark}\": {version}, {RELIEF}}}").as_bytes())
        };
        let old = named("geotiffication_style", 1).unwrap();
        let new = named("geotiffy_style", 1).unwrap();
        assert_eq!(old.colours, new.colours);
        assert_eq!(old.finish, new.finish);
        let later = named("geotiffication_style", 2).unwrap_err().to_string();
        assert!(later.contains("later version"), "{later}");
        let written = serde_json::to_string(&Document::of(&old)).unwrap();
        assert!(written.starts_with("{\"geotiffy_style\":1,"), "{written}");
    }

    #[test]
    fn numbers_that_make_no_sense_are_refused() {
        let style = |show: &str| {
            let text = format!("{{\"geotiffy_style\": 1, \"show\": {show}}}");
            parse(text.as_bytes())
        };
        let band = |rest: &str| {
            let band = format!("{{\"number\": 1, \"within\": \"file\", {rest}}}");
            style(&format!(
                "{{\"ramp\": {{\"band\": {band}, \"colours\": \"grey\"}}}}"
            ))
        };
        assert!(band("\"range\": \"extremes\"").is_ok());
        for rest in [
            "\"range\": \"typed\"",
            "\"range\": \"typed\", \"low\": 2, \"high\": 1",
            "\"range\": \"typed\", \"low\": 1",
            "\"range\": \"typed\", \"low\": 1, \"high\": 1e999",
            "\"range\": {\"percentiles\": [98, 2]}",
            "\"range\": {\"percentiles\": [-1, 2]}",
            "\"range\": {\"deviations\": -1}",
        ] {
            assert!(band(rest).is_err(), "{rest}");
        }
        let classes = |entries: &str| {
            style(&format!(
                "{{\"classes\": {{\"band\": {{\"number\": 1, \"within\": \"file\", \"range\": \"extremes\"}}, \
                 \"limits\": \"typed\", \"count\": 2, \"colours\": \"grey\", \"classes\": [{entries}]}}}}"
            ))
        };
        let (low, high) = (
            "{\"colour\": \"#000000\"}",
            "{\"value\": 5, \"colour\": \"#ffffff80\"}",
        );
        assert!(classes(&format!("{low}, {high}")).is_ok());
        assert!(classes("").is_err());
        assert!(classes(high).is_err());
        assert!(classes(&format!("{low}, {low}")).is_err());
        let falling = "{\"value\": 4, \"colour\": \"#ffffff\"}";
        assert!(classes(&format!("{low}, {high}, {falling}")).is_err());
        assert!(classes(&vec![low; 100].join(",")).is_err());
        for colour in ["red", "#12", "#+12345", "#gggggg", "é12345"] {
            assert!(classes(&format!("{{\"colour\": \"{colour}\"}}")).is_err());
        }
        let long = "n".repeat(LONGEST_NAME + 1);
        assert!(
            classes(&format!(
                "{{\"colour\": \"#000000\", \"name\": \"{long}\"}}"
            ))
            .is_err()
        );

        let light = "{\"relief\": {\"band\": 1, \"light\": {\"direction\": 0, \"height\": 0, \"exaggeration\": 1}}}";
        assert!(style(light).is_err());
        let finish = format!("{{\"geotiffy_style\": 1, {RELIEF}, \"finish\": {{\"gamma\": 0}}}}");
        assert!(problem(&finish).contains("make no sense"));
    }
}
