use eframe::egui::{
    self, Align, Color32, CursorIcon, Id, Layout, Pos2, Rect, RichText, Sense, Ui, Vec2, vec2,
};

/// Where a panel is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    Left,
    Right,
    /// Below the map, between the panels on both sides.
    Bottom,
    /// On top of the map, with its top left corner here.
    Floating(Pos2),
}

/// A panel dropped this close to the side of the window docks there.
const DOCKS_WITHIN: f32 = 60.0;

const WIDTH: f32 = 280.0;

/// Of those below the map.
const HEIGHT: f32 = 220.0;

/// A panel at a side is at least this high. When there is no room for all, the side scrolls.
const LOWEST: f32 = 130.0;

/// The room for the buttons at the end of a title.
const BUTTONS_WIDTH: f32 = 56.0;

pub struct Panel {
    name: &'static str,
    pub place: Place,
    pub is_open: bool,
    can_close: bool,
    /// A menu in its menu, by its title, and what it offers. Not shown when that is nothing.
    pub submenu: (&'static str, Vec<String>),
    /// What the user has just chosen from it, by its place.
    pub chosen: Option<usize>,
    /// What it shows is as large as the panel, so that nothing has to scroll.
    fills: bool,
    /// Drawn in this frame. One that moves is drawn in its new place from the next frame on, never twice in one.
    is_drawn: bool,
    /// From the corner of the panel to the pointer that moves it.
    held: Option<Vec2>,
}

impl Panel {
    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn new(name: &'static str) -> Self {
        Panel {
            name,
            place: Place::Left,
            is_open: true,
            can_close: false,
            submenu: ("", Vec::new()),
            chosen: None,
            fills: false,
            is_drawn: false,
            held: None,
        }
    }

    pub fn with_submenu(name: &'static str, title: &'static str) -> Self {
        Panel {
            submenu: (title, Vec::new()),
            ..Panel::new(name)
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

    /// One that opens below the map, and can be closed again.
    pub fn for_chart(name: &'static str) -> Self {
        Panel {
            place: Place::Bottom,
            fills: true,
            ..Panel::closed(name)
        }
    }

    /// The size when it floats.
    fn size(&self) -> Vec2 {
        match self.fills {
            true => vec2(520.0, 280.0),
            false => vec2(WIDTH, 320.0),
        }
    }

    /// Its title, and what it shows in the rest of the room. `height` is for both.
    fn show(
        &mut self,
        ui: &mut Ui,
        window: Rect,
        (height, shrinks): (f32, bool),
        show: &mut dyn FnMut(&mut Ui),
    ) {
        let top = ui.cursor().top();
        self.header(ui, window);
        let height = height - (ui.cursor().top() - top);
        if self.fills {
            let size = vec2(ui.available_width(), height.max(60.0));
            ui.allocate_ui(size, |ui| {
                ui.set_max_height(size.y);
                show(ui);
            });
        } else {
            egui::ScrollArea::vertical()
                .id_salt(self.name)
                .max_height(height)
                .auto_shrink([false, shrinks])
                .show(ui, show);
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
            let has_more = !self.submenu.1.is_empty();
            let menu = ui.menu_button("...", |ui| {
                if has_more {
                    let (title, choices) = &self.submenu;
                    ui.menu_button(*title, |ui| {
                        for (index, choice) in choices.iter().enumerate() {
                            if ui.button(choice).clicked() {
                                self.chosen = Some(index);
                                ui.close();
                            }
                        }
                    });
                    ui.separator();
                }
                let floating = Place::Floating(window.min + vec2(320.0, 60.0));
                for (text, place) in [
                    ("Dock on the left", Place::Left),
                    ("Dock on the right", Place::Right),
                    ("Dock at the bottom", Place::Bottom),
                    ("Float", floating),
                ] {
                    if ui.button(text).clicked() {
                        self.place = place;
                        ui.ctx().request_repaint();
                        ui.close();
                    }
                }
            });
            let about = match has_more {
                true => format!("More for the panel {}", self.name),
                false => format!("Move the panel {}", self.name),
            };
            name(&menu.response, &about);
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
    } else if pointer.y > window.bottom() - DOCKS_WITHIN {
        let strip = window.with_min_y(window.bottom() - DOCKS_WITHIN);
        Some((strip, Place::Bottom))
    } else {
        None
    }
}

/// Shows the panels that are docked, and takes their room from `ui`: one beneath the other at the sides, and one beside the
/// other at the bottom.
pub fn show_docked(ui: &mut Ui, panels: &mut [Panel], show: &mut dyn FnMut(usize, &mut Ui)) {
    let window = ui.available_rect_before_wrap();
    for panel in &mut *panels {
        panel.is_drawn = false;
    }
    for side in [Place::Left, Place::Right, Place::Bottom] {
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
        if side == Place::Bottom {
            egui::Panel::bottom("bottom")
                .resizable(true)
                .default_size(HEIGHT)
                .min_size(120.0)
                .show(ui, |ui| {
                    let height = ui.available_height();
                    // Otherwise it would become as low as what it shows at first.
                    ui.set_min_height(height);
                    ui.columns(here.len(), |columns| {
                        for (ui, index) in columns.iter_mut().zip(here) {
                            let room = (height, false);
                            panels[index].show(ui, window, room, &mut |ui| show(index, ui));
                        }
                    });
                });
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
                let least = LOWEST * here.len() as f32;
                let whole = ui.available_height().max(least);
                let column = egui::ScrollArea::vertical().id_salt("column");
                column.auto_shrink([false, false]).show(ui, |ui| {
                    let bottom = ui.cursor().top() + whole;
                    for (position, index) in here.into_iter().enumerate() {
                        let left = bottom - ui.cursor().top();
                        // Those below always have some room.
                        let others = LOWEST * (last - position) as f32;
                        let height = match position {
                            _ if position == last => left,
                            _ => (left * 0.65).min(left - others),
                        };
                        let room = (height.max(LOWEST - 12.0), position != last);
                        panels[index].show(ui, window, room, &mut |ui| show(index, ui));
                        if position != last {
                            ui.separator();
                        }
                    }
                });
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
            .default_size(panel.size())
            .show(context, |ui| {
                let room = (ui.available_height(), true);
                panel.show(ui, window, room, &mut |ui| show(index, ui));
            });
    }
}

/// Gives a widget whose text says too little a name for screen readers, and for tests.
pub fn name(response: &egui::Response, name: &str) {
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), name));
}

/// The same for a field with a text to type.
pub fn name_field(response: &egui::Response, name: &str, text: &str) {
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::text_edit(response.enabled(), text, text, "");
        info.label = Some(name.to_owned());
        info
    });
}

#[cfg(test)]
mod tests {
    use eframe::egui::pos2;

    use super::*;

    #[test]
    fn a_panel_docks_only_when_it_is_dropped_at_a_side() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 600.0));
        let place = |x: f32, y: f32| near_side(window, pos2(x, y)).map(|(_, place)| place);
        assert_eq!(place(10.0, 300.0), Some(Place::Left));
        assert_eq!(place(500.0, 300.0), None);
        assert_eq!(place(995.0, 300.0), Some(Place::Right));
        assert_eq!(place(500.0, 590.0), Some(Place::Bottom));
        // A side reaches down to the corner.
        assert_eq!(place(10.0, 590.0), Some(Place::Left));
    }
}
