//! The panel to choose the style of a layer in.

use eframe::egui::{self, ComboBox, DragValue, Key, RichText, Ui, vec2};
use geotiffication_core::{
    BandInfo, Channel, LayerData, LayerId, Map, Purpose, Ramp, Range, RasterInfo, RasterLayer,
    Rule, Style, Within,
};

use super::layers::{Action, note, warning};
use super::legend::{show_ramp, texts};

#[derive(Default)]
pub struct Styling {
    /// The layer whose style is shown.
    pub layer: Option<LayerId>,
    typed: Option<Typed>,
}

/// The ends of a range that the user is typing.
struct Typed {
    layer: LayerId,
    /// Counted from 0, in the style.
    channel: usize,
    texts: [String; 2],
    problem: Option<&'static str>,
}

/// What a layer can be shown as.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Colour,
    Ramp,
    Palette,
}

impl Kind {
    fn of(style: &Style) -> Self {
        match style {
            Style::Colour(_) => Kind::Colour,
            Style::Ramp { .. } => Kind::Ramp,
            Style::Palette { .. } => Kind::Palette,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Colour => "Three bands in colour",
            Kind::Ramp => "One band",
            Kind::Palette => "The palette of the file",
        }
    }
}

impl Styling {
    /// `finding` are the layers whose ranges are not known yet.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        map: &Map,
        finding: &[&LayerId],
        actions: &mut Vec<Action>,
    ) {
        let rasters = map.layers().iter().map(|layer| match &layer.data {
            LayerData::Raster(raster) => Some((layer.id(), layer.name.as_str(), &**raster)),
            _ => None,
        });
        let rasters: Vec<(LayerId, &str, &RasterLayer)> = rasters.flatten().collect();
        let chosen = rasters.iter().find(|(id, ..)| Some(*id) == self.layer);
        let Some(&(id, name, raster)) = chosen.or(rasters.first()) else {
            ui.weak("No layers yet.");
            return;
        };
        self.layer = Some(id);
        choice(ui, "Layer:", name, |ui| {
            for (other, name, _) in &rasters {
                ui.selectable_value(&mut self.layer, Some(*other), *name);
            }
        });
        let mut style = raster.style.clone();
        self.show_kind(ui, &raster.info, &mut style);
        ui.separator();
        match &mut style {
            Style::Colour(channels) => {
                for (channel, colour) in channels.iter_mut().zip(["Red:", "Green:", "Blue:"]) {
                    choose_band(ui, colour, &raster.info, &mut channel.band, |_| true);
                }
            }
            Style::Ramp {
                channel,
                ramp,
                is_reversed,
            } => {
                choose_band(ui, "Band:", &raster.info, &mut channel.band, |_| true);
                choose_ramp(ui, ramp);
                show_ramp(ui, *ramp, *is_reversed, vec2(ui.available_width(), 14.0));
                ui.checkbox(is_reversed, "The other way round");
            }
            Style::Palette { band, .. } => {
                let has_palette = |band: &BandInfo| band.palette.is_some();
                choose_band(ui, "Band:", &raster.info, band, has_palette);
            }
        }
        if !style.channels().is_empty() {
            ui.separator();
            let is_finding = finding.contains(&&id);
            self.show_ranges(ui, id, &raster.info, &mut style, is_finding, actions);
        }
        // Drawn anew only when something is different.
        if style != raster.style {
            actions.push(Action::ChangeStyle(id, style));
        }
    }

    fn show_kind(&mut self, ui: &mut Ui, info: &RasterInfo, style: &mut Style) {
        let before = Kind::of(style);
        let mut kind = before;
        let has_palette = |band: &BandInfo| band.palette.is_some();
        let with_palette = info.bands.iter().position(has_palette);
        choice(ui, "Show as:", kind.name(), |ui| {
            for other in [Kind::Colour, Kind::Ramp, Kind::Palette] {
                if other != Kind::Palette || with_palette.is_some() {
                    ui.selectable_value(&mut kind, other, other.name());
                }
            }
        });
        if kind == before {
            return;
        }
        self.typed = None;
        // Stays with the band that was seen.
        let band = match style {
            Style::Palette { band, .. } => *band,
            _ => style.channels().first().map_or(1, |channel| channel.band),
        };
        *style = match (kind, with_palette) {
            (Kind::Colour, _) => {
                let last = info.bands.len().max(1);
                let bands = [1, 2, 3].map(|band: usize| band.min(last));
                let rule = match bands.iter().all(|&band| holds_bytes(info, band)) {
                    true => Rule::AsStored,
                    false => Rule::USUAL,
                };
                Style::Colour(bands.map(|band| Channel::new(band, rule)))
            }
            (Kind::Palette, Some(index)) => Style::Palette {
                band: index + 1,
                found: Vec::new(),
            },
            _ => Style::grey(Channel::new(band, Rule::USUAL)),
        };
    }

    fn show_ranges(
        &mut self,
        ui: &mut Ui,
        layer: LayerId,
        info: &RasterInfo,
        style: &mut Style,
        is_finding: bool,
        actions: &mut Vec<Action>,
    ) {
        let is_byte = (style.channels().iter()).all(|channel| holds_bytes(info, channel.band));
        let can_centre = match style {
            Style::Ramp { ramp, .. } => {
                matches!(ramp.purpose(), Purpose::Differences | Purpose::Heights)
            }
            _ => false,
        };
        let channels = style.channels_mut();
        if !is_byte {
            // Another band has been chosen.
            let as_stored = channels.iter_mut().filter(|it| it.rule == Rule::AsStored);
            as_stored.for_each(|channel| channel.rule = Rule::USUAL);
        }
        choose_rule(ui, channels, is_byte);
        let follows = |channel: &Channel| !matches!(channel.rule, Rule::AsStored | Rule::Typed);
        if channels.iter().any(follows) {
            choose_where(ui, channels, || actions.push(Action::LookAgain(layer)));
        }

        for (index, channel) in channels.iter_mut().enumerate() {
            self.show_range(ui, layer, index, channel);
        }
        if can_centre
            && let Some(range) = channels[0].range
            && range.low() != -range.high()
            && ui
                .button("Centre on 0")
                .on_hover_text(
                    "The middle of the ramp stands for 0, with the same distance on both sides",
                )
                .clicked()
        {
            let far = range.low().abs().max(range.high().abs());
            channels[0].range = Range::new(-far, far);
            channels[0].rule = Rule::Typed;
        }

        if is_finding {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.small("Looking for the range");
            });
        } else if channels.iter().any(|channel| channel.range.is_none()) {
            let text = match channels[0].within {
                Within::File => "The file has no pixels with data.",
                Within::View => "The map showed no pixels with data of this layer.",
            };
            warning(ui, text);
        } else if channels.iter().any(|it| it.is_estimate && follows(it)) {
            note(
                ui,
                "An estimate, from overviews or samples: reading every pixel would take too long.",
            );
        }
        let is_complex = |channel: &Channel| {
            let band = info.bands.get(channel.band - 1);
            band.is_some_and(BandInfo::is_complex)
        };
        if channels.iter().any(is_complex) {
            note(ui, "Of its complex numbers only the real part is shown.");
        }
    }

    /// Two fields for the ends of a range. What is typed counts once it makes sense, and until then the old range stays.
    fn show_range(&mut self, ui: &mut Ui, layer: LayerId, index: usize, channel: &mut Channel) {
        let is_here = |typed: &Typed| (typed.layer, typed.channel) == (layer, index);
        let shown = channel.range.as_ref().map(texts).unwrap_or_default();
        let typed = self.typed.take_if(|typed| is_here(typed));
        let (mut ends, mut problem) = match typed {
            Some(typed) => (typed.texts, typed.problem),
            None => (shown.clone(), None),
        };
        let mut is_entered = false;
        ui.horizontal(|ui| {
            let names = ["Lowest value", "Highest value"];
            for (end, (text, name)) in ends.iter_mut().zip(names).enumerate() {
                if end == 1 {
                    ui.label("to");
                }
                let width = (ui.available_width() / (2 - end) as f32 - 24.0).clamp(40.0, 120.0);
                let field = egui::TextEdit::singleline(text).desired_width(width);
                let field = ui.add(field).on_hover_text(name);
                if field.changed() {
                    problem = None;
                }
                is_entered |= field.lost_focus();
            }
        });
        if is_entered && ui.input(|input| input.key_pressed(Key::Escape)) {
            return;
        }
        if ends == shown {
            return;
        }
        if is_entered {
            let was = channel.range.map(|range| [range.low(), range.high()]);
            let number = |end: usize| match was {
                // With all its digits.
                Some(was) if ends[end] == shown[end] => Ok(was[end]),
                _ => ends[end].trim().parse::<f64>(),
            };
            match (number(0), number(1)) {
                (Ok(low), Ok(high)) => match Range::new(low, high) {
                    Some(range) => {
                        channel.range = Some(range);
                        channel.rule = Rule::Typed;
                        return;
                    }
                    None => problem = Some("The first value has to be the lower one."),
                },
                _ => problem = Some("Both have to be numbers, such as 12.5"),
            }
        }
        if let Some(problem) = problem {
            warning(ui, problem);
        }
        self.typed = Some(Typed {
            layer,
            channel: index,
            texts: ends,
            problem,
        });
    }
}

