//! The panel to look into the values of layers, and what its tools have found: histograms, profiles and counted values.
//! The tools that make a new file are in `computing.rs`.

use std::collections::HashMap;

use eframe::egui::{self, Ui};
use geotiffy_core::{
    Colours, Counted, Crs, Finish, Histogram, LayerId, PlacedRaster, Profile, ProfileValues,
    RasterInfo, Ruler,
};

use super::chart::{self, Line, MOST_LINES};
use super::computing::{Chosen, Computing};
use super::jobs::{Job, Progress};
use super::layers::{Action, note, warning};
use super::making::Around;
use super::measuring::{Kind, Measuring, area_text, length_text};
use super::open_raster;
use super::sources::{Candidate, Source};
use super::status::number_text;
use super::styling::{band_name, choice};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Tool {
    #[default]
    Histogram,
    Profile,
    Count,
    Calculate,
    Reclassify,
    RemovePatches,
    Terrain,
    Colours,
    Contours,
}

impl Tool {
    const ALL: [Tool; 9] = [
        Tool::Histogram,
        Tool::Profile,
        Tool::Count,
        Tool::Calculate,
        Tool::Reclassify,
        Tool::RemovePatches,
        Tool::Terrain,
        Tool::Colours,
        Tool::Contours,
    ];

    fn makes_file(self) -> bool {
        match self {
            Tool::Histogram | Tool::Profile | Tool::Count => false,
            Tool::Calculate
            | Tool::Reclassify
            | Tool::RemovePatches
            | Tool::Terrain
            | Tool::Colours
            | Tool::Contours => true,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Tool::Histogram => "Histogram",
            Tool::Profile => "Profile along a line",
            Tool::Count => "Count values",
            Tool::Calculate => "Calculate",
            Tool::Reclassify => "Reclassify",
            Tool::RemovePatches => "Remove small patches",
            Tool::Terrain => "Terrain",
            Tool::Colours => "Colours of the style",
            Tool::Contours => "Contours",
        }
    }
}

/// What a chart is to show.
#[derive(Clone, PartialEq)]
enum Question {
    Histogram {
        source: Source,
        band: usize,
        finish: Finish,
    },
    Profile {
        line: Vec<(f64, f64)>,
        map: Option<Crs>,
        /// With their bands.
        sources: Vec<(Source, usize)>,
    },
}

enum Answer {
    /// `None` when there is no data.
    Histogram(Option<Histogram>),
    Profile(Profile, Vec<(LayerId, Result<ProfileValues, String>)>),
}

impl Question {
    fn answer(self) -> Result<Answer, String> {
        match self {
            Question::Histogram {
                source,
                band,
                finish,
            } => {
                let raster = open_raster(&source.file, source.overviews.as_deref())?;
                let conversion = conversion(raster.info(), band);
                (raster.quick_histogram(band, &finish))
                    .map(|it| Answer::Histogram(it.map(|it| it.converted(conversion))))
                    .map_err(|error| format!("It cannot be read: {error}"))
            }
            Question::Profile { line, map, sources } => {
                let open = |source: &Source| {
                    let raster = open_raster(&source.file, source.overviews.as_deref())?;
                    PlacedRaster::new(raster, map.as_ref()).map_err(|error| error.to_string())
                };
                let rasters: Vec<_> = (sources.iter())
                    .map(|(source, band)| (source.layer, *band, open(source)))
                    .collect();
                let sizes = (rasters.iter())
                    .filter_map(|(_, _, raster)| raster.as_ref().ok())
                    .map(PlacedRaster::pixel_size);
                let finest = sizes.fold(f64::INFINITY, f64::min);
                // When none can be opened, each says why.
                let step = if finest.is_finite() { finest } else { f64::MAX };
                // As in the window, a map with an incomplete system is flat.
                let profile = Ruler::new(map.as_ref())
                    .or_else(|_| Ruler::new(None))
                    .and_then(|ruler| Profile::along(&line, &ruler, step))
                    .map_err(|error| error.to_string())?;
                let read = |(layer, band, raster): (_, _, Result<PlacedRaster, String>)| {
                    let values = raster.and_then(|raster| {
                        (raster.values_along(&profile, band)).map_err(|error| error.to_string())
                    });
                    (layer, values)
                };
                let values = rasters.into_iter().map(read).collect();
                Ok(Answer::Profile(profile, values))
            }
        }
    }
}

