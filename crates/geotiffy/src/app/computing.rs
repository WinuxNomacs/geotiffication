//! The tools of the panel "Analyse" that compute a new file: formulas, tables of new values, and the removal of small patches.

use eframe::egui::text::{CCursor, CCursorRange, LayoutJob};
use eframe::egui::{self, Ui};
use geotiffy_core::{Colours, Formula, Numbers, Patches, Reclassification, Row, Task};

use super::layers::{Action, note, warning};
use super::making::{Around, Maker, Making, Model, Recipe, field, numbers_of};
use super::panels;
use super::sources::Candidate;
use super::styling::{band_name, choice};

/// What a formula can use: as it is listed, what it puts into the formula, and what it does.
const FUNCTIONS: [(&str, &str, &str); 24] = [
    (
        "if(test, then, else)",
        "if()",
        "One of two values. Only the one that is taken has to be there",
    ),
    (
        "ifmissing(a, other)",
        "ifmissing()",
        "Another value where there is no data",
    ),
    ("nodata", "nodata", "No value at all"),
    ("a AND b", " AND ", "1 when both are true, otherwise 0"),
    ("a OR b", " OR ", "1 when one is true, otherwise 0"),
    ("NOT a", "NOT ", "1 when it is not true, otherwise 0"),
    ("min(a, b, ...)", "min()", "The lowest"),
    ("max(a, b, ...)", "max()", "The highest"),
    ("abs(a)", "abs()", "The value without its sign"),
    (
        "round(a, step)",
        "round()",
        "To whole numbers, or to multiples of the step",
    ),
    (
        "rescale(a, low, high, newlow, newhigh)",
        "rescale()",
        "Moves a range onto another one",
    ),
    (
        "sqrt(a)",
        "sqrt()",
        "The square root. No data for negative values",
    ),
    (
        "ln(a)",
        "ln()",
        "The natural logarithm. No data for values up to 0",
    ),
    (
        "log10(a)",
        "log10()",
        "The logarithm to base 10. No data for values up to 0",
    ),
    ("exp(a)", "exp()", "e to the power of the value"),
    ("sin(a)", "sin()", "Of an angle in radians"),
    ("cos(a)", "cos()", "Of an angle in radians"),
    ("tan(a)", "tan()", "Of an angle in radians"),
    ("asin(a)", "asin()", "The angle in radians"),
    ("acos(a)", "acos()", "The angle in radians"),
    ("atan(a)", "atan()", "The angle in radians"),
    (
        "atan2(y, x)",
        "atan2()",
        "The angle of a direction in radians",
    ),
    ("pi", "pi", "3.14159..."),
    ("a ^ b", "^", "To the power of"),
];

/// What the user has typed for each of the tools.
pub struct Computing {
    formula: String,
    /// From, up to and the new value.
    rows: Vec<[String; 3]>,
    keeps_others: bool,
    smallest: String,
    with_corners: bool,
    pub making: Making,
}

/// The band of a layer that a tool works on.
#[derive(Clone, Copy)]
pub struct Chosen<'a, 'b> {
    pub raster: &'a Candidate<'b>,
    pub band: usize,
}

impl Computing {
    pub fn new() -> Self {
        Computing {
            formula: String::new(),
            rows: vec![Default::default()],
            keeps_others: true,
            smallest: "10".into(),
            with_corners: false,
            making: Making::new(Maker::Analysis),
        }
    }

    #[cfg(test)]
    pub fn formula(&self) -> &str {
        &self.formula
    }

    #[cfg(test)]
    pub fn rows(&self) -> &[[String; 3]] {
        &self.rows
    }