/// A list to choose from, with what it is for in front of it.
fn choice(ui: &mut Ui, label: &str, chosen: &str, show: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let label = ui.add_sized(vec2(60.0, 18.0), |ui: &mut Ui| {
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            ui.with_layout(layout, |ui| ui.label(label)).inner
        });
        ComboBox::from_id_salt(label.id)
            .selected_text(chosen)
            .width(ui.available_width())
            .truncate()
            .height(400.0)
            .show_ui(ui, show)
            .response
            .labelled_by(label.id);
    });
}

fn choose_band(
    ui: &mut Ui,
    label: &str,
    info: &RasterInfo,
    chosen: &mut usize,
    is_possible: impl Fn(&BandInfo) -> bool,
) {
    let name = band_name(info, *chosen);
    choice(ui, label, &name, |ui| {
        for (index, band) in info.bands.iter().enumerate() {
            if is_possible(band) {
                ui.selectable_value(chosen, index + 1, band_name(info, index + 1));
            }
        }
    });
}

fn band_name(info: &RasterInfo, number: usize) -> String {
    let band = number
        .checked_sub(1)
        .and_then(|index| info.bands.get(index));
    // These say nothing about what the band holds.
    let telling = |role: &&String| !["Gray", "Palette"].contains(&role.as_str());
    let about = band.and_then(|band| band.name.as_ref().or(band.role.as_ref().filter(telling)));
    match about {
        Some(about) => format!("{number}: {about}"),
        None => number.to_string(),
    }
}

