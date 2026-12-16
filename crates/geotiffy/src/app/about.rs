//! "About Geotiffy" in the menu "File": which version this is, and the licences of everything inside.

use eframe::egui::{self, Id, TextureHandle, vec2};
use geotiffy_core::LICENCES;

use super::{App, icon};

/// Where the program comes from.
const HOME: &str = env!("CARGO_PKG_REPOSITORY");

pub struct About {
    icon: TextureHandle,
    /// The lines of the licences, once the user asks for them. They are thousands, so only those in sight are laid out.
    licences: Option<Vec<&'static str>>,
}

impl About {
    pub fn new(context: &egui::Context) -> Self {
        let icon = icon();
        let size = [icon.width as usize, icon.height as usize];
        let picture = egui::ColorImage::from_rgba_unmultiplied(size, &icon.rgba);
        About {
            icon: context.load_texture("icon", picture, egui::TextureOptions::LINEAR),
            licences: None,
        }
    }
}

impl App {
    pub(super) fn show_about(&mut self, context: &egui::Context) {
        let Some(about) = &mut self.about else {
            return;
        };
        let modal = egui::Modal::new(Id::unique("about")).show(context, |ui| {
            let room = context.content_rect().size();
            let width = if about.licences.is_some() { 760.0 } else { 340.0 };
            ui.set_width((room.x - 60.0).min(width));
            ui.horizontal(|ui| {
                ui.add(egui::Image::new(&about.icon).fit_to_exact_size(vec2(64.0, 64.0)));
                ui.vertical(|ui| {
                    ui.heading(format!("Geotiffy {}", env!("CARGO_PKG_VERSION")));
                    ui.label(format!(
                        "With GDAL {} and PROJ {}",
                        geotiffy_core::engine_version(),
                        geotiffy_core::proj_version()
                    ));
                    ui.hyperlink(HOME);
                });
            });
            ui.add_space(8.0);
            if let Some(lines) = &about.licences {
                let height = ui.text_style_height(&egui::TextStyle::Monospace);
                // Its full height at once. Otherwise it grows from frame to frame, and the buttons below it move.
                let tall = (room.y - 220.0).max(80.0);
                egui::ScrollArea::both()
                    .auto_shrink(false)
                    .min_scrolled_height(tall)
                    .max_height(tall)
                    .show_rows(ui, height, lines.len(), |ui, seen| {
                        for line in &lines[seen] {
                            ui.add(egui::Label::new(egui::RichText::new(*line).monospace()).extend());
                        }
                    });
            } else {
                ui.label("Free software under the MIT licence or the Apache License 2.0. It contains the work of many others.");
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if about.licences.is_none() && ui.button("Licences").clicked() {
                    about.licences = Some(LICENCES.lines().collect());
                }
                if ui.button("Close").clicked() {
                    ui.close();
                }
            });
        });
        if modal.should_close() {
            self.about = None;
        }
    }
}
