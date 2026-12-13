use eframe::egui::{Pos2, Rect, Vec2, pos2};
use geotiffication_core::{Area, Crs, convert_points};

/// The part of the map in the window: what lies in the middle, and how large it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub centre: (f64, f64),
    /// Units of the map for each point of the window.
    pub scale: f64,
}

impl View {
    /// The whole area, with a little room around it.
    pub fn of(area: &Area, window: Vec2) -> Self {
        let across = area.width() / f64::from(window.x.max(1.0));
        let down = area.height() / f64::from(window.y.max(1.0));
        let scale = across.max(down) * 1.05;
        View {
            centre: area.centre(),
            scale: if scale > 0.0 { scale } else { 1.0 },
        }
    }

    pub fn to_window(self, window: Rect, (x, y): (f64, f64)) -> Pos2 {
        let middle = window.center();
        pos2(
            middle.x + ((x - self.centre.0) / self.scale) as f32,
            middle.y + ((self.centre.1 - y) / self.scale) as f32,
        )
    }

    pub fn to_map(self, window: Rect, point: Pos2) -> (f64, f64) {
        let from_middle = point - window.center();
        (
            self.centre.0 + f64::from(from_middle.x) * self.scale,
            self.centre.1 - f64::from(from_middle.y) * self.scale,
        )
    }

    pub fn area(self, window: Rect) -> Area {
        let (west, north) = self.to_map(window, window.min);
        let (east, south) = self.to_map(window, window.max);
        Area {
            west,
            south,
            east,
            north,
        }
    }

    /// Moves the map along with the pointer.
    pub fn drag(&mut self, by: Vec2) {
        self.centre.0 -= f64::from(by.x) * self.scale;
        self.centre.1 += f64::from(by.y) * self.scale;
    }

    /// Enlarges the map `factor` times, while the place under `point` stays there. The scale stays within `scales`.
    pub fn zoom(&mut self, window: Rect, point: Pos2, factor: f64, scales: (f64, f64)) {
        let place = self.to_map(window, point);
        self.scale = (self.scale / factor).clamp(scales.0, scales.1);
        let moved = self.to_map(window, point);
        self.centre.0 += place.0 - moved.0;
        self.centre.1 += place.1 - moved.1;
    }

    /// The same place at the same size in another coordinate system. `None` when it has none there.
    pub fn moved(self, from: &Crs, to: &Crs) -> Option<Self> {
        let (x, y) = self.centre;
        let reach = 100.0 * self.scale;
        let points = [
            (x, y),
            (x - reach, y),
            (x + reach, y),
            (x, y - reach),
            (x, y + reach),
        ];
        let points: Option<Vec<_>> = convert_points(from, to, &points)
            .ok()?
            .into_iter()
            .collect();
        let points = points?;
        let between = |one: usize, other: usize| {
            (points[one].0 - points[other].0).hypot(points[one].1 - points[other].1)
        };
        let scale = (between(1, 2) * between(3, 4)).sqrt() / 200.0;
        (scale.is_finite() && scale > 0.0).then_some(View {
            centre: points[0],
            scale,
        })
    }
}

/// The views to go back and forward to. A movement counts as one, however many steps it takes.
#[derive(Default)]
pub struct History {
    past: Vec<View>,
    future: Vec<View>,
    /// The view where the last movement ended, and the one seen in the last frame with the time since it changed.
    settled: Option<View>,
    last: Option<(View, f64)>,
}

/// In seconds.
const SETTLES_AFTER: f64 = 0.4;

const MOST_REMEMBERED: usize = 100;

impl History {
    /// Call in every frame. Says how long it takes until the view counts as settled, if it does not yet.
    pub fn follow(&mut self, view: View, now: f64) -> Option<f64> {
        let since = match self.last {
            Some((last, since)) if last == view => since,
            _ => {
                self.last = Some((view, now));
                now
            }
        };
        if self.settled == Some(view) {
            return None;
        }
        let left = SETTLES_AFTER - (now - since);
        if self.settled.is_some() && left > 0.0 {
            return Some(left);
        }
        self.settle(view);
        None
    }

    fn settle(&mut self, view: View) {
        if let Some(settled) = self
            .settled
            .replace(view)
            .filter(|&settled| settled != view)
        {
            self.past.push(settled);
            if self.past.len() > MOST_REMEMBERED {
                self.past.remove(0);
            }
            self.future.clear();
        }
    }

    pub fn can_go_back(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn back(&mut self, view: &mut View) {
        self.settle(*view);
        if let Some(previous) = self.past.pop() {
            self.future.push(*view);
            *view = previous;
            self.settled = Some(previous);
        }
    }

    pub fn forward(&mut self, view: &mut View) {
        self.settle(*view);
        if let Some(next) = self.future.pop() {
            self.past.push(*view);
            *view = next;
            self.settled = Some(next);
        }
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::vec2;

    use super::*;

    const WINDOW: Rect = Rect {
        min: pos2(100.0, 50.0),
        max: pos2(900.0, 650.0),
    };

    fn at(x: f64) -> View {
        View {
            centre: (x, 4_982_000.0),
            scale: 0.5,
        }
    }

    #[test]
    fn zooming_keeps_the_place_under_the_pointer() {
        let mut view = at(500_000.0);
        let pointer = pos2(250.0, 600.0);
        let place = view.to_map(WINDOW, pointer);
        view.zoom(WINDOW, pointer, 3.0, (0.01, 100.0));
        assert!((view.to_window(WINDOW, place) - pointer).length() < 0.01);
        view.zoom(WINDOW, pointer, 1e9, (0.01, 100.0));
        assert_eq!(view.scale, 0.01);
        assert!((view.to_window(WINDOW, place) - pointer).length() < 0.01);
    }

    #[test]
    fn a_whole_area_fits_in_the_window_in_the_middle() {
        let area = Area {
            west: 10.0,
            south: 0.0,
            east: 1010.0,
            north: 100.0,
        };
        let view = View::of(&area, WINDOW.size());
        assert!(WINDOW.contains(view.to_window(WINDOW, (area.west, area.north))));
        assert!(WINDOW.contains(view.to_window(WINDOW, (area.east, area.south))));
        assert_eq!(view.centre, (510.0, 50.0));
    }

    #[test]
    fn dragging_moves_the_map_with_the_pointer() {
        let mut view = at(0.0);
        let place = view.to_map(WINDOW, pos2(300.0, 300.0));
        view.drag(vec2(40.0, -25.0));
        let now = view.to_window(WINDOW, place);
        assert!((now - pos2(340.0, 275.0)).length() < 0.01);
    }

    #[test]
    fn one_movement_is_one_step_back() {
        let mut history = History::default();
        assert_eq!(history.follow(at(0.0), 0.0), None);
        for step in 1..=10 {
            let left = history.follow(at(f64::from(step)), 1.0 + f64::from(step) * 0.016);
            assert!(left.is_some());
        }
        assert_eq!(history.follow(at(10.0), 3.0), None);
        history.follow(at(20.0), 4.0);
        history.follow(at(20.0), 5.0);
        let mut view = at(20.0);
        history.back(&mut view);
        assert_eq!(view, at(10.0));
        history.back(&mut view);
        assert_eq!(view, at(0.0));
        assert!(!history.can_go_back());
        history.forward(&mut view);
        history.forward(&mut view);
        assert_eq!(view, at(20.0));
        assert!(!history.can_go_forward());
    }
}