    pub fn show_formula(
        &mut self,
        ui: &mut Ui,
        rasters: &[Candidate],
        around: Around,
        actions: &mut Vec<Action>,
    ) {
        let names = names(rasters);
        let called: Vec<&str> = names.iter().map(String::as_str).collect();
        self.edit_formula(ui, rasters, &called);
        let read = Formula::parse(&self.formula)
            .and_then(|formula| formula.uses(&called).map(|used| (formula, used)));
        let first = match &read {
            Ok((_, used)) => &rasters[used[0]],
            Err(_) => &rasters[0],
        };
        self.making.begin(("calculate", None), 0);
        self.show_new_file(ui, first, around, "What suits", None, actions);
        match read {
            Err(_) if self.formula.trim().is_empty() => {
                self.making.rest();
                note(
                    ui,
                    "Type a formula, such as \"surface@1\" - \"ground@1\". The buttons put in the bands of the layers.",
                );
            }
            Err(mistake) => {
                self.making.rest();
                warning(ui, &format!("The formula is wrong {mistake}."));
            }
            Ok((formula, used)) => {
                let place = |index| used.iter().position(|it| *it == index).unwrap_or(0);
                let sources = used.iter().map(|it| rasters[*it].source.clone());
                let recipe = Recipe::Compute {
                    task: Box::new(Task::Calculate(formula)),
                    names: (names.iter().enumerate())
                        .map(|(index, name)| (name.clone(), place(index)))
                        .collect(),
                };
                self.making.ask(recipe, sources.collect(), around);
            }
        }
        self.show_end(ui, actions);
    }

    /// The text, and buttons that put something into it where the cursor is.
    fn edit_formula(&mut self, ui: &mut Ui, rasters: &[Candidate], names: &[&str]) {
        let label = ui.label("Formula:");
        let id = ui.scope_id().with("formula");
        // Underlines what cannot be read.
        let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
            let text = text.as_str();
            let wrong = Formula::parse(text).and_then(|formula| formula.uses(names).map(|_| ()));
            let wrong = wrong.map_or_else(|mistake| mistake.place, |()| 0..0);
            let font = egui::TextStyle::Monospace.resolve(ui.style());
            let plain = egui::TextFormat::simple(font, ui.visuals().text_color());
            let marked = egui::TextFormat {
                underline: egui::Stroke::new(2.0, ui.visuals().error_fg_color),
                ..plain.clone()
            };
            let mut job = LayoutJob::default();
            job.wrap.max_width = width;
            for (part, format) in [
                (&text[..wrong.start], &plain),
                (&text[wrong.clone()], &marked),
                (&text[wrong.end..], &plain),
            ] {
                if !part.is_empty() {
                    job.append(part, 0.0, format.clone());
                }
            }
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        };
        let edit = egui::TextEdit::multiline(&mut self.formula)
            .id(id)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .layouter(&mut layouter);
        ui.add(edit).labelled_by(label.id);

