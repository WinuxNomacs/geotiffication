//! Two layers beside each other on the map, on the two sides of a line that can be dragged.

use eframe::egui::{
    self, Align2, Color32, FontId, Id, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2,
};
use geotiffy_core::{
    Area, Channel, Colours, LayerData, LayerId, Map, Range, RasterLayer, Rule, Style,
};

use super::App;
use super::legend::number;
use super::panels::name;
use super::sources::conversion;

/// How close to the side of the map the line can get, in points. It can always be reached there.
const MARGIN: f32 = 16.0;

/// The room that the grip and a name take on one side of a level line, in points.
const BESIDE: f32 = 44.0;

/// How far from the line the pointer still takes hold of it, in points.
const REACH: f32 = 6.0;

/// The radius of the grip in the middle of the line, in points.
const GRIP: f32 = 11.0;

/// Longer names would cover the map.
const LONGEST_NAME: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shows {
    /// One layer on each side of the line.
    Both,
    Left,
    Right,
}

pub struct Comparing {
    /// Above the line when it is level.
    pub left: LayerId,
    /// Below the line when it is level.
    pub right: LayerId,
    pub shows: Shows,
    is_level: bool,
    /// Where the line is, from 0 at the left or upper side of the map to 1.
    place: f32,
    /// Draws both in the colours of the left one, if that is possible.
    has_same_colours: bool,
    /// The line follows the pointer, which took hold of it beside the grip.
    is_held: bool,
    /// How much of the upper side of the map the tools cover, in points.
    pub covered: f32,
}

/// What the user chose in the bar.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Choice {
    Show(Shows),
    Turn,
    Swap,
    SameColours(bool),
    End,
}

/// Styles for the left and the right layer, and the values that their colours go from and to. Or why there are none.
type SameColours = Result<([Style; 2], String), &'static str>;

impl Comparing {
    pub fn new(left: LayerId, right: LayerId) -> Self {
        Comparing {
            left,
            right,
            shows: Shows::Both,
            is_level: false,
            place: 0.5,
            has_same_colours: false,
            is_held: false,
            covered: 0.0,
        }
    }

    /// Shows one layer whole, and the other one the next time.
    fn switch(&mut self) {
        self.shows = match self.shows {
            Shows::Both | Shows::Right => Shows::Left,
            Shows::Left => Shows::Right,
        };
    }

    /// The place of the line, in points from the left or upper side of the window.
    fn offset(&self, window: Rect) -> f32 {
        let (length, first, last) = match self.is_level {
            true => (window.height(), self.covered + BESIDE, BESIDE),
            false => (window.width(), MARGIN, MARGIN),
        };
        // On a small map the room below the tools counts for more than that at the other end.
        let first = first.min((length - last).max(length / 2.0));
        (self.place * length).clamp(first, (length - last).max(first))
    }

    /// The part of the window in which a layer is drawn. `None` for a layer that is not compared.
    pub fn part(&self, layer: LayerId, window: Rect) -> Option<Rect> {
        let is_left = layer == self.left;
        if !is_left && layer != self.right {
            return None;
        }
        Some(match (self.shows, is_left) {
            (Shows::Left, true) | (Shows::Right, false) => window,
            (Shows::Left, false) | (Shows::Right, true) => {
                Rect::from_min_size(window.min, Vec2::ZERO)
            }
            (Shows::Both, _) => {
                let offset = self.offset(window);
                let (first, second) = match self.is_level {
                    true => window.split_top_bottom_at_y(window.top() + offset),
                    false => window.split_left_right_at_x(window.left() + offset),
                };
                if is_left { first } else { second }
            }
        })
    }

    /// The same part of the map, of which the window shows `area`. `None` when nothing of the layer is seen.
    pub fn part_of(&self, layer: LayerId, window: Rect, area: &Area) -> Option<Area> {
        let Some(part) = self.part(layer, window) else {
            return Some(*area);
        };
        let x =
            |at: f32| area.west + area.width() * f64::from((at - window.left()) / window.width());
        let y =
            |at: f32| area.north - area.height() * f64::from((at - window.top()) / window.height());
        let is_seen = part.width() > 0.0 && part.height() > 0.0;
        is_seen.then(|| Area {
            west: x(part.left()),
            east: x(part.right()),
            north: y(part.top()),
            south: y(part.bottom()),
        })
    }

