//! The values of the layers at a place on the map.

use eframe::egui::{self, Color32, Painter, Rect, Stroke, Ui};
use geotiffy_core::{
    BandValue, Crs, LayerData, LayerId, Map, Number, Pixel, PlacedRaster, convert_points,
};

use super::files::LayerFile;
use super::jobs::Job;
use super::layers::warning;
use super::status::{degrees_text, number_text, place_text};
use super::view::View;

/// A layer to be asked.
pub struct Asked {
    pub layer: LayerId,
    pub file: LayerFile,
}

pub type Answer = (LayerId, Result<Option<Pixel>, String>);

pub struct Identified {
    place: (f64, f64),
    /// In degrees, when the map is on the earth.
    longitude_latitude: Option<(f64, f64)>,
    /// The place as text, with as many digits as the map showed.
    place_text: String,
    job: Option<Job<Vec<Answer>>>,
    answers: Vec<Answer>,
    has_failed: bool,
}

impl Identified {
    pub fn start(
        context: &egui::Context,
        place: (f64, f64),
        place_text: String,
        longitude_latitude: Option<(f64, f64)>,
        layers: Vec<Asked>,
        map: Option<Crs>,
    ) -> Self {
        let job = Job::start(context, move || {
            let answer = |asked: Asked| (asked.layer, ask(&asked, place, map.as_ref()));
            layers.into_iter().map(answer).collect()
        });
        Identified {
            place,
            longitude_latitude,
            place_text,
            job: Some(job),
            answers: Vec::new(),
            has_failed: false,
        }
    }

    pub fn receive(&mut self) {
        if let Some(result) = self.job.as_ref().and_then(Job::result) {
            self.job = None;
            self.has_failed = result.is_none();
            self.answers = result.unwrap_or_default();
        }
    }

    #[cfg(test)]
    pub fn is_waiting(&self) -> bool {
        self.job.is_some()
    }

    pub fn place(&self) -> (f64, f64) {
        self.place
    }

    /// The column and the row of the pixel of a layer there, if it has one.
    pub fn pixel(&self, layer: LayerId) -> Option<(usize, usize)> {
        let (_, answer) = self.answers.iter().find(|(other, _)| *other == layer)?;
        let pixel = answer.as_ref().ok()?.as_ref()?;
        Some((pixel.column, pixel.row))
    }

    /// Says the place again, after the map has moved to another coordinate system or scale.
    pub fn name_place(&mut self, scale: f64) {
        self.place_text = place_text(self.place, scale);
    }

    pub fn draw(&self, painter: &Painter, window: Rect, view: View) {
        let at = view.to_window(window, self.place);
        if !window.expand(20.0).contains(at) {
            return;
        }
        for (width, colour) in [(4.0, Color32::from_black_alpha(170)), (1.8, Color32::WHITE)] {
            painter.circle_stroke(at, 7.0, Stroke::new(width, colour));
        }
        painter.circle_filled(at, 1.5, Color32::WHITE);
    }

    /// Moves the mark to another coordinate system. `None` when it has no place there.
    pub fn moved(mut self, from: &Crs, to: &Crs) -> Option<Self> {
        self.place = *convert_points(from, to, &[self.place])
            .ok()?
            .first()?
            .as_ref()?;
        Some(self)
    }

    /// How much more the second layer has than the first one, when both show one band.
    fn difference(&self, map: &Map, layers: [LayerId; 2]) -> Option<String> {
        let found = layers.map(|id| {
            let (_, answer) = self.answers.iter().find(|(layer, _)| *layer == id)?;
            let pixel = answer.as_ref().ok()?.as_ref()?;
            let layer = map.layer(id)?;
            let LayerData::Raster(raster) = &layer.data else {
                return None;
            };
            let [band] = raster.style.bands()[..] else {
                return None;
            };
            let value = pixel.bands.get(band - 1)?;
            let is_short = raster.info.bands.get(band - 1)?.data_type == "Float32";
            (!pixel.is_hidden).then_some((&layer.name, value, is_short))
        });
        let [
            Some((one, less, is_short)),
            Some((other, more, is_also_short)),
        ] = found
        else {
            return None;
        };
        let difference = difference(less, more, is_short || is_also_short)?;
        Some(format!("{other} minus {one}: {difference}"))
    }

    /// `compared` are two layers whose difference is told too.
    pub fn show(&self, ui: &mut Ui, map: &Map, compared: Option<[LayerId; 2]>) {
        ui.strong(&self.place_text);
        if let Some(place) = self.longitude_latitude {
            ui.label(degrees_text(place));
        }
        if self.job.is_some() {
            ui.spinner();
            return;
        }
        if self.has_failed {
            warning(ui, "Reading the values stopped unexpectedly.");
        }
        let mut is_any = false;
        for (id, answer) in &self.answers {
            let Some(layer) = map.layer(*id) else {
                continue;
            };
            if matches!(answer, Ok(None)) {
                continue;
            }
            is_any = true;
            ui.separator();
            ui.add(egui::Label::new(egui::RichText::new(&layer.name).strong()).truncate());
            match answer {
                Ok(Some(pixel)) => show_pixel(ui, pixel, *id, &layer.data),
                Ok(None) => {}
                Err(problem) => warning(ui, problem),
            }
        }
        if let Some(difference) = compared.and_then(|layers| self.difference(map, layers)) {
            ui.separator();
            ui.add(egui::Label::new(difference).wrap());
        }
        if !is_any && !self.has_failed {
            ui.weak("No layer here.");
        }
    }
}

