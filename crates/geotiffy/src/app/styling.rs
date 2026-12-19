//! The panel to choose the style of a layer in.

use eframe::egui::{self, ComboBox, DragValue, Key, RichText, Ui, vec2};
use geotiffy_core::{
    BandInfo, Channel, Classes, Colours, Finish, LayerData, LayerId, Light, MOST_CLASSES,
    MOST_HIDDEN, Map, Purpose, Ramp, Range, RasterInfo, RasterLayer, Rule, Smoothing, Split, Style,
    UniqueValues, Within,
};

use super::layers::{Action, note, warning};
use super::legend::{class_names, class_spread, number, show_ramp, texts, value_name};
use super::panels;
use super::sources::conversion;
use super::status::number_text;

#[derive(Default)]
pub struct Styling {
    /// The layer whose style is shown.
    pub layer: Option<LayerId>,
    typed: Option<Typed>,
    /// A value to be added to a list.
    added: String,
    /// The values to hide that the user is typing, and whether they make no sense.
    hidden: Option<(LayerId, String, bool)>,
}

/// The ends of a range that the user is typing.
struct Typed {
    layer: LayerId,
    /// Counted from 0, in the style.
    channel: usize,
    /// What the fields were about when typing began. Something else chosen since takes their place.
    of: (usize, Rule, Option<Range>),
    texts: [String; 2],
    problem: Option<&'static str>,
}

/// What a layer can be shown as.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Colour,
    Ramp,
    Classes,
    Values,
    Relief,
    Palette,
}

