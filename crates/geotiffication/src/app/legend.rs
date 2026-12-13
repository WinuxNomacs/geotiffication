//! What the colours of a layer stand for.

use eframe::egui::{self, Color32, Mesh, Rect, RichText, Sense, Shape, Ui, Vec2, vec2};
use geotiffication_core::{Channel, Ramp, Range, RasterLayer, Style};

/// More colours than this are shown only when the user asks for them.
const MOST_UNASKED: usize = 12;

/// More are not listed at all: a palette can have 65,536.
const MOST_LISTED: usize = 1000;

pub fn show(ui: &mut Ui, raster: &RasterLayer) {
    match &raster.style {
        Style::Colour(channels) => {
            let [red, green, blue] = channels.each_ref().map(|channel| channel.band);
            let text = format!("Bands {red}, {green} and {blue} as red, green and blue");
            ui.add(egui::Label::new(RichText::new(text).weak().small()).wrap());
        }
        Style::Ramp {
            channel,
            ramp,
            is_reversed,
        } => {
            show_ramp(ui, *ramp, *is_reversed, vec2(ui.available_width(), 10.0));
            show_ends(ui, channel);
        }
        Style::Palette { band, found } => {
            let Some(palette) =
                (raster.info.bands.get(band - 1)).and_then(|it| it.palette.as_ref())
            else {
                return;
            };
            let colours = found
                .iter()
                .filter_map(|&value| Some((value, *palette.get(value)?)));
            let colours: Vec<_> = colours.take(MOST_LISTED).collect();
            let title = match found.len() {
                1 => "1 colour".into(),
                count => format!("{count} colours"),
            };
            egui::CollapsingHeader::new(RichText::new(title).small())
                .id_salt("colours")
                .default_open(found.len() <= MOST_UNASKED)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (value, [red, green, blue, _]) in colours {
                            let (place, _) =
                                ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                            let colour = Color32::from_rgb(red, green, blue);
                            ui.painter().rect_filled(place, 2.0, colour);
                            ui.small(value.to_string());
                        }
                    });
                });
        }
    }
}

fn show_ends(ui: &mut Ui, channel: &Channel) {
    let Some(range) = &channel.range else {
        return;
    };
    let [low, high] = texts(range);
    if low == high {
        ui.small(low);
        return;
    }
    ui.horizontal(|ui| {
        ui.small(low);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.small(high);
        });
    });
}

/// A strip with every colour of a ramp.
pub fn show_ramp(ui: &mut Ui, ramp: Ramp, is_reversed: bool, size: Vec2) -> egui::Response {
    let (place, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(place) {
        let mut strip = Mesh::default();
        let width = place.width() / 256.0;
        for (index, &[red, green, blue]) in ramp.colours().iter().enumerate() {
            let index = if is_reversed { 255 - index } else { index };
            let left = place.left() + index as f32 * width;
            let part = Rect::from_x_y_ranges(left..=left + width, place.y_range());
            strip.add_colored_rect(part, Color32::from_rgb(red, green, blue));
        }
        ui.painter().add(Shape::mesh(strip));
    }
    response
}

/// Both ends of a range, with as many digits as it takes to tell its values apart.
pub fn texts(range: &Range) -> [String; 2] {
    let spread = range.high() - range.low();
    [range.low(), range.high()].map(|value| {
        if spread == 0.0 {
            return value.to_string();
        }
        if value.abs() >= 1e15 || spread < 1e-9 {
            return format!("{value:e}");
        }
        let digits = (3.0 - spread.log10().floor()).clamp(0.0, 12.0) as usize;
        let text = format!("{value:.digits$}");
        let text = match text.contains('.') {
            true => text.trim_end_matches('0').trim_end_matches('.'),
            false => &text,
        };
        if text == "-0" { "0" } else { text }.to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_have_the_digits_that_matter() {
        let texts = |low, high| texts(&Range::new(low, high).unwrap()).join(" ");
        assert_eq!(texts(240.248_992_919, 258.660_003_662), "240.25 258.66");
        assert_eq!(texts(0.0, 65_535.0), "0 65535");
        assert_eq!(texts(1000.0, 2000.0), "1000 2000");
        assert_eq!(texts(-0.000_012, 0.812_345), "0 0.8123");
        assert_eq!(texts(7.5, 7.5), "7.5 7.5");
        assert_eq!(texts(-1e300, 1e300), "-1e300 1e300");
        assert_eq!(texts(1.0, 1.0 + 1e-12), "1e0 1.000000000001e0");
    }
}
