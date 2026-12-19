//! The panel to make a new file from layers in.

use std::collections::HashMap;
use std::path::PathBuf;

use eframe::egui::{self, Ui};
use geotiffy_core::{Joining, LayerId, RasterInfo};

use super::layers::{Action, note};
use super::making::{Around, Maker, Making, Model, Recipe, numbers_of};
use super::sources::Candidate;
use super::styling::{band_name, choice};

/// What the new file is made from.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Origin {
    #[default]
    One,
    Merged,
    Stacked,
}

impl Origin {
    const ALL: [Origin; 3] = [Origin::One, Origin::Merged, Origin::Stacked];

    fn name(self) -> &'static str {
        match self {
            Origin::One => "One layer",
            Origin::Merged => "Several layers, merged",
            Origin::Stacked => "Several layers, as bands",
        }
    }

    fn recipe(self) -> Recipe {
        match self {
            Origin::One => Recipe::Convert,
            Origin::Merged => Recipe::Join(Joining::OnTop),
            Origin::Stacked => Recipe::Join(Joining::AsBands),
        }
    }
}

pub struct Exporting {
    origin: Origin,
    /// The one to use when it is one.
    layer: Option<LayerId>,
    /// Whether to use a layer when there are several. Those that the map shows are used until the user says otherwise.
    wanted: HashMap<LayerId, bool>,
    /// Files that were made of several layers. They would cover what they are made from, so they are not used by themselves.
    joined: Vec<PathBuf>,
    pub making: Making,
}

impl Exporting {
    pub fn new() -> Self {
        Exporting {
            origin: Origin::One,
            layer: None,
            wanted: HashMap::new(),
            joined: Vec::new(),
            making: Making::new(Maker::Export),
        }
    }

    pub fn choose(&mut self, layer: LayerId) {
        self.origin = Origin::One;
        self.layer = Some(layer);
    }

    /// A file that was made of several layers.
    pub fn remember_joined(&mut self, file: PathBuf) {
        self.joined.push(file);
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        rasters: &[Candidate],
        around: Around,
        actions: &mut Vec<Action>,
    ) {
        if rasters.is_empty() {
            self.making.rest();
            ui.weak("No raster layers yet.");
            self.making.show_progress(ui);
            return;
        }
        let used = self.show_sources(ui, rasters);
        // It says what the result is like where nothing else is chosen.
        let first = *used.first().unwrap_or(&&rasters[0]);
        let info = first.info;
        let of = (self.origin == Origin::One).then_some(first.layer());
        // Whole files become bands, so there are none to choose.
        let bands = match self.origin {
            Origin::Stacked => 0,
            _ => info.bands.len(),
        };
        let making = &mut self.making;
        making.begin(("export", of), bands);
        ui.separator();
        let model = Model {
            name: match self.origin {
                Origin::One => "the file",
                _ => first.name,
            },
            info,
        };
        making.show_area(ui, model, around, actions);
        ui.separator();
        making.show_grid(ui, model, around);
        making.show_gaps(ui);
        ui.separator();
        show_bands(ui, info, making.bands());
        let same = match self.origin {
            Origin::One => "Same as the file",
            _ => "Same as the files",
        };
        making.show_numbers(ui, same, numbers_of(info, 1));
        ui.separator();
        making.show_storage(ui);
        ui.separator();
        let sources = used.iter().map(|it| it.source.clone()).collect();
        making.ask(self.origin.recipe(), sources, around);
        let hint = "Writes a new file and adds it to the map. Those of the layers stay as they are";
        making.show_end(ui, "Export to a file", hint, actions);
    }

    /// Lets the user choose what the new file is made from. Returns it in the order that it is joined in.
    fn show_sources<'a, 'b>(
        &mut self,
        ui: &mut Ui,
        rasters: &'a [Candidate<'b>],
    ) -> Vec<&'a Candidate<'b>> {
        if rasters.len() < 2 {
            self.origin = Origin::One;
        } else {
            choice(ui, "Use:", self.origin.name(), |ui| {
                for origin in Origin::ALL {
                    ui.selectable_value(&mut self.origin, origin, origin.name());
                }
            });
        }
        if self.origin == Origin::One {
            let chosen = rasters.iter().find(|it| Some(it.layer()) == self.layer);
            let chosen = chosen.unwrap_or(&rasters[0]);
            self.layer = Some(chosen.layer());
            choice(ui, "Layer:", chosen.name, |ui| {
                for other in rasters {
                    ui.selectable_value(&mut self.layer, Some(other.layer()), other.name);
                }
            });
            return vec![chosen];
        }
        let mut used = Vec::new();
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical()
            .id_salt("layers to join")
            .max_height(height * 8.0)
            .show(ui, |ui| {
                for raster in rasters {
                    let wanted = self.wanted.get(&raster.layer()).copied();
                    let mut is_wanted = wanted.unwrap_or_else(|| {
                        raster.is_visible && !self.joined.contains(&raster.info.path)
                    });
                    let text = format!("Use {}", raster.name);
                    if ui.checkbox(&mut is_wanted, text).changed() {
                        self.wanted.insert(raster.layer(), is_wanted);
                    }
                    if is_wanted {
                        used.push(raster);
                    }
                }
            });
        match self.origin {
            Origin::Merged => {
                note(ui, "They cover each other as on the map.");
                used.reverse();
            }
            _ => note(
                ui,
                "The bands of the uppermost come first. Drag layers to change the order.",
            ),
        }
        used
    }
}

fn show_bands(ui: &mut Ui, info: &RasterInfo, bands: &mut [(usize, bool)]) {
    if bands.len() < 2 {
        return;
    }
    let kept = bands.iter().filter(|(_, is_kept)| *is_kept).count();
    egui::CollapsingHeader::new(format!("Bands: {kept} of {}", bands.len()))
        .id_salt("bands to keep")
        .show(ui, |ui| {
            let mut moved = None;
            let height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical()
                .id_salt("bands")
                .max_height(240.0)
                .show_rows(ui, height, bands.len(), |ui, rows| {
                    for place in rows {
                        let (band, is_kept) = &mut bands[place];
                        ui.horizontal(|ui| {
                            let button = egui::Button::new("Up").small();
                            let button = ui.add_enabled(place > 0, button);
                            super::panels::name(&button, &format!("Move band {band} up"));
                            if button.clicked() {
                                moved = Some(place);
                            }
                            ui.checkbox(is_kept, format!("Band {}", band_name(info, *band)));
                        });
                    }
                });
            if let Some(place) = moved {
                bands.swap(place - 1, place);
            }
        });
}