impl Kind {
    fn of(style: &Style) -> Self {
        match &style.colours {
            Colours::Bands(_) => Kind::Colour,
            Colours::Ramp { .. } => Kind::Ramp,
            Colours::Classes(_) => Kind::Classes,
            Colours::Values(_) => Kind::Values,
            Colours::Relief { .. } => Kind::Relief,
            Colours::Palette { .. } => Kind::Palette,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Colour => "Three bands in colour",
            Kind::Ramp => "One band",
            Kind::Classes => "Classes",
            Kind::Values => "Unique values",
            Kind::Relief => "Relief (hillshade)",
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
            ui.weak("No raster layers yet.");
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
        match &mut style.colours {
            Colours::Bands(channels) => {
                for (channel, colour) in channels.iter_mut().zip(["Red:", "Green:", "Blue:"]) {
                    choose_band(ui, colour, &raster.info, &mut channel.band, |_| true);
                }
            }
            Colours::Ramp {
                channel,
                ramp,
                is_reversed,
                light,
            } => {
                choose_band(ui, "Band:", &raster.info, &mut channel.band, |_| true);
                choose_ramp(ui, ramp);
                let size = vec2(ui.available_width(), 14.0);
                show_ramp(ui, *ramp, *is_reversed, &style.finish, size);
                ui.checkbox(is_reversed, "The other way round");
                let mut is_lit = light.is_some();
                let hint = "Light and shadow on the slopes, for a band that holds heights";
                ui.checkbox(&mut is_lit, "Shade the relief")
                    .on_hover_text(hint);
                *light = is_lit.then(|| light.unwrap_or(Light::USUAL));
                if let Some(light) = light {
                    show_light(ui, light, &raster.info);
                }
            }
            Colours::Classes(classes) => {
                choose_band(ui, "Band:", &raster.info, &mut classes.channel.band, |_| {
                    true
                });
                choose_split(ui, classes);
                let (mut ramp, mut is_reversed) = (classes.ramp(), classes.is_reversed());
                choose_ramp(ui, &mut ramp);
                ui.checkbox(&mut is_reversed, "The other way round");
                if (ramp, is_reversed) != (classes.ramp(), classes.is_reversed()) {
                    classes.set_ramp(ramp, is_reversed);
                }
            }
            Colours::Values(values) => {
                let before = values.band;
                choose_band(ui, "Band:", &raster.info, &mut values.band, |_| true);
                if values.band != before {
                    *values = UniqueValues::new(values.band);
                }
                let palette = raster.info.bands[values.band - 1].palette.as_deref();
                choose_value_colours(ui, values, palette);
            }
            Colours::Relief { band, light } => {
                choose_band(ui, "Band:", &raster.info, band, |_| true);
                show_light(ui, light, &raster.info);
            }
            Colours::Palette { band, .. } => {
                let has_palette = |band: &BandInfo| band.palette.is_some();
                choose_band(ui, "Band:", &raster.info, band, has_palette);
            }
        }
        show_conversion(ui, &raster.info, &style);
        let is_finding = finding.contains(&&id);
        let has_range = match &style.colours {
            Colours::Classes(classes) => classes.split == Split::EqualSteps,
            _ => !style.channels().is_empty(),
        };
        if has_range {
            ui.separator();
            self.show_ranges(ui, id, &raster.info, &mut style, actions);
        }
        if let Colours::Classes(classes) = &mut style.colours
            && classes.split == Split::EqualCounts
        {
            ui.separator();
            let channels = std::slice::from_mut(&mut classes.channel);
            choose_where(ui, channels, || actions.push(Action::LookAgain(id)));
        }
        show_notes(ui, &raster.info, &style, is_finding);
        match &mut style.colours {
            Colours::Classes(classes) => {
                ui.separator();
                show_classes(ui, classes);
            }
            Colours::Values(values) => {
                ui.separator();
                self.show_values(ui, id, &raster.info, values, is_finding, actions);
            }
            _ => {}
        }
        ui.separator();
        egui::CollapsingHeader::new("Finishing")
            .id_salt("finishing")
            .show(ui, |ui| self.show_finish(ui, id, &mut style.finish));
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for (text, hint, action) in [
                (
                    "Save",
                    "Keeps the style beside the file, which opens in it from then on",
                    Action::SaveStyle(id),
                ),
                (
                    "Save as",
                    "Writes the style to a file of your choice",
                    Action::SaveStyleAs(id),
                ),
                (
                    "Load",
                    "Gives the layer a style that was saved",
                    Action::LoadStyle(id),
                ),
                (
                    "First look",
                    "Shows the layer as if nothing had been chosen",
                    Action::FirstStyle(id),
                ),
            ] {
                if ui.button(text).on_hover_text(hint).clicked() {
                    actions.push(action);
                }
            }
            if rasters.len() > 1 {
                ui.menu_button("Copy to", |ui| {
                    for (other, name, _) in rasters.iter().filter(|(other, ..)| *other != id) {
                        if ui.button(*name).clicked() {
                            actions.push(Action::UseStyle(*other, Box::new(raster.style.clone())));
                            ui.close();
                        }
                    }
                });
            }
        });
        // Drawn anew only when something is different.
        if style != raster.style {
            actions.push(Action::ChangeStyle(id, Box::new(style)));
        }
    }

    fn show_kind(&mut self, ui: &mut Ui, info: &RasterInfo, style: &mut Style) {
        let before = Kind::of(style);
        let mut kind = before;
        let has_palette = |band: &BandInfo| band.palette.is_some();
        let with_palette = info.bands.iter().position(has_palette);
        choice(ui, "Show as:", kind.name(), |ui| {
            for other in [
                Kind::Colour,
                Kind::Ramp,
                Kind::Classes,
                Kind::Values,
                Kind::Relief,
                Kind::Palette,
            ] {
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
        let band = style.bands().first().copied().unwrap_or(1);
        let light = style.light().copied().unwrap_or(Light::USUAL);
        style.colours = match (kind, with_palette) {
            (Kind::Colour, _) => {
                let last = info.bands.len().max(1);
                let bands = [1, 2, 3].map(|band: usize| band.min(last));
                let rule = match bands.iter().all(|&band| holds_bytes(info, band)) {
                    true => Rule::AsStored,
                    false => Rule::USUAL,
                };
                Colours::Bands(bands.map(|band| Channel::new(band, rule)))
            }
            (Kind::Palette, Some(index)) => Colours::Palette {
                band: index + 1,
                found: Vec::new(),
            },
            (Kind::Classes, _) => {
                let channel = Channel::new(band, Rule::Extremes);
                Colours::Classes(Classes::new(channel, Split::EqualSteps, 5, Ramp::Viridis))
            }
            (Kind::Values, _) => Colours::Values(UniqueValues::new(band)),
            (Kind::Relief, _) => Colours::Relief { band, light },
            _ => Style::grey(Channel::new(band, Rule::USUAL)).colours,
        };
    }

    fn show_ranges(
        &mut self,
        ui: &mut Ui,
        layer: LayerId,
        info: &RasterInfo,
        style: &mut Style,
        actions: &mut Vec<Action>,
    ) {
        let is_byte = (style.channels().iter()).all(|channel| holds_bytes(info, channel.band));
        let can_centre = match &style.colours {
            Colours::Ramp { ramp, .. } => {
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
    }

    fn show_finish(&mut self, ui: &mut Ui, layer: LayerId, finish: &mut Finish) {
        for (label, value) in [
            ("Brightness:", &mut finish.brightness),
            ("Contrast:", &mut finish.contrast),
            ("Saturation:", &mut finish.saturation),
        ] {
            labelled(ui, label, |ui, label| {
                let slider = egui::Slider::new(value, Finish::PERCENT)
                    .suffix(" %")
                    .fixed_decimals(0);
                ui.add(slider).labelled_by(label);
            });
        }
        labelled(ui, "Gamma:", |ui, label| {
            let slider = egui::Slider::new(&mut finish.gamma, Finish::GAMMA)
                .logarithmic(true)
                .fixed_decimals(2);
            ui.add(slider).labelled_by(label).on_hover_text(
                "Above 1 the dark colours become lighter, below 1 the light ones darker",
            );
        });
        let name = |smoothing: Smoothing| match smoothing {
            Smoothing::None => "None",
            Smoothing::Bilinear => "Soft (bilinear)",
            Smoothing::Cubic => "Sharp (cubic)",
        };
        choice(ui, "Smoothing:", name(finish.smoothing), |ui| {
            for smoothing in [Smoothing::None, Smoothing::Bilinear, Smoothing::Cubic] {
                ui.selectable_value(&mut finish.smoothing, smoothing, name(smoothing));
            }
        });
        self.show_hidden(ui, layer, finish);
        let plain = Finish::default();
        let button = egui::Button::new("Reset");
        if ui.add_enabled(*finish != plain, button).clicked() {
            *finish = plain;
            self.hidden = None;
        }
    }

    /// What is typed counts once it makes sense, and until then the old values stay hidden.
    fn show_hidden(&mut self, ui: &mut Ui, layer: LayerId, finish: &mut Finish) {
        let typed = self.hidden.take_if(|(here, ..)| *here == layer);
        let shown = hidden_text(&finish.hidden);
        let (mut text, mut is_wrong) = match typed {
            Some((_, text, is_wrong)) => (text, is_wrong),
            None => (shown.clone(), false),
        };
        let mut is_entered = false;
        labelled(ui, "Hide:", |ui, label| {
            let field = egui::TextEdit::singleline(&mut text)
                .hint_text("-9999; 250 to 255")
                .desired_width(ui.available_width());
            let field = ui.add(field).labelled_by(label).on_hover_text(
                "Values that count as no data. In colour, a pixel is hidden when all three bands hold one of them",
            );
            is_wrong &= !field.changed();
            is_entered = field.lost_focus();
        });
        if text == shown || is_entered && ui.input(|input| input.key_pressed(Key::Escape)) {
            return;
        }
        if is_entered {
            match hidden_values(&text) {
                Some(hidden) => {
                    finish.hidden = hidden;
                    return;
                }
                None => is_wrong = true,
            }
        }
        if is_wrong {
            warning(
                ui,
                "It has to be numbers or ranges with ; between them, such as -9999; 250 to 255",
            );
        }
        self.hidden = Some((layer, text, is_wrong));
    }

    fn show_values(
        &mut self,
        ui: &mut Ui,
        layer: LayerId,
        info: &RasterInfo,
        values: &mut UniqueValues,
        is_finding: bool,
        actions: &mut Vec<Action>,
    ) {
        let count = values.values().len();
        if count > 0 {
            let band = values.band;
            let height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical()
                .id_salt(("values", layer))
                .max_height(320.0)
                .show_rows(ui, height, count, |ui, rows| {
                    for index in rows {
                        let value = &mut values.values_mut()[index];
                        let text = value_name(info, band, value.value());
                        ui.push_id(index, |ui| {
                            ui.horizontal(|ui| {
                                choose_colour(ui, &mut value.colour, &text);
                                let size = vec2(64.0, height);
                                let label = egui::Label::new(&text).truncate();
                                ui.add_sized(size, label);
                                choose_name(ui, &mut value.name, "Name");
                            });
                        });
                    }
                });
        }
        ui.horizontal(|ui| {
            choose_colour(ui, &mut values.others, "every other value");
            ui.label("Every other value");
        });
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.added)
                .desired_width(80.0)
                .hint_text("A value");
            let field = ui.add(field);
            let is_entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            let number = self.added.trim().parse::<f64>().ok();
            let number = number.filter(|number| number.is_finite());
            let button = egui::Button::new("Add");
            if (ui.add_enabled(number.is_some(), button).clicked() || is_entered)
                && let Some(number) = number
            {
                // As the pixels of the band have it.
                let band = &info.bands[values.band - 1];
                let is_short = band.data_type == "Float32";
                let number = if is_short {
                    f64::from(number as f32)
                } else {
                    number
                };
                if values.add(number, band.palette.as_deref()) {
                    self.added.clear();
                }
            }
            let hint = "Adds the values that the file has and the list has not";
            let button = egui::Button::new("Look again");
            let button = ui.add_enabled(!is_finding, button).on_hover_text(hint);
            if button.clicked() {
                actions.push(Action::LookAgain(layer));
            }
        });
    }

    /// Two fields for the ends of a range. What is typed counts once it makes sense, and until then the old range stays.
    fn show_range(&mut self, ui: &mut Ui, layer: LayerId, index: usize, channel: &mut Channel) {
        let is_here = |typed: &Typed| (typed.layer, typed.channel) == (layer, index);
        // One that follows from the pixels may just have been found.
        let range = channel.range.filter(|_| channel.rule == Rule::Typed);
        let of = (channel.band, channel.rule, range);
        let shown = channel.range.as_ref().map(texts).unwrap_or_default();
        let typed = self.typed.take_if(|typed| is_here(typed));
        let (mut ends, mut problem) = match typed.filter(|typed| typed.of == of) {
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
            of,
            texts: ends,
            problem,
        });
    }
}