/// Turns stored values into what they stand for, which is what a click on the map shows.
fn conversion(info: &RasterInfo, band: usize) -> (f64, f64) {
    let band = info.bands.get(band - 1);
    band.map_or((1.0, 0.0), |band| band.conversion)
}

/// Values being counted.
struct Counting {
    source: Source,
    band: usize,
    name: String,
    progress: Progress,
    job: Job<Result<Option<Counted>, String>>,
}

/// Values that have been counted.
struct Found {
    source: Source,
    band: usize,
    name: String,
    counted: Counted,
}

pub struct Analysing {
    tool: Tool,
    /// For the tools that look at one.
    layer: Option<LayerId>,
    band: Option<(LayerId, usize)>,
    /// Whether a layer has a place in the profile. Those that the map shows in colours for heights do until the user says
    /// otherwise.
    wanted: HashMap<LayerId, bool>,
    /// The colours of the lines. A layer keeps its own when others come and go.
    colours: HashMap<LayerId, usize>,
    /// The line of the profile.
    pub drawing: Option<Measuring>,
    question: Option<Question>,
    answer: Option<(Question, Result<Answer, String>)>,
    asking: Option<(Question, Job<Result<Answer, String>>)>,
    counting: Option<Counting>,
    counted: Option<Found>,
    count_problem: Option<String>,
    pub computing: Computing,
    /// The place on the map that the pointer is at in the chart.
    pub marked: Option<(f64, f64)>,
}

impl Analysing {
    pub fn new() -> Self {
        Analysing {
            tool: Tool::default(),
            layer: None,
            band: None,
            wanted: HashMap::new(),
            colours: HashMap::new(),
            drawing: None,
            question: None,
            answer: None,
            asking: None,
            counting: None,
            counted: None,
            count_problem: None,
            computing: Computing::new(),
            marked: None,
        }
    }

    pub fn choose(&mut self, layer: LayerId) {
        self.layer = Some(layer);
    }

    pub fn has_chart(&self) -> bool {
        matches!(self.tool, Tool::Histogram | Tool::Profile)
    }

    /// The line of the profile, while that is the tool in use.
    pub fn line(&self) -> Option<&Measuring> {
        (self.drawing.as_ref()).filter(|_| self.tool == Tool::Profile)
    }

    /// What is drawn of the area to keep in a new file, while a tool that makes one is in use.
    pub fn area(&self) -> Option<&Measuring> {
        (self.computing.making.drawing.as_ref()).filter(|_| self.tool.makes_file())
    }

    /// Whether clicks on the map belong to the line.
    pub fn is_drawing(&self) -> bool {
        self.line().is_some_and(|line| !line.is_finished())
    }

    pub fn draw(&mut self) {
        self.drawing = Some(Measuring::new(Kind::Length));
    }

    /// Another tool is used on the map.
    pub fn stop_drawing(&mut self) {
        if self.is_drawing() {
            self.drawing = None;
        }
        self.computing.making.stop_drawing();
    }

    /// No panel of it is open.
    pub fn rest(&mut self) {
        self.question = None;
        self.marked = None;
        self.stop_drawing();
    }

    /// The file of a layer has changed, or the layer is gone.
    pub fn forget(&mut self, layer: LayerId) {
        if (self.counted.as_ref()).is_some_and(|counted| counted.source.layer == layer) {
            self.counted = None;
        }
        let of_layer = |counting: &&Counting| counting.source.layer == layer;
        if let Some(counting) = self.counting.as_ref().filter(of_layer) {
            counting.progress.stop();
        }
    }

    pub fn stop(&self) {
        if let Some(counting) = &self.counting {
            counting.progress.stop();
        }
        self.computing.making.stop();
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.asking.is_none()
            && self.counting.is_none()
            && self.is_answered()
            && self.computing.making.is_idle()
    }

    fn is_answered(&self) -> bool {
        self.question.as_ref() == self.answer.as_ref().map(|(question, _)| question)
    }

