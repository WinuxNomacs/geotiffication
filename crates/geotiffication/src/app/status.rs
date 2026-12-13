//! The bar below the map: where the pointer is, how large the map is shown, and in which coordinate system.

use eframe::egui::{self, Align, Layout, Ui};
use geotiffication_core::{Crs, Ruler};

use super::layers::Action;
use super::panels::name;
use super::view::View;

pub const HEIGHT: f32 = 24.0;

/// Screens differ. This is what map programs agree on: 96 points to an inch.
const POINTS_PER_METRE: f64 = 96.0 / 0.0254;

pub struct Status<'a> {
    /// The place under the pointer.
    pub pointer: Option<(f64, f64)>,
    pub view: Option<View>,
    pub crs: Option<&'a Crs>,
    pub ruler: Option<&'a Ruler>,
    pub scale: Option<f64>,
}

impl Status<'_> {
    pub fn show(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let Some(view) = self.view else {
            return;
        };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let crs = self.crs.map_or("no coordinate system", |crs| &crs.name);
            let button = ui
                .add(egui::Button::new(crs).small().truncate())
                .on_hover_text("The coordinate system of the map. Click to choose another.");
            name(&button, "Coordinate system of the map");
            if button.clicked() {
                actions.push(Action::ChooseCrs);
            }
            if let Some(scale) = self.scale {
                ui.separator();
                ui.label(format!("1:{}", three_digits(scale)))
                    .on_hover_text(
                        "In the middle of the map, on a screen with 96 pixels to an inch",
                    );
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let Some(place) = self.pointer else {
                    return;
                };
                let degrees = self.ruler.and_then(|ruler| ruler.longitude_latitude(place));
                // A map in degrees shows the same numbers twice.
                if degrees != Some(place) {
                    ui.label(place_text(place, view.scale));
                }
                if let Some(degrees) = degrees {
                    if degrees != place {
                        ui.separator();
                    }
                    ui.label(degrees_text(degrees));
                }
            });
        });
    }
}

/// How many times smaller the map is than the earth, in the middle of the view.
pub fn scale(ruler: &Ruler, view: View) -> Option<f64> {
    const HALF: f64 = 50.0;
    let (x, y) = view.centre;
    let ends = [(x - HALF * view.scale, y), (x + HALF * view.scale, y)];
    let length = ruler.length(&ends).filter(|length| length.in_metres)?;
    (length.value > 0.0).then(|| length.value / (2.0 * HALF) * POINTS_PER_METRE)
}

/// With as many decimals as a point of the window can tell apart.
pub fn place_text((x, y): (f64, f64), scale: f64) -> String {
    let decimals = (-scale.log10()).ceil().clamp(0.0, 9.0) as usize;
    format!("{x:.decimals$}, {y:.decimals$}")
}

pub fn degrees_text((longitude, latitude): (f64, f64)) -> String {
    let east = if longitude < 0.0 { "W" } else { "E" };
    let north = if latitude < 0.0 { "S" } else { "N" };
    format!(
        "{:.6}° {north}, {:.6}° {east}",
        latitude.abs(),
        longitude.abs()
    )
}

fn three_digits(value: f64) -> String {
    let step = 10_f64.powf(value.log10().floor() - 2.0).max(1.0);
    format!("{:.0}", (value / step).round() * step)
}

/// Without the digits that only come from calculating with binary numbers.
pub fn number_text(value: f64) -> String {
    let rounded: f64 = format!("{value:.11e}").parse().unwrap_or(value);
    geotiffication_core::Number::Real(rounded).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_have_the_decimals_that_the_map_can_show() {
        assert_eq!(place_text((500_123.456, -10.04), 10.0), "500123, -10");
        assert_eq!(place_text((500_123.456, -10.04), 0.3), "500123.5, -10.0");
        assert_eq!(degrees_text((-3.5, 45.25)), "45.250000° N, 3.500000° W");
    }

    #[test]
    fn the_scale_is_that_on_the_ground_in_any_projection() {
        // 45 degrees north, where Mercator's projection stretches by 1.41.
        for (epsg, centre, unit) in [
            (32631, (500_000.0, 4_982_950.4), 1.0004),
            (3857, (333_958.5, 5_621_521.5), 1.415),
        ] {
            let ruler = Ruler::new(Some(&Crs::from_epsg(epsg).unwrap())).unwrap();
            // One metre on the ground for each point.
            let view = View {
                centre,
                scale: unit,
            };
            let scale = scale(&ruler, view).unwrap();
            assert!(
                (scale / POINTS_PER_METRE - 1.0).abs() < 0.005,
                "EPSG:{epsg}: {scale}"
            );
        }
        assert_eq!(three_digits(25_123.0), "25100");
        assert_eq!(three_digits(37.4), "37");
        let flat = Ruler::new(None).unwrap();
        assert_eq!(
            scale(
                &flat,
                View {
                    centre: (0.0, 0.0),
                    scale: 1.0
                }
            ),
            None
        );
    }
}