fn hidden_text(hidden: &[Range]) -> String {
    let texts = hidden
        .iter()
        .map(|range| match range.low() == range.high() {
            true => range.low().to_string(),
            false => format!("{} to {}", range.low(), range.high()),
        });
    texts.collect::<Vec<_>>().join("; ")
}

/// `None` when some of it is no number, or there are too many.
fn hidden_values(text: &str) -> Option<Vec<Range>> {
    let parts = text
        .split(';')
        .map(str::trim)
        .filter(|part| !part.is_empty());
    let range = |part: &str| {
        let (low, high) = part.split_once(" to ").unwrap_or((part, part));
        Range::new(low.trim().parse().ok()?, high.trim().parse().ok()?)
    };
    let hidden: Vec<Range> = parts.map(range).collect::<Option<_>>()?;
    (hidden.len() <= MOST_HIDDEN).then_some(hidden)
}

/// A style is about the numbers in the file, and all else in the window shows what they stand for.
fn show_conversion(ui: &mut Ui, info: &RasterInfo, style: &Style) {
    let is_about_numbers = !matches!(
        style.colours,
        Colours::Relief { .. } | Colours::Palette { .. }
    );
    let band = style.bands().first().copied().unwrap_or(1);
    let (scale, offset) = conversion(info, band);
    if is_about_numbers && (scale, offset) != (1.0, 0.0) {
        let offset = match offset {
            0.0 => String::new(),
            offset if offset < 0.0 => format!(" - {}", number_text(-offset)),
            offset => format!(" + {}", number_text(offset)),
        };
        let text = format!(
            "The numbers here are those stored in the file. They stand for themselves × {}{offset}.",
            number_text(scale)
        );
        note(ui, &text);
    }
}