    /// The ends of the line, when there is one.
    pub fn line(&self, window: Rect) -> Option<[Pos2; 2]> {
        if self.shows != Shows::Both {
            return None;
        }
        let offset = self.offset(window);
        Some(match self.is_level {
            true => {
                let y = window.top() + offset;
                [pos2(window.left(), y), pos2(window.right(), y)]
            }
            false => {
                let x = window.left() + offset;
                [pos2(x, window.top()), pos2(x, window.bottom())]
            }
        })
    }

    fn move_to(&mut self, pointer: Pos2, window: Rect) {
        let place = match self.is_level {
            true => (pointer.y - window.top()) / window.height(),
            false => (pointer.x - window.left()) / window.width(),
        };
        self.place = place.clamp(0.0, 1.0);
    }

    fn show_cursor(&self, ui: &Ui) {
        ui.ctx().set_cursor_icon(match self.is_level {
            true => egui::CursorIcon::ResizeVertical,
            false => egui::CursorIcon::ResizeHorizontal,
        });
    }

    /// Lets the line be dragged beside its grip. Returns whether the pointer has it, so that the map stays where it is.
    /// Clicks and the wheel go to the map there, as everywhere.
    fn hold(&mut self, ui: &Ui, map: &egui::Response, window: Rect) -> bool {
        let line = self.line(window);
        let near = line.map_or(Rect::NOTHING, |line| Rect::from_points(&line).expand(REACH));
        if map.drag_started_by(egui::PointerButton::Primary) {
            let began = ui.input(|input| input.pointer.press_origin());
            self.is_held = began.is_some_and(|began| near.contains(began));
        }
        // Until the button is let go, also when the space bar has taken the line away.
        self.is_held &= map.dragged_by(egui::PointerButton::Primary);
        if self.is_held
            && line.is_some()
            && let Some(pointer) = map.interact_pointer_pos()
        {
            self.move_to(pointer, window);
        }
        let is_near = map
            .hover_pos()
            .is_some_and(|pointer| near.contains(pointer));
        if line.is_some() && self.is_held || is_near && !map.dragged() {
            self.show_cursor(ui);
        }
        self.is_held
    }

    /// Draws the line with the names of the layers beside it, and lets its grip be dragged.
    fn show_line(&mut self, ui: &Ui, window: Rect, names: [&str; 2]) {
        let Some(line) = self.line(window) else {
            return;
        };
        let middle = line[0].lerp(line[1], 0.5);
        let reach = Rect::from_center_size(middle, Vec2::splat(2.0 * GRIP));
        let id = Id::unique("line between the layers");
        let handle = ui.interact(reach, id, Sense::drag());
        name(&handle, "Line between the layers");
        if handle.hovered() || handle.dragged() {
            self.show_cursor(ui);
        }
        if handle.dragged()
            && let Some(pointer) = handle.interact_pointer_pos()
        {
            self.move_to(pointer, window);
            // The layers were drawn before this.
            ui.ctx().request_repaint();
        }

        let painter = ui.painter().with_clip_rect(window);
        let dark = Color32::from_black_alpha(170);
        for (width, colour) in [(4.0, dark), (1.8, Color32::WHITE)] {
            painter.line_segment(line, Stroke::new(width, colour));
        }
        painter.circle(middle, GRIP, Color32::WHITE, Stroke::new(1.5, dark));
        // Across the line: the two ways in which it can be dragged.
        let across = match self.is_level {
            true => vec2(0.0, 1.0),
            false => vec2(1.0, 0.0),
        };
        for way in [-1.0, 1.0] {
            let tip = middle + across * way * 7.0;
            let back = middle + across * way * 2.5;
            let side = across.rot90() * 4.0;
            painter.add(egui::Shape::convex_polygon(
                vec![tip, back + side, back - side],
                Color32::from_gray(60),
                Stroke::NONE,
            ));
        }
        let gap = across * (GRIP + 10.0);
        let aligns = match self.is_level {
            true => [Align2::CENTER_BOTTOM, Align2::CENTER_TOP],
            false => [Align2::RIGHT_CENTER, Align2::LEFT_CENTER],
        };
        draw_name(&painter, &shortened(names[0]), middle - gap, aligns[0]);
        draw_name(&painter, &shortened(names[1]), middle + gap, aligns[1]);
    }