        let mut put = None;
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical()
            .id_salt("bands for the formula")
            .max_height(height * 5.0)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.menu_button("Functions", |ui| {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            for (shown, text, hint) in FUNCTIONS {
                                if ui.button(shown).on_hover_text(hint).clicked() {
                                    put = Some(text.to_owned());
                                    ui.close();
                                }
                            }
                        });
                    });
                    for (raster, name) in rasters.iter().zip(names) {
                        let label = format!("Use the values of {name}");
                        let count = raster.info.bands.len();
                        if count == 1 {
                            let button = ui.button(*name);
                            panels::name(&button, &label);
                            if button.clicked() {
                                put = Some(format!("\"{name}@1\""));
                            }
                            continue;
                        }
                        let menu = ui.menu_button(*name, |ui| {
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                for band in 1..=count {
                                    let text = format!("Band {}", band_name(raster.info, band));
                                    if ui.button(text).clicked() {
                                        put = Some(format!("\"{name}@{band}\""));
                                        ui.close();
                                    }
                                }
                            });
                        });
                        panels::name(&menu.response, &label);
                    }
                });
            });
        if let Some(text) = put {
            self.put_in(ui, id, &text);
        }
    }

    /// Puts a text where the cursor is, or in place of what is selected.
    fn put_in(&mut self, ui: &Ui, id: egui::Id, text: &str) {
        let context = ui.ctx();
        let mut state = egui::TextEdit::load_state(context, id).unwrap_or_default();
        let end = self.formula.chars().count();
        let range = match state.cursor.char_range() {
            Some(range) => {
                let (one, other) = (range.primary.index.0, range.secondary.index.0);
                one.min(other).min(end)..one.max(other).min(end)
            }
            None => end..end,
        };
        let byte = |place: usize| {
            let mut letters = self.formula.char_indices();
            letters.nth(place).map_or(self.formula.len(), |(at, _)| at)
        };
        let bytes = byte(range.start)..byte(range.end);
        self.formula.replace_range(bytes, text);
        // Between the brackets of a function.
        let inside = usize::from(text.ends_with("()"));
        let cursor = CCursor::new(range.start + text.chars().count() - inside);
        (state.cursor).set_char_range(Some(CCursorRange::one(cursor)));
        state.store(context, id);
        context.memory_mut(|memory| memory.request_focus(id));
    }

    pub fn show_table(
        &mut self,
        ui: &mut Ui,
        chosen: Chosen,
        around: Around,
        actions: &mut Vec<Action>,
    ) {
        let Chosen { raster, band } = chosen;
        self.edit_rows(ui);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Add a row").clicked() {
                let from = self.rows.last().map_or("", |row| &row[1]).to_owned();
                self.rows.push([from, String::new(), String::new()]);
            }
            let hint =
                "A CSV file. Each line holds from, up to and the new value, or an old and a new value";
            if ui.button("Load a table").on_hover_text(hint).clicked() {
                actions.push(Action::LoadTable);
            }
            let classes = match &raster.style.colours {
                Colours::Classes(classes) if classes.channel.band == band => Some(classes),
                _ => None,
            };
            let button = egui::Button::new("Take the classes of the layer");
            let button = ui
                .add_enabled(classes.is_some(), button)
                .on_hover_text("The limits in its style, numbered from 1")
                .on_disabled_hover_text("Its style does not show this band in classes");
            if button.clicked()
                && let Some(classes) = classes
            {
                let conversion = raster.info.bands[band - 1].conversion;
                self.use_rows(&Reclassification::rows_of(classes, conversion));
            }
        });
        let name = |keeps: bool| match keeps {
            true => "Stay as they are",
            false => "Become no data",
        };
        choice(ui, "Others:", name(self.keeps_others), |ui| {
            for keeps in [true, false] {
                ui.selectable_value(&mut self.keeps_others, keeps, name(keeps));
            }
        });
        self.making.begin(("reclassify", Some(raster.layer())), 0);
        self.show_new_file(ui, raster, around, "What suits", None, actions);
        let task = self.table().map(|table| Task::Reclassify { band, table });
        self.use_one(ui, raster, around, task);
        self.show_end(ui, actions);
    }

    fn edit_rows(&mut self, ui: &mut Ui) {
        const TITLES: [&str; 3] = ["From", "Up to", "New value"];
        let height = ui.spacing().interact_size.y;
        let width = ((ui.available_width() - 64.0) / 3.0).clamp(48.0, 120.0);
        ui.horizontal(|ui| {
            for title in TITLES {
                let size = egui::vec2(width, height);
                let left = egui::Layout::left_to_right(egui::Align::Center);
                ui.allocate_ui_with_layout(size, left, |ui| {
                    ui.set_min_width(width);
                    ui.strong(title);
                });
            }
        });
        let mut removed = None;
        egui::ScrollArea::vertical()
            .id_salt("rows of the table")
            .max_height(height * 10.0)
            .show_rows(ui, height, self.rows.len(), |ui, places| {
                for place in places {
                    ui.horizontal(|ui| {
                        let empty = ["lowest", "highest", "no data"];
                        for (column, text) in self.rows[place].iter_mut().enumerate() {
                            let edit = egui::TextEdit::singleline(text)
                                .id_salt((place, column))
                                .hint_text(empty[column])
                                .min_size(egui::vec2(width, 0.0))
                                .desired_width(width - 8.0);
                            let edit = ui.add(edit);
                            let name = format!("{} in row {}", TITLES[column], place + 1);
                            let context = ui.ctx();
                            context.accesskit_node_builder(edit.id, |node| node.set_label(name));
                        }
                        let button = ui.small_button("x").on_hover_text("Remove this row");
                        panels::name(&button, &format!("Remove row {}", place + 1));
                        if button.clicked() {
                            removed = Some(place);
                        }
                    });
                }
            });
        if let Some(place) = removed {
            self.rows.remove(place);
        }
        note(
            ui,
            "A value on a limit belongs to the row that begins there.",
        );
    }

    /// Fills the table, in place of what it holds.
    pub fn use_rows(&mut self, rows: &[Row]) {
        let text = |value: Option<f64>| value.map_or_else(String::new, |value| value.to_string());
        let rows = (rows.iter()).map(|row| [text(row.from), text(row.to), text(row.new)]);
        self.rows = rows.collect();
    }

    /// What is typed, or why that is no table.
    fn table(&self) -> Result<Reclassification, String> {
        let mut rows = Vec::with_capacity(self.rows.len());
        for (index, texts) in self.rows.iter().enumerate() {
            let number = index + 1;
            if texts.iter().all(|text| text.trim().is_empty()) {
                return Err(format!("Row {number} is empty."));
            }
            let mut values = [None; 3];
            for (value, text) in values.iter_mut().zip(texts) {
                let text = text.trim();
                if !text.is_empty() {
                    let read = text.parse().ok().filter(|it: &f64| it.is_finite());
                    let wrong = || format!("\"{text}\" in row {number} is not a number.");
                    *value = Some(read.ok_or_else(wrong)?);
                }
            }
            let [from, to, new] = values;
            rows.push(Row { from, to, new });
        }
        Reclassification::new(rows, self.keeps_others)
            .map_err(|error| format!("It cannot be done: {error}."))
    }

    pub fn show_patches(
        &mut self,
        ui: &mut Ui,
        chosen: Chosen,
        around: Around,
        actions: &mut Vec<Action>,
    ) {
        let hint = "The number of pixels from which on a patch stays";
        field(ui, "Keep from:", &mut self.smallest, "pixels", hint);
        ui.checkbox(&mut self.with_corners, "Corners connect pixels too");
        note(
            ui,
            "Patches of fewer pixels get the value of the largest one beside them. For classes and other whole numbers.",
        );
        let Chosen { raster, band } = chosen;
        self.making.begin(("patches", Some(raster.layer())), 0);
        let own = numbers_of(raster.info, band);
        self.show_new_file(ui, raster, around, "Same as the file", own, actions);
        let task = match self.smallest.trim().parse() {
            Ok(smallest) => Ok(Task::RemovePatches {
                band,
                patches: Patches {
                    smallest,
                    with_corners: self.with_corners,
                },
            }),
            Err(_) => Err("The size from which on patches stay has to be a whole number.".into()),
        };
        self.use_one(ui, raster, around, task);
        self.show_end(ui, actions);
    }

    /// Asks for what comes of one layer, or says why that cannot be done.
    fn use_one(
        &mut self,
        ui: &mut Ui,
        raster: &Candidate,
        around: Around,
        task: Result<Task, String>,
    ) {
        match task {
            Ok(task) => {
                let recipe = Recipe::Compute {
                    task: Box::new(task),
                    names: vec![(raster.name.to_owned(), 0)],
                };
                (self.making).ask(recipe, vec![raster.source.clone()], around);
            }
            Err(problem) => {
                self.making.rest();
                warning(ui, &problem);
            }
        }
    }

    /// How the file is written. Seldom needed, so it begins closed.
    fn show_new_file(
        &mut self,
        ui: &mut Ui,
        model: &Candidate,
        around: Around,
        same: &str,
        own: Option<Numbers>,
        actions: &mut Vec<Action>,
    ) {
        let model = Model {
            name: model.name,
            info: model.info,
        };
        let making = &mut self.making;
        ui.separator();
        egui::CollapsingHeader::new("Area, pixels and storage")
            .id_salt("the new file")
            .show(ui, |ui| {
                making.show_area(ui, model, around, actions);
                making.show_grid(ui, model, around);
                making.show_numbers(ui, same, own);
                making.show_storage(ui);
                if ui.button("Start over").clicked() {
                    making.start_over();
                }
            });
        ui.separator();
    }

    fn show_end(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let hint = "Writes a new file and adds it to the map. Those of the layers stay as they are";
        (self.making).show_end(ui, "Write to a file", hint, actions);
    }
}

/// What a formula calls the layers: their names, changed where it could not read them or tell them apart.
fn names(rasters: &[Candidate]) -> Vec<String> {
    let mut names: Vec<String> = Vec::with_capacity(rasters.len());
    for raster in rasters {
        let name = raster.name.replace('"', "'");
        let mut unique = name.clone();
        let mut number = 2;
        while names.contains(&unique) {
            unique = format!("{name} ({number})");
            number += 1;
        }
        names.push(unique);
    }
    names
}
