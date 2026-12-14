//! What a file says about itself, to be changed: the coordinate system, the nodata value, the bands and the metadata.

use eframe::egui::{self, Ui};
use geotiffy_core::{BandDescription, Crs, Description};

use crate::app::layers::{note, warning};
use crate::app::making::field;
use crate::app::panels::{name, name_field};
use crate::app::styling::{choice, labelled};

/// All of it as text, while it is being typed.
#[derive(Debug, Clone, PartialEq)]
struct Form {
    crs: Option<Crs>,
    nodata: String,
    bands: Vec<BandForm>,
    metadata: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
struct BandForm {
    name: String,
    unit: String,
    scale: String,
    offset: String,
}

impl Form {
    fn of(description: &Description) -> Self {
        let bands = description.bands.iter().map(|band| BandForm {
            name: band.name.clone(),
            unit: band.unit.clone(),
            scale: band.scale.to_string(),
            offset: band.offset.to_string(),
        });
        Form {
            crs: description.crs.clone(),
            nodata: (description.nodata).map_or_else(String::new, |nodata| nodata.to_string()),
            bands: bands.collect(),
            metadata: description.metadata.clone(),
        }
    }

    fn description(&self) -> Result<Description, String> {
        let number = |text: &str, what: &str| {
            let number: Option<f64> = text.trim().parse().ok();
            number.ok_or_else(|| format!("The {what} has to be a number"))
        };
        let bands = self.bands.iter().map(|band| {
            Ok(BandDescription {
                name: band.name.clone(),
                unit: band.unit.clone(),
                scale: number(&band.scale, "scale")?,
                offset: number(&band.offset, "offset")?,
            })
        });
        Ok(Description {
            crs: self.crs.clone(),
            nodata: match self.nodata.trim() {
                "" => None,
                text => Some(number(text, "nodata value")?),
            },
            bands: bands.collect::<Result<_, String>>()?,
            metadata: self.metadata.clone(),
        })
    }
}

/// What the user has typed for a layer.
pub struct About {
    /// As the file says it now.
    own: Form,
    typed: Form,
    band: usize,
    /// Whether the pixels with the old nodata value get the new one.
    change_pixels: bool,
    code: String,
    code_problem: Option<String>,
}

impl About {
    pub fn new(description: &Description) -> Self {
        let own = Form::of(description);
        About {
            typed: own.clone(),
            own,
            band: 0,
            change_pixels: true,
            code: String::new(),
            code_problem: None,
        }
    }

    /// Takes over what the file says by now. What is being typed stays, when that has not changed.
    pub fn follow(&mut self, description: &Description) {
        let own = Form::of(description);
        if own != self.own {
            *self = About {
                band: self.band,
                change_pixels: self.change_pixels,
                ..About::new(description)
            };
        }
    }

    /// Returns what the file is to say, once the user says so, and whether the pixels with the old nodata value change too.
    pub fn show(&mut self, ui: &mut Ui, is_possible: bool) -> Option<(Description, bool)> {
        self.show_crs(ui);
        let hint = "The value that marks pixels without data. Leave it empty when there is none";
        field(ui, "No data:", &mut self.typed.nodata, "none", hint);
        let is_other = self.typed.nodata.trim() != self.own.nodata;
        if is_other && !self.own.nodata.is_empty() && !self.typed.nodata.trim().is_empty() {
            let text = format!("Also change the pixels that have {}", self.own.nodata);
            ui.checkbox(&mut self.change_pixels, text);
        }
        if is_other && !self.own.nodata.is_empty() && !self.change_pixels
            || is_other && self.typed.nodata.trim().is_empty()
        {
            let text = format!("Pixels with {} count as data then.", self.own.nodata);
            note(ui, &text);
        }
        self.show_bands(ui);
        self.show_metadata(ui);

        let described = self.typed.description();
        let is_changed = self.typed != self.own;
        if let (Err(problem), true) = (&described, is_changed) {
            warning(ui, problem);
        }
        let mut taken = None;
        ui.horizontal(|ui| {
            let can_take = is_possible && is_changed && described.is_ok();
            let button = egui::Button::new("Change what it says");
            if ui.add_enabled(can_take, button).clicked()
                && let Ok(description) = described
            {
                taken = Some((description, self.change_pixels));
            }
            if ui
                .add_enabled(is_changed, egui::Button::new("As before"))
                .clicked()
            {
                self.typed = self.own.clone();
                self.code_problem = None;
            }
        });
        taken
    }