    /// The bar with what can be chosen. `range` says which values the same colours stand for, or why there are none.
    fn show_bar(
        &self,
        ui: &mut Ui,
        names: [&str; 2],
        range: &Result<String, &str>,
    ) -> Option<Choice> {
        let mut choice = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Compare");
            let both = ui
                .selectable_label(self.shows == Shows::Both, "Both")
                .on_hover_text("Both, with a line between them to drag");
            if both.clicked() {
                choice = Some(Choice::Show(Shows::Both));
            }
            for (shows, layer) in [(Shows::Left, names[0]), (Shows::Right, names[1])] {
                let label = ui
                    .selectable_label(self.shows == shows, shortened(layer))
                    .on_hover_text("Only this one. The space bar switches between the two");
                name(&label, &format!("Only {layer}"));
                if label.clicked() {
                    choice = Some(Choice::Show(shows));
                }
            }
            ui.separator();
            let (turn, hint) = match self.is_level {
                true => ("Upright line", "The layers left and right of the line"),
                false => ("Level line", "The layers above and below the line"),
            };
            let turn = ui
                .add_enabled(self.shows == Shows::Both, egui::Button::new(turn))
                .on_hover_text(hint);
            if turn.clicked() {
                choice = Some(Choice::Turn);
            }
            let swap = ui
                .button("Swap")
                .on_hover_text("Each layer on the other side");
            if swap.clicked() {
                choice = Some(Choice::Swap);
            }
            ui.separator();
            let mut is_same = self.has_same_colours && range.is_ok();
            let checkbox = egui::Checkbox::new(&mut is_same, "Same colours");
            let mut checkbox = ui
                .add_enabled(range.is_ok(), checkbox)
                .on_hover_text(format!(
                    "Both in the colours of {}, so that a difference in colour is one in value",
                    names[0]
                ));
            if let Err(reason) = range {
                checkbox = checkbox.on_disabled_hover_text(*reason);
            }
            if checkbox.changed() {
                choice = Some(Choice::SameColours(is_same));
            }
            if let (true, Ok(range)) = (is_same, range) {
                ui.weak(range);
            }
            ui.separator();
            let end = ui.button("End").on_hover_text("Stop comparing (Esc)");
            name(&end, "End comparing");
            if end.clicked() {
                choice = Some(Choice::End);
            }
        });
        choice
    }
}

fn shortened(name: &str) -> String {
    match name.char_indices().nth(LONGEST_NAME) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name.to_owned(),
    }
}

fn draw_name(painter: &Painter, text: &str, at: Pos2, align: Align2) {
    let font = FontId::proportional(13.0);
    let text = painter.layout_no_wrap(text.to_owned(), font, Color32::WHITE);
    let place = align.anchor_size(at, text.size());
    let behind = place.expand2(vec2(5.0, 2.0));
    painter.rect_filled(behind, 3.0, Color32::from_black_alpha(170));
    painter.galley(place.min, text, Color32::WHITE);
}

/// What the colours of a layer that shows one band in a ramp stand for.
struct Span {
    band: usize,
    scale: f64,
    offset: f64,
    low: f64,
    high: f64,
    unit: Option<String>,
}

impl Span {
    fn of(raster: &RasterLayer) -> Option<Span> {
        let Colours::Ramp { channel, .. } = &raster.style.colours else {
            return None;
        };
        let range = channel.range?;
        let (scale, offset) = conversion(&raster.info, channel.band);
        let [one, other] = [range.low(), range.high()].map(|stored| stored * scale + offset);
        let band = raster.info.bands.get(channel.band - 1)?;
        Some(Span {
            band: channel.band,
            scale,
            offset,
            low: one.min(other),
            high: one.max(other),
            unit: band.unit.clone(),
        })
    }
}

