//! Measuring lengths and areas with clicks on the map.

use eframe::egui::{
    self, Align2, Color32, FontId, Key, Painter, Pos2, Rect, Response, Stroke, Ui, pos2, vec2,
};
use geotiffy_core::{Area, Crs, Measure, Ruler, Shape, convert_points, crosses_itself};

use super::view::View;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Length,
    Area,
    /// Two opposite corners.
    Rectangle,
}

/// A line or an outline that the user draws.
pub struct Measuring {
    pub kind: Kind,
    /// On the map.
    places: Vec<(f64, f64)>,
    /// The next click starts a new one.
    is_finished: bool,
}

/// What is known about the line or outline.
pub struct Measured {
    pub whole: Option<Measure>,
    /// The last side of a line, or the length of the whole outline.
    pub length: Option<Measure>,
    pub crosses_itself: bool,
}

impl Measuring {
    pub fn new(kind: Kind) -> Self {
        Measuring {
            kind,
            places: Vec::new(),
            is_finished: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    pub fn is_finished(&self) -> bool {
        self.is_finished
    }

    /// What has been drawn, once it is finished and has an inside.
    pub fn shape(&self) -> Option<Shape> {
        match (self.kind, &self.places[..]) {
            _ if !self.is_finished => None,
            (Kind::Rectangle, &[one, other]) => Some(Shape::Area(Area {
                west: one.0.min(other.0),
                south: one.1.min(other.1),
                east: one.0.max(other.0),
                north: one.1.max(other.1),
            })),
            (Kind::Area, places) if places.len() > 2 => {
                Some(Shape::Polygons(vec![vec![places.to_vec()]]))
            }
            _ => None,
        }
    }

    pub fn crosses_itself(&self) -> bool {
        self.kind == Kind::Area && crosses_itself(&self.places)
    }

    /// The places so far, once they make a line.
    pub fn line(&self) -> Option<&[(f64, f64)]> {
        let is_line = self.places.iter().any(|place| *place != self.places[0]);
        is_line.then_some(&self.places)
    }

    /// Takes a click on the map, and the keys if they are for it. Says whether measuring goes on.
    pub fn follow_input(
        &mut self,
        ui: &Ui,
        map: &Response,
        window: Rect,
        view: View,
        has_keys: bool,
    ) -> bool {
        if map.double_clicked() {
            // Its first click has set the last place already.
            self.is_finished = true;
        } else if map.clicked()
            && !map.triple_clicked()
            && let Some(pointer) = map.interact_pointer_pos()
        {
            if self.is_finished {
                self.places.clear();
                self.is_finished = false;
            }
            self.places.push(view.to_map(window, pointer));
            self.is_finished = self.kind == Kind::Rectangle && self.places.len() == 2;
        }
        if !has_keys {
            return true;
        }
        let pressed = |key: Key| ui.input(|input| input.key_pressed(key));
        if pressed(Key::Enter) && !self.is_empty() {
            self.is_finished = true;
        }
        if pressed(Key::Backspace) {
            self.places.pop();
            self.is_finished = false;
        }
        if pressed(Key::Escape) {
            if self.is_empty() {
                return false;
            }
            self.places.clear();
            self.is_finished = false;
        }
        true
    }

    /// The corners so far, with the one under the pointer as long as more are to come.
    fn with_pointer(&self, pointer: Option<(f64, f64)>) -> Vec<(f64, f64)> {
        let mut places = self.places.clone();
        if !self.is_finished && !places.is_empty() {
            places.extend(pointer);
        }
        if let (Kind::Rectangle, &[one, other]) = (self.kind, &places[..]) {
            places = vec![one, (other.0, one.1), other, (one.0, other.1)];
        }
        places
    }

    pub fn measured(&self, ruler: &Ruler, pointer: Option<(f64, f64)>) -> Measured {
        let places = self.with_pointer(pointer);
        match self.kind {
            Kind::Length => Measured {
                whole: ruler.length(&places),
                length: ruler.length(&places[places.len().saturating_sub(2)..]),
                crosses_itself: false,
            },
            Kind::Area | Kind::Rectangle => {
                let outline: Vec<_> = places.iter().chain(places.first()).copied().collect();
                Measured {
                    whole: ruler.area(&places),
                    length: ruler.length(&outline),
                    crosses_itself: crosses_itself(&places),
                }
            }
        }
    }

    pub fn draw(
        &self,
        painter: &Painter,
        window: Rect,
        view: View,
        pointer: Option<(f64, f64)>,
        text: &str,
    ) {
        let places = self.with_pointer(pointer);
        let mut line: Vec<Pos2> = places
            .iter()
            .map(|&place| view.to_window(window, place))
            .collect();
        let corners = line.len();
        if self.kind != Kind::Length && corners > 2 {
            line.push(line[0]);
        }
        // Dark around light, so that it can be seen on any map.
        for (width, colour) in [(4.5, Color32::from_black_alpha(170)), (2.0, Color32::WHITE)] {
            for side in line.windows(2) {
                painter.line_segment([side[0], side[1]], Stroke::new(width, colour));
            }
        }
        for &place in &self.places {
            painter.circle(
                view.to_window(window, place),
                3.5,
                Color32::WHITE,
                Stroke::new(1.5, Color32::BLACK),
            );
        }
        if let Some(&last) = line[..corners].last().filter(|_| corners > 1) {
            let font = FontId::proportional(14.0);
            let text = painter.layout_no_wrap(text.to_owned(), font, Color32::WHITE);
            let beside = last + vec2(14.0, 10.0);
            // Stays in view at the right and the lower edge.
            let most = window.max - text.size() - vec2(8.0, 6.0);
            let corner = pos2(beside.x.min(most.x), beside.y.min(most.y));
            let place = Align2::LEFT_TOP.anchor_size(corner, text.size());
            painter.rect_filled(
                place.expand2(vec2(5.0, 3.0)),
                3.0,
                Color32::from_black_alpha(190),
            );
            painter.galley(corner, text, Color32::WHITE);
        }
    }

    /// Takes the places along to another coordinate system. If one has no place there, all are given up.
    pub fn move_to(&mut self, from: &Crs, to: &Crs) {
        let moved = convert_points(from, to, &self.places).ok();
        let moved = moved.and_then(|places| places.into_iter().collect::<Option<Vec<_>>>());
        self.places = moved.unwrap_or_default();
    }
}

pub fn length_text(length: Option<Measure>) -> String {
    let Some(Measure { value, in_metres }) = length else {
        return "not known here".into();
    };
    match in_metres {
        false => format!("{value:.2} units of the map"),
        true if value < 10_000.0 => format!("{value:.2} m"),
        true => format!("{:.3} km", value / 1000.0),
    }
}

pub fn area_text(area: Option<Measure>) -> String {
    let Some(Measure { value, in_metres }) = area else {
        return "not known here".into();
    };
    match in_metres {
        false => format!("{value:.2} square units of the map"),
        true if value < 10_000.0 => format!("{value:.2} m²"),
        true if value < 1e6 => format!("{:.4} ha", value / 1e4),
        true => format!("{:.4} km²", value / 1e6),
    }
}

pub fn text(kind: Kind, measured: &Measured) -> String {
    match kind {
        Kind::Length => length_text(measured.whole),
        Kind::Area | Kind::Rectangle => area_text(measured.whole),
    }
}

pub fn show(ui: &mut Ui, measuring: &Measuring, measured: &Measured) {
    let (title, other) = match measuring.kind {
        Kind::Length => ("Length", "Last part"),
        Kind::Area | Kind::Rectangle => ("Area", "Outline"),
    };
    egui::Grid::new("measured").num_columns(2).show(ui, |ui| {
        ui.strong(title);
        ui.strong(text(measuring.kind, measured));
        ui.end_row();
        ui.label(other);
        ui.label(length_text(measured.length));
        ui.end_row();
    });
    if measured.crosses_itself {
        super::layers::warning(
            ui,
            "The outline crosses itself, so its parts count against each other.",
        );
    }
    let hint = match measuring.is_finished {
        true => "Click to start again. Escape clears.",
        false => {
            "Click to add points, double-click or Enter to finish. Backspace takes the last one back, Escape clears."
        }
    };
    ui.add(egui::Label::new(egui::RichText::new(hint).weak().small()).wrap());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_shown_in_the_unit_that_suits_them() {
        let metres = |value| {
            Some(Measure {
                value,
                in_metres: true,
            })
        };
        assert_eq!(length_text(metres(12.345)), "12.35 m");
        assert_eq!(length_text(metres(12_345.6)), "12.346 km");
        assert_eq!(area_text(metres(99.0)), "99.00 m²");
        assert_eq!(area_text(metres(25_000.0)), "2.5000 ha");
        assert_eq!(area_text(metres(2.5e6)), "2.5000 km²");
        assert_eq!(
            length_text(Some(Measure {
                value: 3.0,
                in_metres: false
            })),
            "3.00 units of the map"
        );
        assert_eq!(area_text(None), "not known here");
    }
}