/// What colours the pixels of a style, and what it could not find.
fn show_notes(ui: &mut Ui, info: &RasterInfo, style: &Style, is_finding: bool) {
    if is_finding {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.small(match style.colours {
                Colours::Values(_) => "Looking for the values",
                Colours::Classes(_) => "Looking for the limits",
                _ => "Looking for the range",
            });
        });
    } else {
        show_findings(ui, info, style);
    }
    let is_complex = |band: usize| info.bands.get(band - 1).is_some_and(BandInfo::is_complex);
    if style.bands().into_iter().any(is_complex) {
        note(ui, "Of its complex numbers only the real part is shown.");
    }
}

fn show_findings(ui: &mut Ui, info: &RasterInfo, style: &Style) {
    const NO_DATA: &str = "The file has no pixels with data.";
    match &style.colours {
        Colours::Values(values) => {
            let (listed, found) = (values.values().len(), values.found());
            if listed == 0 {
                warning(ui, NO_DATA);
            } else if found > listed {
                let text = format!(
                    "The band has at least {found} different values, and these are the {listed} most common. \
                     Classes may suit it better."
                );
                warning(ui, &text);
            } else if values.is_estimate() {
                let text = "Found in samples, since the file is large or damaged. Rare values may be missing.";
                note(ui, text);
            }
            return;
        }
        Colours::Classes(classes) if classes.split == Split::Typed => return,
        Colours::Classes(classes) if classes.channel.range.is_some() => {
            let count = classes.classes().len();
            if count < classes.count() {
                let text = "There are fewer classes than asked for, since many pixels have the same value.";
                note(ui, text);
            }
        }
        _ => {}
    }
    if style.light().is_some() && info.crs.is_none() {
        let text = "The file has no coordinate system, so the width of its pixels is taken to be in metres.";
        note(ui, text);
    }
    let channels = style.channels();
    let follows = |channel: &Channel| !matches!(channel.rule, Rule::AsStored | Rule::Typed);
    if channels.iter().any(|channel| channel.range.is_none()) {
        let text = match channels[0].within {
            Within::File => NO_DATA,
            Within::View => "The map showed no pixels with data of this layer.",
        };
        warning(ui, text);
    } else if channels.iter().any(|it| it.is_estimate && follows(it)) {
        let text = "An estimate, from overviews or samples, since the file is large.";
        note(ui, text);
    }
}