    fn show_crs(&mut self, ui: &mut Ui) {
        let text = match &self.typed.crs {
            None => "none".into(),
            Some(Crs {
                name,
                epsg: Some(code),
                ..
            }) => format!("{name} (EPSG:{code})"),
            Some(crs) => crs.name.clone(),
        };
        labelled(ui, "System:", |ui, _| {
            ui.add(egui::Label::new(text).wrap());
        });
        labelled(ui, "Correct it:", |ui, label| {
            let edit = egui::TextEdit::singleline(&mut self.code)
                .desired_width(80.0)
                .hint_text("EPSG");
            let edit = ui.add(edit).labelled_by(label);
            let is_entered =
                edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let button = ui.button("Take it");
            name(&button, "Take the coordinate system");
            if button.clicked() || is_entered {
                let code = self.code.trim().trim_start_matches("EPSG:").parse();
                let crs = code
                    .map_err(|_| "A code is a number, such as 25832".to_owned())
                    .and_then(|code| Crs::from_epsg(code).map_err(|error| error.to_string()));
                self.code_problem = crs.as_ref().err().cloned();
                if let Ok(crs) = crs {
                    self.typed.crs = Some(crs);
                    self.code.clear();
                }
            }
        });
        if let Some(problem) = &self.code_problem {
            warning(ui, problem);
        }
        if self.typed.crs != self.own.crs {
            note(
                ui,
                "This only corrects where the file says it lies. To convert the pixels to another system, use Export.",
            );
        }
    }

    fn show_bands(&mut self, ui: &mut Ui) {
        let bands = &mut self.typed.bands;
        if bands.is_empty() {
            return;
        }
        self.band = self.band.min(bands.len() - 1);
        if bands.len() > 1 {
            let label = |index: usize, band: &BandForm| match band.name.is_empty() {
                true => format!("{}", index + 1),
                false => format!("{}: {}", index + 1, band.name),
            };
            let chosen = label(self.band, &bands[self.band]);
            choice(ui, "Of band:", &chosen, |ui| {
                for (index, band) in bands.iter().enumerate() {
                    ui.selectable_value(&mut self.band, index, label(index, band));
                }
            });
        }
        let band = &mut bands[self.band];
        field(ui, "Name:", &mut band.name, "none", "What the band holds");
        field(ui, "Unit:", &mut band.unit, "none", "Such as m");
        let hint = "A stored value times the scale, plus the offset, is what it stands for";
        field(ui, "Scale:", &mut band.scale, "1", hint);
        field(ui, "Offset:", &mut band.offset, "0", hint);
    }

    fn show_metadata(&mut self, ui: &mut Ui) {
        let entries = &mut self.typed.metadata;
        egui::CollapsingHeader::new(format!("Metadata: {}", entries.len()))
            .id_salt("metadata")
            .show(ui, |ui| {
                let mut removed = None;
                let height = ui.spacing().interact_size.y;
                egui::ScrollArea::vertical()
                    .id_salt("metadata entries")
                    .max_height(240.0)
                    .show_rows(ui, height, entries.len(), |ui, rows| {
                        for row in rows {
                            let (key, value) = &mut entries[row];
                            ui.horizontal(|ui| {
                                let remove = ui.small_button("×");
                                name(&remove, &format!("Remove entry {}", row + 1));
                                if remove.clicked() {
                                    removed = Some(row);
                                }
                                let part = ui.available_width() * 0.4;
                                for (text, width, what) in
                                    [(key, part, "Name"), (value, f32::INFINITY, "Text")]
                                {
                                    let label = format!("{what} of entry {}", row + 1);
                                    let edit = egui::TextEdit::singleline(text)
                                        .hint_text(what)
                                        .desired_width(width);
                                    let edit = ui.add(edit);
                                    name_field(&edit, &label, text);
                                }
                            });
                        }
                    });
                if let Some(row) = removed {
                    entries.remove(row);
                }
                if ui.button("Add an entry").clicked() {
                    entries.push(Default::default());
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn description() -> Description {
        Description {
            crs: None,
            nodata: Some(-9999.0),
            bands: vec![BandDescription {
                name: "height".into(),
                unit: "m".into(),
                scale: 0.1,
                offset: 0.0,
            }],
            metadata: vec![("pilot".into(), "Kim".into())],
        }
    }

    #[test]
    fn what_is_typed_says_the_same_as_the_file_until_it_is_changed() {
        let own = description();
        let mut about = About::new(&own);
        assert_eq!(about.typed.description().unwrap(), own);
        about.typed.nodata = " ".into();
        assert_eq!(about.typed.description().unwrap().nodata, None);
        about.typed.nodata = "nan".into();
        assert!(about.typed.description().unwrap().nodata.unwrap().is_nan());
        about.typed.bands[0].scale = "a lot".into();
        let problem = about.typed.description().unwrap_err();
        assert_eq!(problem, "The scale has to be a number");
    }

    #[test]
    fn what_is_being_typed_stays_until_the_file_says_something_else() {
        let mut own = description();
        let mut about = About::new(&own);
        about.typed.bands[0].unit = "ft".into();
        about.follow(&own);
        assert_eq!(about.typed.bands[0].unit, "ft");
        own.nodata = Some(0.0);
        about.follow(&own);
        assert_eq!(about.typed.nodata, "0");
        assert_eq!(about.typed.bands[0].unit, "m");
    }
}