/// The colours of the left layer for both, between the lowest and the highest value that either of them shows.
fn same_colours(left: &RasterLayer, right: &RasterLayer) -> SameColours {
    const REASON: &str = "Only for two layers that show one band in grey or in a colour ramp, which \"Style\" offers";
    let (Some(one), Some(other)) = (Span::of(left), Span::of(right)) else {
        return Err(REASON);
    };
    if let (Some(one), Some(other)) = (&one.unit, &other.unit)
        && one != other
    {
        return Err("Not for layers with different units");
    }
    let (low, high) = (one.low.min(other.low), one.high.max(other.high));
    let style = |raster: &RasterLayer, span: &Span| {
        let [start, end] = [low, high].map(|value| (value - span.offset) / span.scale);
        let range = Range::new(start.min(end), start.max(end))?;
        let mut style = left.style.clone();
        // Named by the numbers that the file itself stores.
        (style.finish.hidden).clone_from(&raster.style.finish.hidden);
        if let Colours::Ramp {
            channel,
            is_reversed,
            ..
        } = &mut style.colours
        {
            *channel = Channel {
                range: Some(range),
                ..Channel::new(span.band, Rule::Typed)
            };
            // Where one file stores high values as low numbers, its ramp runs the other way.
            *is_reversed ^= (span.scale < 0.0) != (one.scale < 0.0);
        }
        Some(style)
    };
    let (Some(for_left), Some(for_right)) = (style(left, &one), style(right, &other)) else {
        return Err(REASON);
    };
    let unit = one.unit.or(other.unit).map(|unit| format!(" {unit}"));
    let [low, high] = [low, high].map(|value| number(value, high - low));
    let text = format!("{low} to {high}{}", unit.unwrap_or_default());
    Ok(([for_left, for_right], text))
}

fn raster(map: &Map, layer: LayerId) -> Option<&RasterLayer> {
    match &map.layer(layer)?.data {
        LayerData::Raster(raster) => Some(raster),
        _ => None,
    }
}

impl App {
    pub(super) fn compare(&mut self, left: LayerId, right: LayerId) {
        self.end_comparing();
        for layer in [left, right] {
            if let Some(layer) = self.map.layer_mut(layer) {
                layer.is_visible = true;
            }
        }
        self.comparing = Some(Comparing::new(left, right));
    }

    pub(super) fn end_comparing(&mut self) {
        if let Some(comparing) = self.comparing.take()
            && comparing.has_same_colours
        {
            self.draw_anew(comparing.left);
            self.draw_anew(comparing.right);
        }
    }

    /// Ends when one of the two is gone or hidden.
    pub(super) fn check_comparing(&mut self) {
        let is_seen = |layer: LayerId| {
            let is_visible = self.map.layer(layer).is_some_and(|it| it.is_visible);
            is_visible && raster(&self.map, layer).is_some()
        };
        if (self.comparing.as_ref()).is_some_and(|it| !is_seen(it.left) || !is_seen(it.right)) {
            self.end_comparing();
        }
    }

    fn same_colours(&self) -> Option<SameColours> {
        let comparing = self.comparing.as_ref()?;
        let left = raster(&self.map, comparing.left)?;
        let right = raster(&self.map, comparing.right)?;
        Some(same_colours(left, right))
    }

    /// The style that a layer is drawn in now. It is not its own while two layers are compared in the same colours.
    pub(super) fn drawn_style(&self, layer: LayerId) -> Option<Style> {
        if self.coloured_with(layer).is_some()
            && let Some(Ok(([left, right], _))) = self.same_colours()
        {
            let is_left = self.comparing.as_ref().is_some_and(|it| it.left == layer);
            return Some(if is_left { left } else { right });
        }
        self.style(layer).cloned()
    }

    /// The layer that is drawn in the same colours as this one.
    pub(super) fn coloured_with(&self, layer: LayerId) -> Option<LayerId> {
        let comparing = (self.comparing.as_ref()).filter(|it| it.has_same_colours)?;
        match layer {
            _ if layer == comparing.left => Some(comparing.right),
            _ if layer == comparing.right => Some(comparing.left),
            _ => None,
        }
    }