fn holds_bytes(info: &RasterInfo, number: usize) -> bool {
    (info.bands.get(number - 1)).is_some_and(|band| band.data_type == "Byte")
}

fn choose_ramp(ui: &mut Ui, chosen: &mut Ramp) {
    choice(ui, "Colours:", chosen.name(), |ui| {
        let mut purpose = Purpose::Anything;
        for ramp in Ramp::ALL {
            if ramp.purpose() != purpose {
                purpose = ramp.purpose();
                ui.separator();
                let text = match purpose {
                    Purpose::Anything => "For any values",
                    Purpose::Differences => "For differences, the middle standing out",
                    Purpose::Heights => "For heights, the sea below the middle",
                    Purpose::Directions => "For directions, ending as it begins",
                };
                ui.label(RichText::new(text).weak().small());
            }
            ui.horizontal(|ui| {
                show_ramp(ui, ramp, false, vec2(90.0, 12.0));
                ui.selectable_value(chosen, ramp, ramp.name());
            });
        }
    });
}

fn choose_rule(ui: &mut Ui, channels: &mut [Channel], is_byte: bool) {
    let rule = channels[0].rule;
    let is_shared = channels.iter().all(|channel| channel.rule == rule);
    // Typing one range leaves the others as they are.
    let mut chosen = if is_shared { rule } else { Rule::Typed };
    let before = chosen;
    let name = |rule: Rule| match rule {
        Rule::AsStored => "As stored, 0 to 255",
        Rule::Extremes => "Lowest to highest",
        Rule::Percentiles { .. } => "Without outliers",
        Rule::Deviations(_) => "Around the mean",
        Rule::Typed => "Typed in",
    };
    choice(ui, "Range:", name(chosen), |ui| {
        for rule in [
            Rule::AsStored,
            Rule::USUAL,
            Rule::Extremes,
            Rule::Deviations(2.0),
            Rule::Typed,
        ] {
            let is_chosen = name(rule) == name(chosen);
            if (rule != Rule::AsStored || is_byte)
                && ui.selectable_label(is_chosen, name(rule)).clicked()
                && !is_chosen
            {
                chosen = rule;
            }
        }
    });
    match &mut chosen {
        Rule::Percentiles { low, high } => {
            ui.horizontal(|ui| {
                ui.label("From");
                let share = |value, range| {
                    DragValue::new(value)
                        .range(range)
                        .speed(0.1)
                        .max_decimals(2)
                        .suffix(" %")
                };
                let (bottom, top) = (*low, *high);
                ui.add(share(low, 0.0..=top));
                ui.label("to");
                ui.add(share(high, bottom..=100.0));
                ui.label("of the pixels");
            });
        }
        Rule::Deviations(count) => {
            ui.horizontal(|ui| {
                ui.add(
                    DragValue::new(count)
                        .range(0.1..=10.0)
                        .speed(0.02)
                        .max_decimals(2),
                );
                ui.label("standard deviations on each side");
            });
        }
        _ => {}
    }
    if chosen != before {
        for channel in channels {
            channel.rule = chosen;
        }
    }
}

fn choose_where(ui: &mut Ui, channels: &mut [Channel], look_again: impl FnOnce()) {
    let mut within = channels[0].within;
    ui.horizontal_wrapped(|ui| {
        ui.radio_value(&mut within, Within::File, "In the whole file");
        ui.radio_value(&mut within, Within::View, "In what the map shows");
    });
    if within == Within::View && channels[0].within == within {
        let hint = "The range stays as it is while the map moves, until you ask for it again";
        if ui.small_button("Look again").on_hover_text(hint).clicked() {
            look_again();
        }
    }
    for channel in channels {
        channel.within = within;
    }
}
