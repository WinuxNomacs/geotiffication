use eframe::egui::{
    self, Align, Color32, CursorIcon, Id, Layout, Pos2, Rect, RichText, Sense, Ui, Vec2, vec2,
};

/// Where a panel is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    Left,
    Right,
    /// On top of the map, with its top left corner here.
    Floating(Pos2),
}

/// A panel dropped this close to the side of the window docks there.
const DOCKS_WITHIN: f32 = 60.0;

const WIDTH: f32 = 280.0;

/// The room for the buttons at the end of a title.
const BUTTONS_WIDTH: f32 = 56.0;

pub struct Panel {
    name: &'static str,
    pub place: Place,
    pub is_open: bool,
    can_close: bool,
    /// Drawn in this frame. One that moves is drawn in its new place from the next frame on, never twice in one.
    is_drawn: bool,
    /// From the corner of the panel to the pointer that moves it.
    held: Option<Vec2>,
}

impl Panel {
    pub fn new(name: &'static str) -> Self {
        Panel {
            name,
            place: Place::Left,
            is_open: true,
            can_close: false,
            is_drawn: false,
            held: None,
        }
    }

    /// One that opens on the right when it is needed, and can be closed again.
    pub fn closed(name: &'static str) -> Self {
        Panel {
            place: Place::Right,
            is_open: false,
            can_close: true,
            ..Panel::new(name)
        }
    }

    /// The title, which the panel is moved by.
    fn header(&mut self, ui: &mut Ui, window: Rect) {
        let id = Id::unique(("panel", self.name));
        let corner = ui.max_rect().min;
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        // Without the buttons at its end. A click alone does not move the panel: only Sense::drag would start at once.
        let title = bar.with_max_x(bar.right() - BUTTONS_WIDTH);
        let moved = ui
            .interact(title, id, Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::Grab);
        let mut content = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar)
                .layout(Layout::left_to_right(Align::Center)),
        );
        content.add(egui::Label::new(RichText::new(self.name).strong()).selectable(false));
        content.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if self.can_close {
                let close = ui.button("×");
                name(&close, &format!("Close the panel {}", self.name));
                self.is_open &= !close.clicked();
            }
            let menu = ui.menu_button("...", |ui| {
                let floating = Place::Floating(window.min + vec2(320.0, 60.0));
                for (text, place) in [
                    ("Dock on the left", Place::Left),
                    ("Dock on the right", Place::Right),
                    ("Float", floating),
                ] {
                    if ui.button(text).clicked() {
                        self.place = place;
                        ui.ctx().request_repaint();
                        ui.close();
                    }
                }
            });
            name(&menu.response, &format!("Move the panel {}", self.name));
        });

        let pointer = moved.interact_pointer_pos();
        // The pointer may have come far before the movement counts as dragging.
        let pressed = ui.input(|input| input.pointer.press_origin());
        if let (true, Some(pointer)) = (moved.drag_started(), pressed) {
            // A docked panel may be longer than one that floats, but is always held by its title.
            self.held = Some((pointer - corner).clamp(Vec2::ZERO, vec2(WIDTH, 24.0)));
        }
        if let (true, Some(held), Some(pointer)) = (moved.dragged(), self.held, pointer) {
            self.place = Place::Floating(pointer - held);
            // It is drawn there from the next frame on.
            ui.ctx().request_repaint();
            if let Some((side, _)) = near_side(window, pointer) {
                ui.ctx()
                    .layer_painter(egui::LayerId::new(egui::Order::Foreground, id))
                    .rect_filled(side, 0.0, Color32::from_rgba_unmultiplied(80, 140, 255, 60));
            }
        }
        if moved.drag_stopped() {
            self.held = None;
            if let Some((_, place)) = pointer.and_then(|pointer| near_side(window, pointer)) {
                self.place = place;
            }
        }
    }
}

/// The strip that a panel docks in when it is dropped at the pointer.
fn near_side(window: Rect, pointer: Pos2) -> Option<(Rect, Place)> {
    let strip = |from: f32| Rect::from_x_y_ranges(from..=from + DOCKS_WITHIN, window.y_range());
    if pointer.x < window.left() + DOCKS_WITHIN {
        Some((strip(window.left()), Place::Left))
    } else if pointer.x > window.right() - DOCKS_WITHIN {
        Some((strip(window.right() - DOCKS_WITHIN), Place::Right))
    } else {
        None
    }
}

/// Shows the panels that are docked, one beneath the other, and takes their room from `ui`.
pub fn show_docked(ui: &mut Ui, panels: &mut [Panel], show: &mut dyn FnMut(usize, &mut Ui)) {
    let window = ui.available_rect_before_wrap();
    for panel in &mut *panels {
        panel.is_drawn = false;
    }
    for side in [Place::Left, Place::Right] {
        let here: Vec<usize> = (0..panels.len())
            .filter(|&index| {
                let panel = &panels[index];
                panel.is_open && !panel.is_drawn && panel.place == side
            })
            .collect();
        for &index in &here {
            panels[index].is_drawn = true;
        }
        if here.is_empty() {
            continue;
        }
        let column = match side {
            Place::Left => egui::Panel::left("left"),
            _ => egui::Panel::right("right"),
        };
        column
            .resizable(true)
            .default_size(WIDTH)
            .min_size(200.0)
            .show(ui, |ui| {
                let last = here.len() - 1;
                for (position, index) in here.into_iter().enumerate() {
                    panels[index].header(ui, window);
                    let height = match position {
                        _ if position == last => ui.available_height(),
                        _ => ui.available_height() * 0.65,
                    };
                    egui::ScrollArea::vertical()
                        .id_salt(index)
                        .max_height(height)
                        .auto_shrink([false, position != last])
                        .show(ui, |ui| show(index, ui));
                    if position != last {
                        ui.separator();
                    }
                }
            });
    }
}

/// Shows the panels that float. Call after the map is drawn. `window` is all of it.
pub fn show_floating(
    context: &egui::Context,
    window: Rect,
    panels: &mut [Panel],
    show: &mut dyn FnMut(usize, &mut Ui),
) {
    for (index, panel) in panels.iter_mut().enumerate() {
        let is_next = panel.is_open && !panel.is_drawn;
        let (true, Place::Floating(corner)) = (is_next, panel.place) else {
            continue;
        };
        // The part that can be held stays within reach when the window gets smaller.
        let within = Rect::from_min_max(window.min, window.max - vec2(80.0, 30.0));
        let corner = if within.is_positive() {
            within.clamp(corner)
        } else {
            window.min
        };
        egui::Window::new(panel.name)
            .id(Id::unique(("floating", panel.name)))
            .title_bar(false)
            .movable(false)
            .constrain(false)
            .current_pos(corner)
            .default_width(WIDTH)
            .default_height(320.0)
            .show(context, |ui| {
                panel.header(ui, window);
                egui::ScrollArea::vertical().show(ui, |ui| show(index, ui));
            });
    }
}

/// Gives a widget whose text says too little a name for screen readers, and for tests.
pub fn name(response: &egui::Response, name: &str) {
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), name));
}

#[cfg(test)]
mod tests {
    use eframe::egui::pos2;

    use super::*;

    #[test]
    fn a_panel_docks_only_when_it_is_dropped_at_a_side() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 600.0));
        let place = |x: f32| near_side(window, pos2(x, 300.0)).map(|(_, place)| place);
        assert_eq!(place(10.0), Some(Place::Left));
        assert_eq!(place(500.0), None);
        assert_eq!(place(995.0), Some(Place::Right));
    }
}