/// The second value less the first one. `None` where that has no meaning. With `is_short`, one of them is stored in 32 bits, which
/// hold about 8 digits.
fn difference(one: &BandValue, other: &BandValue, is_short: bool) -> Option<String> {
    let number = |band: &BandValue| match band.value {
        _ if band.is_missing => None,
        Number::Complex(..) => None,
        Number::Integer(value) => Some(band.converted.unwrap_or(value as f64)),
        Number::Real(value) => Some(band.converted.unwrap_or(value)),
    };
    let (less, more) = (number(one)?, number(other)?);
    let mut difference = more - less;
    if !difference.is_finite() {
        return None;
    }
    let largest = less.abs().max(more.abs());
    if is_short && largest > 0.0 {
        let decimals = (7.0 - largest.log10().floor()).clamp(0.0, 60.0) as usize;
        difference = format!("{difference:.decimals$}").parse().ok()?;
    }
    if let (Some(one), Some(other)) = (&one.unit, &other.unit)
        && one != other
    {
        return None;
    }
    let sign = if difference > 0.0 { "+" } else { "" };
    let unit = one.unit.as_ref().or(other.unit.as_ref());
    let unit = unit.map(|unit| format!(" {unit}")).unwrap_or_default();
    Some(format!("{sign}{}{unit}", number_text(difference)))
}

fn ask(asked: &Asked, place: (f64, f64), map: Option<&Crs>) -> Result<Option<Pixel>, String> {
    let (_in_use, raster) = asked.file.open()?;
    PlacedRaster::new(raster, map)
        .and_then(|raster| raster.identify(place))
        .map_err(|error| format!("It cannot be read here: {error}"))
}

fn show_pixel(ui: &mut Ui, pixel: &Pixel, layer: LayerId, data: &LayerData) {
    let LayerData::Raster(raster) = data else {
        return;
    };
    if pixel.is_hidden {
        ui.weak("See-through here: the file hides this pixel.");
    }
    egui::Grid::new(("bands", layer))
        .num_columns(2)
        .striped(true)
        .show(ui, |ui| {
            for (index, band) in pixel.bands.iter().enumerate() {
                let is_opacity = raster.info.opacity_band == Some(index + 1);
                ui.label(band_name(index + 1, band, is_opacity));
                ui.label(value_text(band));
                ui.end_row();
            }
        });
    let text = format!("Column {}, row {}", pixel.column, pixel.row);
    ui.weak(text)
        .on_hover_text("Of the pixel, counted from 0 at the top left corner");
}

fn band_name(number: usize, band: &BandValue, is_opacity: bool) -> String {
    match &band.name {
        Some(name) => format!("Band {number}: {name}"),
        None if is_opacity => format!("Band {number}: opacity"),
        None => format!("Band {number}"),
    }
}

fn value_text(band: &BandValue) -> String {
    let unit = match &band.unit {
        Some(unit) => format!(" {unit}"),
        None => String::new(),
    };
    match band.converted {
        _ if band.is_missing => format!("no data ({})", band.value),
        Some(converted) => format!(
            "{}{unit} (stored as {})",
            number_text(converted),
            band.value
        ),
        None => format!("{}{unit}", band.value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_difference_has_the_digits_that_the_files_hold() {
        let band = |value: f64, unit: Option<&str>| BandValue {
            name: None,
            value: Number::Real(value),
            is_missing: false,
            converted: None,
            unit: unit.map(str::to_owned),
        };
        let (low, high) = (band(-19.604818, None), band(100.39518, Some("m")));
        assert_eq!(difference(&low, &high, true).unwrap(), "+120 m");
        assert_eq!(difference(&low, &high, false).unwrap(), "+119.999998 m");
        assert_eq!(difference(&high, &low, true).unwrap(), "-120 m");
        assert_eq!(difference(&low, &low, true).unwrap(), "0");
        assert_eq!(
            difference(&band(1e-9, None), &band(3e-9, None), true).unwrap(),
            "+0.000000002"
        );
        assert!(difference(&high, &band(1.0, Some("ft")), false).is_none());
        let missing = BandValue {
            is_missing: true,
            ..band(0.0, None)
        };
        assert!(difference(&low, &missing, false).is_none());
    }

    #[test]
    fn a_value_is_shown_with_what_the_file_says_about_it() {
        let band = BandValue {
            name: Some("warmth".into()),
            value: Number::Integer(215),
            is_missing: false,
            converted: Some(215.0 * 0.1 - 20.0),
            unit: Some("°C".into()),
        };
        assert_eq!(value_text(&band), "1.5 °C (stored as 215)");
        assert_eq!(band_name(2, &band, false), "Band 2: warmth");
        let missing = BandValue {
            name: None,
            value: Number::Real(-9999.0),
            is_missing: true,
            converted: None,
            ..band
        };
        assert_eq!(value_text(&missing), "no data (-9999)");
        assert_eq!(band_name(4, &missing, true), "Band 4: opacity");
    }
}