    /// Whether the pointer drags the line. Where something is drawn on the map, only the grip can be dragged.
    pub(super) fn hold_line(&mut self, ui: &Ui, map: &egui::Response, window: Rect) -> bool {
        let is_drawing = self.is_drawing_on_map();
        match &mut self.comparing {
            Some(comparing) if !is_drawing => comparing.hold(ui, map, window),
            _ => false,
        }
    }

    /// The styles of the layers that the map does not draw in their own one now.
    pub(super) fn lent_styles(&self) -> Vec<(LayerId, Style)> {
        let comparing = (self.comparing.as_ref()).filter(|it| it.has_same_colours);
        match (comparing, self.same_colours()) {
            (Some(comparing), Some(Ok(([left, right], _)))) => {
                vec![(comparing.left, left), (comparing.right, right)]
            }
            _ => Vec::new(),
        }
    }

    /// The line on the map, and the key that switches between the layers.
    pub(super) fn use_comparing(&mut self, ui: &Ui, window: Rect) {
        let has_keys = self.map_has_keys(ui.ctx());
        let Some(comparing) = &mut self.comparing else {
            return;
        };
        // A key that is held down is pressed again and again. Pictures that take turns so fast can harm people.
        let is_pressed = |event: &egui::Event| {
            matches!(
                event,
                egui::Event::Key {
                    key: egui::Key::Space,
                    pressed: true,
                    repeat: false,
                    ..
                }
            )
        };
        if has_keys && ui.input(|input| input.events.iter().any(is_pressed)) {
            comparing.switch();
            // The layers were drawn before this.
            ui.ctx().request_repaint();
        }
        let names = names(&self.map, comparing);
        comparing.show_line(ui, window, names);
    }

    pub(super) fn show_comparing(&mut self, ui: &mut Ui) {
        let (Some(comparing), Some(same)) = (&self.comparing, self.same_colours()) else {
            return;
        };
        let range = same.map(|(_, range)| range);
        let choice = comparing.show_bar(ui, names(&self.map, comparing), &range);
        let (Some(choice), Some(comparing)) = (choice, &mut self.comparing) else {
            return;
        };
        ui.ctx().request_repaint();
        let is_redrawn = match choice {
            Choice::Show(shows) => {
                comparing.shows = shows;
                false
            }
            Choice::Turn => {
                comparing.is_level = !comparing.is_level;
                false
            }
            Choice::Swap => {
                std::mem::swap(&mut comparing.left, &mut comparing.right);
                comparing.has_same_colours
            }
            Choice::SameColours(is_same) => {
                comparing.has_same_colours = is_same;
                true
            }
            Choice::End => return self.end_comparing(),
        };
        if is_redrawn {
            let (left, right) = (comparing.left, comparing.right);
            self.draw_anew(left);
            self.draw_anew(right);
        }
    }
}

fn names<'a>(map: &'a Map, comparing: &Comparing) -> [&'a str; 2] {
    [comparing.left, comparing.right]
        .map(|layer| map.layer(layer).map_or("", |layer| layer.name.as_str()))
}

#[cfg(test)]
mod tests {
    use geotiffy_core::{BasemapLayer, Service};

    use super::*;

    const WINDOW: Rect = Rect {
        min: pos2(100.0, 50.0),
        max: pos2(500.0, 250.0),
    };

    fn two() -> Comparing {
        let mut map = Map::default();
        let mut add = || {
            let service = Service::listed()[0].clone();
            map.add("a", LayerData::Basemap(Box::new(BasemapLayer { service })))
        };
        Comparing::new(add(), add())
    }

