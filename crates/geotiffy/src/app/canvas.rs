//! The map itself, with what lies on top of it.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eframe::egui::{self, Id, Key, KeyboardShortcut, Modifiers, Rect, RichText, Ui, vec2};
use geotiffy_core::{Area, FINEST_LEVEL, LayerData, LayerId};

use super::about::About;
use super::measuring::{Kind, Measuring};
use super::tiles::{Division, Seen};
use super::view::View;
use super::{ANALYSE, App, EDIT, EXPORT, Leaving, background, measuring};

/// Without a raster, all vector layers together are so many pixels of level 0 along their longer side: a few tiles.
const VECTOR_UNITS: f64 = 2048.0;

impl App {
    pub(super) fn show_map(&mut self, ui: &mut Ui, frame: Option<&eframe::Frame>) {
        let window = ui.max_rect();
        self.canvas = window;
        let context = ui.ctx().clone();
        let map = ui.interact(window, Id::unique("map"), egui::Sense::click_and_drag());
        map.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Map"));
        if map.clicked() || map.dragged() {
            // Ends typing elsewhere, so that the keys move the map again.
            context.memory_mut(|memory| {
                if let Some(focused) = memory.focused() {
                    memory.surrender_focus(focused);
                }
            });
        }
        background::draw(ui.painter(), window, ui.visuals().dark_mode);
        self.pointer = None;

        if self.view.is_none() {
            self.view = (self.everything()).map(|area| View::of(&area, window.size()));
        }
        let has_raster = |app: &Self| {
            let mut layers = app.map.layers().iter();
            layers.any(|layer| app.position(layer.id()).is_some())
        };
        if self.division_is_of_vectors && has_raster(self) {
            self.lay_tiles_anew();
        }
        if self.division.is_none() {
            self.division_is_of_vectors = false;
            // Tiles that begin where the lowest layer does show its pixels, and its overviews, as they are.
            let mut layers = self.map.layers().iter().rev();
            let lowest = layers.find_map(|layer| self.position(layer.id()));
            self.division = lowest.map(|position| Division {
                corner: (position.extent.west, position.extent.north),
                unit: position.pixel_size,
            });
            // Without a raster there are no pixels to follow: all vector layers together take a few tiles of level 0.
            if let (None, Some(all)) = (self.division, self.everything_of_vectors()) {
                self.division = Some(Division {
                    corner: (all.west, all.north),
                    unit: all.width().max(all.height()) / VECTOR_UNITS,
                });
                self.division_is_of_vectors = true;
            }
        }
        // Also when the last layer has gone, and the view with it.
        self.check_comparing();
        if let Some(mut view) = self.view {
            let is_held = self.hold_line(ui, &map, window);
            self.follow_input(ui, &map, window, &mut view, is_held);
            self.view = Some(view);
            let now = context.input(|input| input.time);
            if let Some(left) = self.history.follow(view, now) {
                context.request_repaint_after(Duration::from_secs_f64(left));
            }
            let painter = ui.painter().with_clip_rect(window);
            self.draw_layers(&painter, window, view);
            self.use_tools(ui, &map, window, view);
            self.use_comparing(ui, window);
        } else {
            self.reader.want(Vec::new());
            self.basemaps.want(&[], &context);
        }
        let is_opening = self.opening.is_some()
            || self.opening_vector.is_some()
            || !self.waiting.is_empty()
            || !self.project_layers.is_empty()
            || self.loading_project.is_some();
        if self.map.layers().is_empty() && !is_opening {
            let chosen = show_hint(&context, window, &self.recent);
            self.waiting.extend(chosen);
        }
        self.show_tools(&context, window, frame);
        let credits = self.show_credits(&context, window);
        let above = window.with_max_y(window.bottom() - credits);
        self.show_messages(&context, above);
        if context.input(|input| !input.raw.hovered_files.is_empty()) {
            let stroke = egui::Stroke::new(4.0, ui.visuals().selection.stroke.color);
            let painter = context.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                Id::unique("drop here"),
            ));
            painter.rect_stroke(window, 0.0, stroke, egui::StrokeKind::Inside);
        }
    }

    /// Clicks on the map measure when a tool for that is chosen, and ask for the values there when none is.
    fn use_tools(&mut self, ui: &Ui, map: &egui::Response, window: Rect, view: View) {
        let context = ui.ctx();
        let has_keys = self.map_has_keys(context);
        let painter = ui.painter().with_clip_rect(window);
        self.pointer = map.hover_pos().map(|pointer| view.to_map(window, pointer));
        let drawn = match self.analysing.is_drawing() {
            true => Some(self.analysing.drawing()),
            false => {
                let drawings = [
                    (EXPORT, &mut self.exporting.making.drawing),
                    (ANALYSE, &mut self.analysing.computing.making.drawing),
                    (EDIT, &mut self.editing.drawing),
                ];
                let is_going_on = |drawing: &Option<Measuring>| {
                    (drawing.as_ref()).is_some_and(|drawing| !drawing.is_finished())
                };
                (drawings.into_iter())
                    .find(|(panel, drawing)| self.panels_open[*panel] && is_going_on(drawing))
                    .map(|(_, drawing)| drawing)
            }
        };
        if let Some(drawn) = drawn
            && let Some(drawing) = drawn
        {
            if map.hovered() {
                context.set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            if !drawing.follow_input(ui, map, window, view, has_keys) {
                *drawn = None;
            }
            if context.input(|input| !input.events.is_empty()) {
                // The panel was drawn before this.
                context.request_repaint();
            }
        } else if let Some(brush) = self.brush() {
            self.paint(ui, map, window, view, &brush);
            if !map.dragged() {
                self.use_escape(context, has_keys);
            }
        } else if let Some(measuring) = &mut self.measuring {
            if map.hovered() {
                context.set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            if !measuring.follow_input(ui, map, window, view, has_keys) {
                self.measuring = None;
            }
        } else if map.clicked()
            && let Some(pointer) = map.interact_pointer_pos()
        {
            self.identify(view.to_map(window, pointer), view, context);
        } else {
            self.use_escape(context, has_keys);
        }
        if let Some(identified) = &self.identified {
            identified.draw(&painter, window, view);
        }
        let ruler = self.ruler.as_ref().map(|(_, ruler)| ruler);
        self.measured = (self.measuring.as_ref().zip(ruler))
            .map(|(measuring, ruler)| measuring.measured(ruler, self.pointer));
        for (drawing, is_open) in [
            (
                self.exporting.making.drawing.as_ref(),
                self.panels_open[EXPORT],
            ),
            (self.analysing.area(), self.panels_open[ANALYSE]),
            (self.editing.drawing.as_ref(), self.panels_open[EDIT]),
            (self.analysing.drawn(), self.is_analysing()),
        ] {
            if let (Some(drawing), Some(ruler), true) = (drawing, ruler, is_open) {
                let measured = drawing.measured(ruler, self.pointer);
                let text = measuring::text(drawing.kind, &measured);
                drawing.draw(&painter, window, view, self.pointer, &text);
            }
        }
        if let Some(place) = self.analysing.marked {
            let at = view.to_window(window, place);
            let colour = ui.visuals().selection.stroke.color;
            painter.circle(
                at,
                6.0,
                colour,
                egui::Stroke::new(2.0, egui::Color32::WHITE),
            );
            painter.circle_stroke(at, 7.5, egui::Stroke::new(1.0, egui::Color32::BLACK));
        }
        if let (Some(measuring), Some(measured)) = (&self.measuring, &self.measured) {
            let text = super::measuring::text(measuring.kind, measured);
            measuring.draw(&painter, window, view, self.pointer, &text);
            if context.input(|input| input.pointer.is_moving() || input.pointer.any_released()) {
                // The panel with the results was drawn before this.
                context.request_repaint();
            }
        }
    }

    /// Takes away the clicked values first, and then the line between two layers.
    fn use_escape(&mut self, context: &egui::Context, has_keys: bool) {
        if has_keys
            && context.input(|input| input.key_pressed(Key::Escape))
            && self.identified.take().is_none()
        {
            self.end_comparing();
        }
    }

    /// Draws the layers from the bottom up, and asks for what is missing of them.
    fn draw_layers(&mut self, painter: &egui::Painter, window: Rect, view: View) {
        let crs = self.shown_crs().cloned();
        let mut seen = Vec::new();
        let mut under = Vec::new();
        let mut basemaps = Vec::new();
        let layers = self.map.layers().iter().rev();
        for layer in layers.filter(|layer| layer.is_visible && layer.opacity > 0.0) {
            let (id, opacity) = (layer.id(), layer.opacity);
            if let LayerData::Basemap(basemap) = &layer.data {
                let (service, place) = (&basemap.service, (window, view));
                let shape = (self.basemaps).draw(id, service, opacity, crs.as_ref(), place);
                basemaps.extend(shape.is_some().then_some(id));
                under.extend(shape);
            } else if let Some(shown) = self.shown.get(&id)
                && let Ok(position) = &shown.position
            {
                seen.push(Seen {
                    layer: id,
                    extent: position.extent,
                    opacity,
                    version: shown.version,
                    under: std::mem::take(&mut under),
                    part: (self.comparing.as_ref()).and_then(|it| it.part(id, window)),
                });
            } else if let (LayerData::Vector(vector), Some(extent), Some(shown)) =
                (&layer.data, self.vector_extent(id), self.vectors.get(&id))
            {
                // Half a line, or half a point, lies beyond the extent. A tile has pixels no larger than two of the window.
                let beyond = f64::from(vector.style.width.max(vector.style.size)) + 4.0;
                let beyond = beyond * view.scale;
                seen.push(Seen {
                    layer: id,
                    extent: Area {
                        west: extent.west - beyond,
                        south: extent.south - beyond,
                        east: extent.east + beyond,
                        north: extent.north + beyond,
                    },
                    opacity,
                    version: shown.version,
                    under: std::mem::take(&mut under),
                    part: None,
                });
            }
        }
        // Without a division no layer has a place, so there is none to draw.
        let wanted = match self.division {
            Some(division) => self.tiles.draw(painter, window, view, division, &seen),
            None => Vec::new(),
        };
        painter.extend(under);
        self.reader.want(wanted);
        self.basemaps.want(&basemaps, painter.ctx());
    }

    /// Whether clicks or drags on the map draw on it now.
    pub(super) fn is_drawing_on_map(&self) -> bool {
        let drawings = [
            (EXPORT, &self.exporting.making.drawing),
            (ANALYSE, &self.analysing.computing.making.drawing),
            (EDIT, &self.editing.drawing),
        ];
        self.measuring.is_some()
            || self.brush().is_some()
            || self.analysing.is_drawing()
            || drawings.iter().any(|(panel, drawing)| {
                let is_going_on = drawing.as_ref().is_some_and(|it| !it.is_finished());
                self.panels_open[*panel] && is_going_on
            })
    }

    /// With `is_held`, dragging moves something on the map, and not the map.
    fn follow_input(
        &self,
        ui: &Ui,
        map: &egui::Response,
        window: Rect,
        view: &mut View,
        is_held: bool,
    ) {
        let Some(scales) = self.scales(window) else {
            return;
        };
        // The left button paints while the brush is chosen.
        let is_painting = map.dragged_by(egui::PointerButton::Primary) && self.brush().is_some();
        if map.dragged() && !is_painting && !is_held {
            view.drag(map.drag_delta());
        }
        if let Some(pointer) = map.hover_pos() {
            let (scroll, pinch) =
                ui.input(|input| (input.smooth_scroll_delta().y, input.zoom_delta()));
            let factor = f64::from(pinch) * (f64::from(scroll) / 130.0).exp();
            if factor != 1.0 {
                view.zoom(window, pointer, factor, scales);
            }
        }
        if ui.memory(|memory| memory.focused().is_some()) {
            return;
        }
        let pressed = |key: Key| ui.input(|input| input.key_pressed(key));
        let step = window.width().min(window.height()) / 4.0;
        for (key, by) in [
            (Key::ArrowLeft, vec2(step, 0.0)),
            (Key::ArrowRight, vec2(-step, 0.0)),
            (Key::ArrowUp, vec2(0.0, step)),
            (Key::ArrowDown, vec2(0.0, -step)),
        ] {
            if pressed(key) {
                view.drag(by);
            }
        }
        if pressed(Key::Plus) || pressed(Key::Equals) {
            view.zoom(window, window.center(), 2.0, scales);
        }
        if pressed(Key::Minus) {
            view.zoom(window, window.center(), 0.5, scales);
        }
        if pressed(Key::Home)
            && let Some(all) = self.everything()
        {
            *view = View::of(&all, window.size());
        }
    }

    /// How far the map can be zoomed in and out: the least and the most of the map in a point of the window.
    pub(super) fn scales(&self, window: Rect) -> Option<(f64, f64)> {
        let all = self.everything()?;
        let smallest = (self.map.layers().iter())
            .filter_map(|layer| self.position(layer.id()))
            .map(|position| position.pixel_size)
            .fold(f64::INFINITY, f64::min);
        // Vector layers have no pixels. Their tiles go 20 levels below the one that shows all of them, which is a few
        // millimetres of a country, and a small layer beside a far one can still be seen large.
        let finest = (self.everything_of_vectors()).map_or(f64::INFINITY, |all| {
            all.width().max(all.height()) / VECTOR_UNITS / f64::from(1 << 20) * 200.0
        });
        let smallest = smallest.min(finest);
        // From a pixel that is 200 points wide, to all layers together in 20 points.
        let mut largest = all.width().max(all.height()) / 20.0;
        let mut smallest = smallest / 200.0;
        if let Some(world) = self.world() {
            let side = world.width().max(world.height());
            // Until everything that the coordinate system is made for is seen.
            largest = largest.max(side / f64::from(window.width().min(window.height()).max(1.0)));
            // Without a raster, as far as the finest tiles that a service can have.
            smallest = smallest.min(side / 256.0 / f64::from(1 << FINEST_LEVEL));
        }
        Some((smallest, largest.max(smallest)))
    }

    /// One pixel of the layer for each pixel of the screen.
    pub(super) fn show_actual_size(&mut self, layer: LayerId, context: &egui::Context) {
        let (Some(position), Some(view)) = (self.position(layer), &mut self.view) else {
            return;
        };
        let extent = position.extent;
        let (x, y) = view.centre;
        let is_inside =
            (extent.west..=extent.east).contains(&x) && (extent.south..=extent.north).contains(&y);
        if !is_inside {
            view.centre = extent.centre();
        }
        view.scale = position.pixel_size * f64::from(context.pixels_per_point());
    }

    fn show_tools(&mut self, context: &egui::Context, window: Rect, frame: Option<&eframe::Frame>) {
        let tools = egui::Area::new(Id::unique("tools"))
            .fixed_pos(window.min + vec2(8.0, 8.0))
            .constrain(false)
            .show(context, |ui| {
                // Goes on in another row when the window is narrow.
                ui.set_max_width((window.width() - 32.0).max(80.0));
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| self.show_buttons(ui, frame))
                });
                if self.comparing.is_some() {
                    egui::Frame::popup(ui.style()).show(ui, |ui| self.show_comparing(ui));
                }
            });
        if let Some(comparing) = &mut self.comparing {
            comparing.covered = tools.response.rect.bottom() - window.top();
        }
    }

    fn show_file_menu(&mut self, ui: &mut Ui, frame: Option<&eframe::Frame>) {
        let context = ui.ctx().clone();
        let has_layers = !self.map.layers().is_empty();
        let item = |ui: &mut Ui, text: &str, is_possible: bool, hint: &str| {
            let clicked = (ui.add_enabled(is_possible, egui::Button::new(text)))
                .on_hover_text(hint)
                .clicked();
            if clicked {
                ui.close();
            }
            clicked
        };
        let keys = shortcut(&context, Modifiers::COMMAND, Key::O);
        let hint = format!("Add files as layers, or open a project in place of the map ({keys})");
        if item(ui, "Open", self.asking.is_none(), &hint) {
            self.ask_for_files(&context, frame);
        }
        let recent = self.recent.clone();
        ui.add_enabled_ui(!recent.is_empty(), |ui| {
            ui.menu_button("Recent", |ui| {
                if let Some(file) = show_recent(ui, &recent) {
                    self.waiting.push_back(file);
                    ui.close();
                }
            });
        });
        let can_save = has_layers && self.saving_project.is_none() && !self.is_opening_project();
        let hint = match &self.project {
            Some(current) => format!("Save the map as {}", current.file.display()),
            None => {
                "Save the layers, their order and styles, and the view, as a file to open again"
                    .into()
            }
        };
        if item(ui, "Save project", can_save, &hint) {
            self.save_project(false, None, &context, frame);
        }
        if item(
            ui,
            "Save project as",
            can_save,
            "Save the map as a new project",
        ) {
            self.save_project(true, None, &context, frame);
        }
        let can_empty = has_layers || self.project.is_some();
        if item(ui, "New", can_empty, "Empty the map, to start again") {
            self.leave(Leaving::New, &context);
        }
        ui.separator();
        let can_save = self.view.is_some() && self.saving.is_none();
        if item(
            ui,
            "Save picture",
            can_save,
            "Save what the map shows as a PNG file",
        ) {
            self.save_picture(&context, frame);
        }
        ui.separator();
        let hint = "Which version this is, and the licences of everything inside";
        if item(ui, "About Geotiffy", true, hint) {
            self.about = Some(About::new(&context));
        }
    }

    fn show_buttons(&mut self, ui: &mut Ui, frame: Option<&eframe::Frame>) {
        let context = ui.ctx().clone();
        let button = |ui: &mut Ui, text: &str, is_possible: bool, hint: &str| {
            ui.add_enabled(is_possible, egui::Button::new(text))
                .on_hover_text(hint)
                .clicked()
        };
        ui.menu_button("File", |ui| self.show_file_menu(ui, frame));
        ui.separator();
        let all = self.everything();
        let hint = "Show every layer whole (Home)";
        if button(ui, "Zoom to all", all.is_some(), hint)
            && let Some(all) = all
        {
            self.view = Some(View::of(&all, self.canvas.size()));
        }
        let top = (self.map.layers().iter())
            .find(|layer| layer.is_visible && self.position(layer.id()).is_some())
            .map(|layer| layer.id());
        let hint = "One pixel of the top layer for each pixel of the screen";
        if button(ui, "Actual size", top.is_some(), hint)
            && let Some(top) = top
        {
            self.show_actual_size(top, &context);
        }
        ui.separator();
        let can_go_back = self.history.can_go_back();
        if button(ui, "Back", can_go_back, "The view before this one")
            && let Some(view) = &mut self.view
        {
            self.history.back(view);
        }
        let can_go_forward = self.history.can_go_forward();
        if button(ui, "Forward", can_go_forward, "The view after this one")
            && let Some(view) = &mut self.view
        {
            self.history.forward(view);
        }
        ui.separator();
        for (text, kind, hint) in [
            (
                "Measure length",
                Kind::Length,
                "Click along a line on the map",
            ),
            (
                "Measure area",
                Kind::Area,
                "Click around an area on the map",
            ),
        ] {
            let is_chosen = (self.measuring.as_ref()).is_some_and(|it| it.kind == kind);
            let button = egui::Button::new(text).selected(is_chosen);
            let button = ui
                .add_enabled(self.view.is_some(), button)
                .on_hover_text(hint);
            if button.clicked() {
                self.measuring = (!is_chosen).then(|| Measuring::new(kind));
                self.stop_drawing_but(None);
            }
        }
        let is_writing = |saving: &super::Saving| saving.is_writing.load(Ordering::Relaxed);
        if self.moving.is_some()
            || self.saving.as_ref().is_some_and(is_writing)
            || self.exporting.making.writing.is_some()
            || self.analysing.computing.making.writing.is_some()
            || self.editing.is_saving()
            || self.saving_project.is_some()
            || self.loading_project.is_some()
        {
            ui.spinner();
        }
    }

    fn show_messages(&mut self, context: &egui::Context, window: Rect) {
        if self.messages.is_empty() {
            return;
        }
        egui::Area::new(Id::unique("messages"))
            .fixed_pos(window.left_bottom() + vec2(8.0, -8.0))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .order(egui::Order::Foreground)
            .show(context, |ui| {
                ui.set_max_width((window.width() - 40.0).clamp(100.0, 560.0));
                let mut closed = None;
                if self.messages.len() > 1 && ui.button("Close all messages").clicked() {
                    return self.messages.clear();
                }
                egui::ScrollArea::vertical()
                    .max_height((window.height() * 0.4).max(60.0))
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for (index, message) in self.messages.iter().enumerate() {
                            egui::Frame::popup(ui.style()).show(ui, |ui| {
                                ui.horizontal_top(|ui| {
                                    if ui.small_button("Close").clicked() {
                                        closed = Some(index);
                                    }
                                    ui.add(egui::Label::new(message).wrap());
                                });
                            });
                        }
                    });
                if let Some(index) = closed {
                    self.messages.remove(index);
                }
            });
    }
}