pub fn show_light(ui: &mut Ui, light: &mut Light, info: &RasterInfo) {
    let number = |value, range: std::ops::RangeInclusive<f64>| {
        DragValue::new(value).range(range).max_decimals(2)
    };
    labelled(ui, "Light from:", |ui, label| {
        let field = number(&mut light.direction, 0.0..=360.0).suffix("°");
        let hint =
            "Clockwise from the top: 315° is the top left. From below, mountains look like valleys";
        ui.add(field).labelled_by(label).on_hover_text(hint);
    });
    labelled(ui, "At height:", |ui, label| {
        let field = number(&mut light.height, 1.0..=90.0).suffix("°");
        let hint = "Above the horizon. A low light brings out gentle slopes";
        ui.add(field).labelled_by(label).on_hover_text(hint);
    });
    labelled(ui, "Heights:", |ui, label| {
        let field = number(&mut light.exaggeration, 0.0..=1000.0)
            .speed(0.02)
            .suffix("×");
        let hint = match info.crs {
            Some(_) => "Makes the relief this many times higher than it is",
            None => "Makes the relief this many times higher",
        };
        ui.add(field).labelled_by(label).on_hover_text(hint);
    });
}

fn choose_split(ui: &mut Ui, classes: &mut Classes) {
    let name = |split: Split| match split {
        Split::EqualSteps => "Equal steps",
        Split::EqualCounts => "Equal numbers of pixels",
        Split::Typed => "Typed in",
    };
    let before = classes.split;
    choice(ui, "Limits:", name(before), |ui| {
        for split in [Split::EqualSteps, Split::EqualCounts, Split::Typed] {
            ui.selectable_value(&mut classes.split, split, name(split));
        }
    });
    if classes.split != before {
        // Of as many classes as there are, whatever was asked for.
        let count = match classes.split {
            Split::Typed => classes.classes().len(),
            _ => classes.count(),
        };
        classes.set_count(count);
    }
    labelled(ui, "Classes:", |ui, label| {
        let mut count = classes.count();
        let field = DragValue::new(&mut count)
            .range(1..=MOST_CLASSES)
            .speed(0.05);
        ui.add(field).labelled_by(label);
        if count != classes.count() {
            classes.set_count(count);
        }
    });
}

/// The colour, the lower end and the name of each class.
fn show_classes(ui: &mut Ui, classes: &mut Classes) {
    let (texts, spread) = (class_names(classes, (1.0, 0.0)), class_spread(classes));
    for (index, text) in texts.iter().enumerate() {
        steady(ui, ("class", index), |ui| {
            choose_colour(ui, &mut classes.classes_mut()[index].colour, text);
            let size = vec2(72.0, ui.spacing().interact_size.y);
            if index == 0 {
                ui.add_sized(size, egui::Label::new(RichText::new("lowest").weak()));
            } else {
                show_limit(ui, classes, index - 1, spread, size);
            }
            let name = &mut classes.classes_mut()[index].name;
            choose_name(ui, name, text);
        });
    }
}