    #[test]
    fn the_two_parts_fill_the_map_and_the_line_stays_within_reach() {
        let mut comparing = two();
        comparing.covered = 20.0;
        for (place, is_level, at) in [
            (0.25, false, 200.0),
            (0.0, false, 116.0),
            (1.0, false, 484.0),
            (0.5, true, 150.0),
            (0.0, true, 114.0),
            (1.0, true, 206.0),
        ] {
            (comparing.place, comparing.is_level) = (place, is_level);
            let [left, right] = [comparing.left, comparing.right]
                .map(|layer| comparing.part(layer, WINDOW).unwrap());
            assert_eq!(left.union(right), WINDOW);
            let [start, end] = comparing.line(WINDOW).unwrap();
            let edges = match is_level {
                true => [left.bottom(), right.top(), start.y, end.y],
                false => [left.right(), right.left(), start.x, end.x],
            };
            assert_eq!(edges, [at; 4]);
        }
        // Tools that cover more than half of a small map.
        (comparing.place, comparing.covered) = (0.5, 120.0);
        assert_eq!(comparing.line(WINDOW).unwrap()[0].y, 206.0);
        // Smaller than the margins on both sides.
        let tiny = Rect::from_min_max(pos2(0.0, 0.0), pos2(10.0, 10.0));
        assert_eq!(comparing.line(tiny).unwrap()[0].y, 5.0);
    }

    #[test]
    fn a_part_of_the_window_is_the_same_part_of_the_map() {
        let area = Area {
            west: 1000.0,
            east: 1400.0,
            south: 0.0,
            north: 200.0,
        };
        let mut comparing = two();
        comparing.place = 0.25;
        let left = comparing.part_of(comparing.left, WINDOW, &area).unwrap();
        assert_eq!((left.west, left.east), (1000.0, 1100.0));
        comparing.is_level = true;
        let below = comparing.part_of(comparing.right, WINDOW, &area).unwrap();
        assert_eq!((below.north, below.south), (150.0, 0.0));
        comparing.switch();
        assert_eq!(comparing.part_of(comparing.left, WINDOW, &area), Some(area));
        assert_eq!(comparing.part_of(comparing.right, WINDOW, &area), None);
    }

    /// One file stores metres, and the other one hundredths below 500 m: 400 m as 10,000.
    #[test]
    fn the_same_colours_stand_for_the_same_heights_in_files_that_store_them_differently() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("heights.tif");
        test_files::write_bytes(&file, (4, 4, 1), (0.0, 0.0), 1.0, |x, _, _| x as u8);
        let info = geotiffy_core::Raster::open(&file).unwrap().info().clone();
        let layer = |conversion, unit: Option<&str>, low, high| {
            let mut info = info.clone();
            info.bands[0].conversion = conversion;
            info.bands[0].unit = unit.map(str::to_owned);
            let range = Range::new(low, high);
            let style = Style::grey(Channel {
                range,
                ..Channel::new(1, Rule::Typed)
            });
            RasterLayer { info, style }
        };
        let metres = layer((1.0, 0.0), Some("m"), 350.0, 420.0);
        let mut below = layer((-0.01, 500.0), None, 10_000.0, 20_000.0);
        (below.style.finish.hidden).extend(Range::new(0.0, 0.0));
        let ([left, right], text) = same_colours(&metres, &below).unwrap();
        assert_eq!(text, "300 to 420 m");
        let shown = |style: &Style| {
            let Colours::Ramp {
                channel,
                is_reversed,
                ..
            } = &style.colours
            else {
                panic!("not a ramp");
            };
            let range = channel.range.unwrap();
            (range.low().round(), range.high().round(), *is_reversed)
        };
        assert_eq!(shown(&left), (300.0, 420.0, false));
        assert_eq!(shown(&right), (8000.0, 20_000.0, true));
        // Each file keeps its own values for no data.
        assert!(left.finish.hidden.is_empty() && right.finish.hidden.len() == 1);

        let feet = layer((1.0, 0.0), Some("ft"), 1000.0, 1200.0);
        assert!(same_colours(&metres, &feet).is_err());
    }

    #[test]
    fn long_names_are_cut_between_letters() {
        assert_eq!(shortened("June"), "June");
        let long = "ö".repeat(LONGEST_NAME + 1);
        let expected = format!("{}…", "ö".repeat(LONGEST_NAME));
        assert_eq!(shortened(&long), expected);
    }
}