    fn chosen<'a, 'b>(&self, rasters: &'a [Candidate<'b>]) -> Option<&'a Candidate<'b>> {
        let chosen = rasters.iter().find(|it| Some(it.layer()) == self.layer);
        chosen
            .or_else(|| rasters.iter().find(|it| it.is_visible))
            .or(rasters.first())
    }

    fn chosen_band(&self, raster: &Candidate) -> usize {
        let is_there = |&(layer, band): &(LayerId, usize)| {
            layer == raster.layer() && band <= raster.info.bands.len()
        };
        let chosen = self.band.filter(is_there);
        chosen.map_or_else(|| raster.band(), |(_, band)| band)
    }

    fn is_wanted(&self, raster: &Candidate) -> bool {
        let wanted = self.wanted.get(&raster.layer()).copied();
        wanted.unwrap_or(raster.is_visible && raster.is_placed && raster.shows_heights())
    }

    /// Those that the profile shows, from the top down.
    fn in_profile<'a, 'b>(
        &self,
        rasters: &'a [Candidate<'b>],
    ) -> impl Iterator<Item = &'a Candidate<'b>> {
        let wanted = rasters.iter().filter(|it| self.is_wanted(it));
        wanted.take(MOST_LINES)
    }

    /// Finds out what the chart shows now, one question after the other: the user may be drawing.
    pub fn ask(&mut self, context: &egui::Context, rasters: &[Candidate], map: Option<&Crs>) {
        if let Some((question, job)) = self.asking.take() {
            match job.result() {
                None => self.asking = Some((question, job)),
                Some(answer) => {
                    let stopped = || Err("This stopped unexpectedly".into());
                    self.answer = Some((question, answer.unwrap_or_else(stopped)));
                }
            }
        }
        self.question = match self.tool {
            Tool::Histogram => self.chosen(rasters).map(|raster| Question::Histogram {
                source: raster.source.clone(),
                band: self.chosen_band(raster),
                finish: Finish {
                    hidden: raster.style.finish.hidden.clone(),
                    ..Finish::default()
                },
            }),
            Tool::Profile => {
                let line = self.drawing.as_ref().and_then(Measuring::line);
                let sources: Vec<_> = self
                    .in_profile(rasters)
                    .map(|raster| (raster.source.clone(), raster.band()))
                    .collect();
                (line.filter(|_| !sources.is_empty())).map(|line| Question::Profile {
                    line: line.to_vec(),
                    map: map.cloned(),
                    sources,
                })
            }
            _ => None,
        };
        if self.asking.is_some() || self.is_answered() {
            return;
        }
        match self.question.clone() {
            None => self.answer = None,
            Some(question) => {
                let asked = question.clone();
                let job = Job::start(context, move || asked.answer());
                self.asking = Some((question, job));
            }
        }
    }

    pub fn receive_counted(&mut self, context: &egui::Context) {
        let Some(counting) = self.counting.take() else {
            return;
        };
        match counting.job.result() {
            None => {
                // So that the bar moves.
                context.request_repaint_after(std::time::Duration::from_millis(100));
                self.counting = Some(counting);
            }
            Some(Some(Ok(Some(counted)))) => {
                self.counted = Some(Found {
                    source: counting.source,
                    band: counting.band,
                    name: counting.name,
                    counted,
                });
            }
            // Stopped.
            Some(Some(Ok(None))) => {}
            Some(Some(Err(problem))) => self.count_problem = Some(problem),
            Some(None) => self.count_problem = Some("Counting stopped unexpectedly".into()),
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        rasters: &[Candidate],
        around: Around,
        actions: &mut Vec<Action>,
    ) {
        if rasters.is_empty() {
            self.computing.making.rest();
            ui.weak("No layers yet.");
            return;
        }
        let before = self.tool;
        choice(ui, "Tool:", self.tool.name(), |ui| {
            for tool in Tool::ALL {
                ui.selectable_value(&mut self.tool, tool, tool.name());
            }
        });
        if self.tool != before {
            self.computing.making.rest();
            actions.push(Action::ShowChart(self.has_chart()));
        }
        if self.tool != before && self.tool == Tool::Profile && self.drawing.is_none() {
            actions.push(Action::DrawProfile);
        }
        ui.separator();
        match self.tool {
            Tool::Histogram => {
                self.choose_source(ui, rasters);
                if self.save_button(ui).clicked() {
                    actions.extend(self.table(rasters));
                }
            }
            Tool::Profile => self.show_profile(ui, rasters, actions),
            Tool::Count => self.show_count(ui, rasters),
            Tool::Calculate => (self.computing).show_formula(ui, rasters, around, actions),
            Tool::Colours => {
                self.choose_layer(ui, rasters);
                if let Some(raster) = self.chosen(rasters) {
                    self.computing.show_colours(ui, raster, around, actions);
                }
            }
            Tool::Reclassify | Tool::RemovePatches | Tool::Terrain | Tool::Contours => {
                self.choose_source(ui, rasters);
                let Some(raster) = self.chosen(rasters) else {
                    return;
                };
                let chosen = Chosen {
                    raster,
                    band: self.chosen_band(raster),
                };
                match self.tool {
                    Tool::Reclassify => {
                        (self.computing).show_table(ui, chosen, around, actions);
                    }
                    Tool::Terrain => self.computing.show_terrain(ui, chosen, around, actions),
                    Tool::Contours => {
                        (self.computing).show_contours(ui, chosen, around, actions);
                    }
                    _ => self.computing.show_patches(ui, chosen, around, actions),
                }
            }
        }
    }

    fn choose_layer(&mut self, ui: &mut Ui, rasters: &[Candidate]) {
        let Some(chosen) = self.chosen(rasters) else {
            return;
        };
        self.layer = Some(chosen.layer());
        if rasters.len() > 1 {
            choice(ui, "Layer:", chosen.name, |ui| {
                for other in rasters {
                    ui.selectable_value(&mut self.layer, Some(other.layer()), other.name);
                }
            });
        }
    }

    fn choose_source(&mut self, ui: &mut Ui, rasters: &[Candidate]) {
        self.choose_layer(ui, rasters);
        let Some(chosen) = self.chosen(rasters) else {
            return;
        };
        if chosen.info.bands.len() > 1 {
            let mut band = self.chosen_band(chosen);
            choice(ui, "Band:", &band_name(chosen.info, band), |ui| {
                for number in 1..=chosen.info.bands.len() {
                    ui.selectable_value(&mut band, number, band_name(chosen.info, number));
                }
            });
            self.band = Some((chosen.layer(), band));
        }
    }

    /// Possible once the chart shows what has been chosen.
    fn save_button(&self, ui: &mut Ui) -> egui::Response {
        let has_table = match &self.answer {
            Some((_, Ok(Answer::Histogram(histogram)))) => histogram.is_some(),
            Some((_, Ok(Answer::Profile(..)))) => true,
            _ => false,
        };
        let button = egui::Button::new("Save as CSV");
        ui.add_enabled(has_table && self.is_answered(), button)
            .on_hover_text("A table that spreadsheets open")
    }

    fn show_profile(&mut self, ui: &mut Ui, rasters: &[Candidate], actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            let text = match self.drawing {
                None => "Draw a line",
                Some(_) => "Draw another line",
            };
            if ui.button(text).clicked() {
                actions.push(Action::DrawProfile);
            }
            if self.save_button(ui).clicked() {
                actions.extend(self.table(rasters));
            }
        });
        if self.is_drawing() {
            note(
                ui,
                "Click along a line on the map, and double-click or press Enter to finish.",
            );
        }
        for raster in rasters {
            let mut is_wanted = self.is_wanted(raster);
            let text = format!("Profile of {}", raster.name);
            let checkbox = egui::Checkbox::new(&mut is_wanted, text);
            if ui.add_enabled(raster.is_placed, checkbox).changed() {
                self.wanted.insert(raster.layer(), is_wanted);
            }
        }
        match rasters.iter().filter(|it| self.is_wanted(it)).count() {
            0 => note(ui, "Choose at least one layer."),
            count if count > MOST_LINES => {
                note(
                    ui,
                    &format!("The uppermost {MOST_LINES} of them are shown."),
                );
            }
            _ => {}
        }
        if let Some((_, Ok(Answer::Profile(profile, values)))) = &self.answer {
            let length = profile.points.last().map(|last| geotiffy_core::Measure {
                value: last.distance,
                in_metres: profile.in_metres,
            });
            let text = format!(
                "{}, looked at in {} places",
                length_text(length),
                profile.points.len()
            );
            note(ui, &text);
            for (layer, values) in values {
                let raster = rasters.iter().find(|it| it.layer() == *layer);
                if let (Some(raster), Err(problem)) = (raster, values) {
                    warning(ui, &format!("{}: {problem}", raster.name));
                }
            }
        }
    }

    fn show_count(&mut self, ui: &mut Ui, rasters: &[Candidate]) {
        self.choose_source(ui, rasters);
        note(
            ui,
            "Counts every pixel of each value, and measures how much ground they cover. For classes and other whole numbers.",
        );
        let button = egui::Button::new("Count");
        if ui.add_enabled(self.counting.is_none(), button).clicked()
            && let Some(raster) = self.chosen(rasters)
        {
            let (source, band) = (raster.source.clone(), self.chosen_band(raster));
            let name = match raster.info.bands.len() {
                1 => raster.name.to_owned(),
                _ => format!("{}, band {}", raster.name, band_name(raster.info, band)),
            };
            let progress = Progress::default();
            let (asked, reported) = (source.clone(), progress.clone());
            let job = Job::start(ui.ctx(), move || {
                let raster = open_raster(&asked.file, asked.overviews.as_deref())?;
                match raster.count_values(band, &mut |done| reported.report(done)) {
                    Ok(counted) => Ok(Some(counted.converted(conversion(raster.info(), band)))),
                    Err(error) if error.is_cancelled() => Ok(None),
                    Err(error) => Err(error.to_string()),
                }
            });
            (self.counted, self.count_problem) = (None, None);
            self.counting = Some(Counting {
                source,
                band,
                name,
                progress,
                job,
            });
        }
        if let Some(counting) = &self.counting {
            note(ui, &format!("Counting the values of {}", counting.name));
            ui.horizontal(|ui| {
                let stop = egui::Button::new("Stop counting").small();
                let is_running = !counting.progress.is_stopping();
                if ui.add_enabled(is_running, stop).clicked() {
                    counting.progress.stop();
                }
                ui.add(egui::ProgressBar::new(counting.progress.done()).show_percentage());
            });
        }
        if let Some(problem) = &self.count_problem {
            warning(ui, &format!("It cannot be counted: {problem}"));
        }
        if self.counted.is_some() {
            note(ui, "The numbers are in the panel Results.");
        }
    }

    /// What the chart shows, to be saved.
    pub fn table(&self, rasters: &[Candidate]) -> Option<Action> {
        let (question, answer) = self.answer.as_ref()?;
        let (table, name) = match answer.as_ref().ok()? {
            Answer::Histogram(histogram) => {
                let name = self.chosen(rasters)?.name;
                (histogram.as_ref()?.table(), format!("{name}-histogram.csv"))
            }
            Answer::Profile(profile, values) => {
                let of = |layer: LayerId| rasters.iter().find(|it| it.layer() == layer);
                let values: Vec<_> = (values.iter())
                    .filter_map(|(layer, values)| Some((of(*layer)?.name, values.as_ref().ok()?)))
                    .map(|(name, values)| (name, &values.values[..]))
                    .collect();
                (profile.table(&values), "profile.csv".into())
            }
        };
        let sources = match question {
            Question::Histogram { source, .. } => vec![source.file.clone()],
            Question::Profile { sources, .. } => {
                sources.iter().map(|(it, _)| it.file.clone()).collect()
            }
        };
        Some(Action::SaveTable {
            table: Box::new(table),
            name,
            sources,
        })
    }

    pub fn show_chart(&mut self, ui: &mut Ui, rasters: &[Candidate]) {
        self.marked = None;
        if !self.has_chart() {
            ui.weak(match self.tool {
                Tool::Count => "Counted values are in the panel Results.",
                _ => "The tool in use makes a new file, which becomes a layer.",
            });
            return;
        }
        let is_for_tool = |question: &Question| match question {
            Question::Histogram { .. } => self.tool == Tool::Histogram,
            Question::Profile { .. } => self.tool == Tool::Profile,
        };
        let (question, answer) = match &self.answer {
            Some(answer) if is_for_tool(&answer.0) => answer,
            _ if self.asking.is_some() || self.question.is_some() => {
                ui.spinner();
                return;
            }
            _ => {
                ui.weak(match self.tool {
                    _ if rasters.is_empty() => "No layers yet.",
                    Tool::Profile if self.line().and_then(Measuring::line).is_none() => {
                        "Draw a line on the map to see the values along it."
                    }
                    _ => "Choose a layer in the panel Analyse.",
                });
                return;
            }
        };
        let name_of = |layer: LayerId| rasters.iter().find(|it| it.layer() == layer);
        match (question, answer) {
            (_, Err(problem)) => warning(ui, problem),
            (Question::Histogram { source, band, .. }, Ok(Answer::Histogram(histogram))) => {
                let Some(raster) = name_of(source.layer) else {
                    return;
                };
                let Some(histogram) = histogram else {
                    ui.weak("The band holds no data.");
                    return;
                };
                let about = match raster.info.bands.len() {
                    1 => raster.name.to_owned(),
                    _ => format!("{}, band {}", raster.name, band_name(raster.info, *band)),
                };
                let estimate = match histogram.is_estimate {
                    true => ". From some of its pixels, since it has many",
                    false => "",
                };
                ui.add(egui::Label::new(format!("{about}{estimate}")).truncate());
                let info = raster.info.bands.get(*band - 1);
                let unit = info.and_then(|info| info.unit.as_deref());
                let describe = format!("Histogram of {about}");
                chart::show_histogram(ui, histogram, unit.unwrap_or_default(), &describe);
            }
            (_, Ok(Answer::Profile(profile, values))) => {
                let used: Vec<LayerId> = values.iter().map(|(layer, _)| *layer).collect();
                self.colours.retain(|layer, _| used.contains(layer));
                for layer in used {
                    if !self.colours.contains_key(&layer) {
                        let is_free = |place: &usize| !self.colours.values().any(|it| it == place);
                        let free = (0..MOST_LINES).find(is_free).unwrap_or(0);
                        self.colours.insert(layer, free);
                    }
                }
                let lines: Vec<Line> = (values.iter())
                    .filter_map(|(layer, values)| {
                        let (raster, values) = (name_of(*layer)?, values.as_ref().ok()?);
                        Some(Line {
                            name: raster.name,
                            colour: self.colours[layer],
                            unit: values.unit.as_deref(),
                            values: &values.values,
                        })
                    })
                    .collect();
                let names: Vec<&str> = lines.iter().map(|line| line.name).collect();
                let describe = format!("Profile of {}", names.join(", "));
                self.marked = chart::show_profile(ui, profile, &lines, &describe);
            }
            _ => {}
        }
    }

    pub fn has_results(&self) -> bool {
        self.counted.is_some()
    }

    /// The counted values, in the panel with the results.
    pub fn show_results(&self, ui: &mut Ui, rasters: &[Candidate], actions: &mut Vec<Action>) {
        let Some(Found {
            source,
            band,
            name,
            counted,
        }) = &self.counted
        else {
            return;
        };
        ui.add(egui::Label::new(egui::RichText::new(name).strong()).truncate());
        if counted.values.is_empty() {
            ui.weak("The band holds no data.");
            return;
        }
        let raster = rasters.iter().find(|it| it.layer() == source.layer);
        let (scale, offset) = raster.map_or((1.0, 0.0), |it| conversion(it.info, *band));
        let names: HashMap<u64, &str> = match raster.map(|raster| &raster.style.colours) {
            Some(Colours::Values(values)) => (values.values().iter())
                .filter(|value| !value.name.is_empty())
                .map(|value| {
                    let shown = value.value() * scale + offset;
                    (shown.to_bits(), value.name.as_str())
                })
                .collect(),
            _ => HashMap::new(),
        };
        let all: u64 = counted.values.iter().map(|value| value.pixels).sum();
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::both()
            .id_salt("counted values")
            .max_height(height * 16.0)
            .auto_shrink([false, true])
            .show_rows(ui, height, counted.values.len() + 1, |ui, rows| {
                let grid = egui::Grid::new("counted").num_columns(4).striped(true);
                grid.min_row_height(height)
                    .start_row(rows.start)
                    .show(ui, |ui| {
                        for row in rows {
                            let Some(row) = row.checked_sub(1) else {
                                for title in ["Value", "Pixels", "Share", "Area"] {
                                    ui.strong(title);
                                }
                                ui.end_row();
                                continue;
                            };
                            let value = &counted.values[row];
                            let text = number_text(value.value);
                            ui.label(match names.get(&value.value.to_bits()) {
                                Some(name) => format!("{text}: {name}"),
                                None => text,
                            });
                            ui.label(value.pixels.to_string());
                            ui.label(format!("{:.2} %", value.pixels as f64 / all as f64 * 100.0));
                            ui.label(area_text(Some(geotiffy_core::Measure {
                                value: value.area,
                                in_metres: counted.in_metres,
                            })));
                            ui.end_row();
                        }
                    });
            });
        if ui.button("Save the values as CSV").clicked() {
            actions.push(Action::SaveTable {
                table: Box::new(counted.table()),
                name: format!("{name}-values.csv"),
                sources: vec![source.file.clone()],
            });
        }
    }
}