/// A limit moves between the ones beside it.
fn show_limit(ui: &mut Ui, classes: &mut Classes, index: usize, spread: f64, size: egui::Vec2) {
    let limits = classes.limits();
    let before = limits[index];
    let below = index.checked_sub(1).map_or(f64::MIN, |it| limits[it]);
    let above = limits.get(index + 1).copied().unwrap_or(f64::MAX);
    let mut limit = before;
    let field = DragValue::new(&mut limit)
        .range(below..=above)
        .speed(spread / 200.0)
        .update_while_editing(false)
        .custom_formatter(|value, _| number(value, spread));
    ui.add_sized(size, field)
        .on_hover_text("Where the class begins");
    // Leaving the field without a change must not round the limit to what is shown.
    let shown = number(before, spread).parse();
    if limit != before && shown != Ok(limit) {
        classes.set_limit(index, limit);
    }
}

fn choose_colour(ui: &mut Ui, colour: &mut [u8; 4], of: &str) {
    let button = ui.color_edit_button_srgba_unmultiplied(colour);
    panels::name(&button, &format!("Colour of {of}"));
}

/// Without a name, the values themselves stand for a class.
fn choose_name(ui: &mut Ui, name: &mut String, instead: &str) {
    let field = egui::TextEdit::singleline(name)
        .hint_text(instead)
        .char_limit(200)
        .desired_width(ui.available_width());
    ui.add(field)
        .on_hover_text("The name that the legend shows");
}

fn choose_value_colours(ui: &mut Ui, values: &mut UniqueValues, palette: Option<&[[u8; 4]]>) {
    let own = match palette {
        Some(_) => "Those of the file",
        None => "Easy to tell apart",
    };
    let (mut ramp, mut is_reversed) = (values.ramp(), values.is_reversed());
    choice(ui, "Colours:", ramp.map_or(own, Ramp::name), |ui| {
        ui.selectable_value(&mut ramp, None, own);
        ui.separator();
        list_ramps(ui, |ui, other| {
            ui.selectable_value(&mut ramp, Some(other), other.name());
        });
    });
    if ramp.is_some() {
        ui.checkbox(&mut is_reversed, "The other way round");
    }
    if (ramp, is_reversed) != (values.ramp(), values.is_reversed()) {
        values.set_ramp(ramp, is_reversed, palette);
    }
}

/// A row whose fields keep what is being typed when something appears or goes above it: egui tells fields apart by counting
/// what comes before them. `name` has to be the only one of its kind beside the others.
pub fn steady(ui: &mut Ui, name: impl egui::AsIdSalt, show: impl FnOnce(&mut Ui)) {
    let id = ui.scope_id().with("steady").with(name);
    ui.horizontal(|ui| ui.scope_builder(egui::UiBuilder::new().scope_id(id), show));
}

/// Something to choose, with what it is for in front of it.
pub fn labelled(ui: &mut Ui, label: &str, show: impl FnOnce(&mut Ui, egui::Id)) {
    steady(ui, label, |ui| {
        // All begin in line.
        let start = ui.cursor().left() + 80.0;
        let label = ui.label(label);
        ui.add_space((start - ui.cursor().left()).max(0.0));
        show(ui, label.id);
    });
}

/// A list to choose from.
pub fn choice(ui: &mut Ui, label: &str, chosen: &str, show: impl FnOnce(&mut Ui)) {
    labelled(ui, label, |ui, label| {
        ComboBox::from_id_salt(label)
            .selected_text(chosen)
            .width(ui.available_width())
            .truncate()
            .height(480.0)
            .show_ui(ui, show)
            .response
            .labelled_by(label);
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

pub fn band_name(info: &RasterInfo, number: usize) -> String {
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
        list_ramps(ui, |ui, ramp| {
            ui.selectable_value(chosen, ramp, ramp.name());
        });
    });
}

fn list_ramps(ui: &mut Ui, mut show: impl FnMut(&mut Ui, Ramp)) {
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
            show_ramp(ui, ramp, false, &Finish::default(), vec2(90.0, 12.0));
            show(ui, ramp);
        });
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_to_hide_are_read_as_they_are_shown() {
        for text in ["", "-9999", "-9999; 250 to 255", "-3 to -1.5; 0.1"] {
            assert_eq!(hidden_text(&hidden_values(text).unwrap()), text);
        }
        assert_eq!(
            hidden_text(&hidden_values(" 1;;  2   to 3 ;").unwrap()),
            "1; 2 to 3"
        );
        for text in ["none", "3 to 1", "1 to", "1, 2", "NaN", "inf"] {
            assert!(hidden_values(text).is_none(), "{text}");
        }
        assert!(hidden_values(&"1;".repeat(MOST_HIDDEN + 1)).is_none());
    }
}