/// What to do on an empty map, and the files opened last, to open one of them again. Returns the one chosen.
fn show_hint(context: &egui::Context, window: Rect, recent: &[PathBuf]) -> Option<PathBuf> {
    egui::Area::new(Id::unique("hint"))
        .fixed_pos(window.center())
        .pivot(egui::Align2::CENTER_CENTER)
        .interactable(!recent.is_empty())
        .show(context, |ui| {
            let text =
                RichText::new("Drop rasters, vector files or a project here, or choose File, Open")
                    .size(16.0);
            egui::Frame::popup(ui.style())
                .inner_margin(16.0)
                .show(ui, |ui| {
                    ui.add(egui::Label::new(text).extend());
                    if recent.is_empty() {
                        return None;
                    }
                    ui.add_space(12.0);
                    ui.weak("Opened last:");
                    show_recent(ui, recent)
                })
                .inner
        })
        .inner
}

/// The files and projects opened last. Returns the one chosen.
fn show_recent(ui: &mut Ui, recent: &[PathBuf]) -> Option<PathBuf> {
    let mut chosen = None;
    for file in recent {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let button = egui::Button::new(name.as_ref()).frame(false);
        if ui
            .add(button)
            .on_hover_text(file.display().to_string())
            .clicked()
        {
            chosen = Some(file.clone());
        }
    }
    chosen
}

/// Keys as the system names them: Ctrl+O on Windows and Linux, and with the symbol of the Command key on macOS.
pub(super) fn shortcut(context: &egui::Context, modifiers: Modifiers, key: Key) -> String {
    context.format_shortcut(&KeyboardShortcut::new(modifiers, key))
}

#[cfg(test)]
mod tests {
    use eframe::egui::os::OperatingSystem;

    use super::*;

    #[test]
    fn shortcuts_name_the_keys_of_each_system() {
        let context = egui::Context::default();
        context.set_os(OperatingSystem::Windows);
        assert_eq!(shortcut(&context, Modifiers::COMMAND, Key::O), "Ctrl+O");
        context.set_os(OperatingSystem::Mac);
        let mac = shortcut(&context, Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        assert!(!mac.contains("Ctrl"), "{mac}");
        assert!(mac.contains('⌘') || mac.contains("Cmd"), "{mac}");
    }
}
