//! Two charts: how often values occur, and how they change along a line.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Shape, Stroke,
    Tooltip, Ui, epaint::PathStroke, pos2, vec2,
};
use geotiffy_core::{Histogram, Profile};

use super::status::number_text;

/// The most lines in one chart. More could not be told apart by their colours.
pub const MOST_LINES: usize = 8;

/// For a light window and for a dark one. Their order keeps neighbours apart for people who see colours differently.
const COLOURS: [(Color32, Color32); MOST_LINES] = [
    (
        Color32::from_rgb(37, 125, 224),
        Color32::from_rgb(51, 140, 237),
    ),
    (
        Color32::from_rgb(244, 114, 48),
        Color32::from_rgb(231, 102, 36),
    ),
    (
        Color32::from_rgb(0, 184, 148),
        Color32::from_rgb(0, 168, 136),
    ),
    (
        Color32::from_rgb(242, 166, 0),
        Color32::from_rgb(210, 142, 5),
    ),
    (
        Color32::from_rgb(238, 127, 172),
        Color32::from_rgb(226, 77, 139),
    ),
    (
        Color32::from_rgb(0, 138, 23),
        Color32::from_rgb(10, 172, 35),
    ),
    (
        Color32::from_rgb(106, 76, 226),
        Color32::from_rgb(152, 135, 239),
    ),
    (
        Color32::from_rgb(236, 70, 71),
        Color32::from_rgb(235, 98, 99),
    ),
];

fn colour(ui: &Ui, place: usize) -> Color32 {
    let (light, dark) = COLOURS[place % MOST_LINES];
    if ui.visuals().dark_mode { dark } else { light }
}

/// The values of one layer along the line.
pub struct Line<'a> {
    pub name: &'a str,
    /// Among the colours.
    pub colour: usize,
    pub unit: Option<&'a str>,
    /// For each place of the profile.
    pub values: &'a [Option<f64>],
}

/// Numbers from one edge of the chart to the other.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Axis {
    low: f64,
    high: f64,
}

impl Axis {
    /// `None` when it would be too long to calculate with.
    fn new(low: f64, high: f64) -> Option<Axis> {
        // A single value lies in the middle.
        let more = match high > low {
            true => 0.0,
            false => low.abs().max(1.0) * 0.01,
        };
        let axis = Axis {
            low: low - more,
            high: high + more,
        };
        ((axis.high - axis.low).is_finite() && axis.high > axis.low).then_some(axis)
    }

    /// With some room above and below.
    fn wider(self) -> Axis {
        let more = (self.high - self.low) * 0.05;
        Axis {
            low: self.low - more,
            high: self.high + more,
        }
    }

    /// Where a number lies, from 0 at the low end to 1 at the high one.
    fn part(&self, value: f64) -> f32 {
        ((value - self.low) / (self.high - self.low)) as f32
    }

    fn at(&self, part: f32) -> f64 {
        self.low + (self.high - self.low) * f64::from(part)
    }

    /// Round numbers on the axis, at most this many, and the distance between them.
    fn marks(&self, most: usize) -> (Vec<f64>, f64) {
        let rough = (self.high - self.low) / most.max(1) as f64;
        let power = 10_f64.powf(rough.log10().floor());
        let step = [1.0, 2.0, 5.0, 10.0].map(|it| it * power);
        let step = (step.into_iter().find(|&step| step >= rough * (1.0 - 1e-9))).unwrap_or(rough);
        // One at the very end counts, whatever rounding makes of it.
        let first = (self.low / step - 1e-6).ceil();
        let marks = (0..=most).map(|index| (first + index as f64) * step + 0.0);
        (
            marks
                .filter(|&mark| mark <= self.high + step * 1e-6)
                .collect(),
            step,
        )
    }
}

/// With the decimals that tell numbers apart that lie this far from each other.
fn mark_text(value: f64, step: f64) -> String {
    if value != 0.0 && !(1e-6..1e15).contains(&value.abs()) || step < 1e-9 {
        return format!("{value:.3e}");
    }
    let decimals = (-(step.log10() + 1e-9).floor()).clamp(0.0, 9.0) as usize;
    format!("{value:.decimals$}")
}

/// Large numbers of pixels take less room in thousands and more.
fn count_text(count: f64, step: f64, highest: f64) -> String {
    let (unit, name) = match highest {
        _ if highest < 1e4 => (1.0, ""),
        _ if highest < 1e6 => (1e3, "K"),
        _ if highest < 1e9 => (1e6, "M"),
        _ => (1e9, "B"),
    };
    match count == 0.0 {
        true => "0".into(),
        false => format!("{}{name}", mark_text(count / unit, step / unit)),
    }
}

/// The room inside the axes.
struct Plot {
    area: Rect,
    across: Axis,
    up: Axis,
    response: Response,
}

impl Plot {
    /// Takes all the room that is left, and draws the axes. `describe` says what the chart is for those who do not see it.
    fn new(
        ui: &mut Ui,
        (across, across_unit): (Axis, &str),
        (up, up_unit): (Axis, &str),
        up_text: impl Fn(f64, f64) -> String,
        describe: &str,
    ) -> Option<Plot> {
        let size = ui.available_size().max(vec2(80.0, 60.0));
        let (whole, response) = ui.allocate_exact_size(size, Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, describe));
        let painter = ui.painter_at(whole);
        let (font, ink) = (FontId::proportional(11.0), ui.visuals().weak_text_color());
        let line = Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color);
        let write = |place: Pos2, align: Align2, text: &str| {
            painter.text(place, align, text, font.clone(), ink)
        };

        let rows = ((whole.height() / 40.0) as usize).clamp(1, 8);
        let (marks, step) = up.marks(rows);
        let marks: Vec<_> = marks.iter().map(|&it| (it, up_text(it, step))).collect();
        let width = |text: &str| {
            let text = painter.layout_no_wrap(text.to_owned(), font.clone(), ink);
            text.size().x
        };
        let widest = (marks.iter().map(|(_, text)| width(text))).fold(0.0, f32::max);
        let top = if up_unit.is_empty() { 8.0 } else { 18.0 };
        let area = Rect::from_min_max(
            whole.min + vec2(widest + 10.0, top),
            whole.max - vec2(14.0, 20.0),
        );
        if !area.is_positive() {
            return None;
        }
        for (mark, text) in &marks {
            let y = area.bottom() - up.part(*mark) * area.height();
            painter.hline(area.x_range(), y, line);
            write(pos2(area.left() - 6.0, y), Align2::RIGHT_CENTER, text);
        }
        if !up_unit.is_empty() {
            write(whole.left_top() + vec2(2.0, 1.0), Align2::LEFT_TOP, up_unit);
        }

        let columns = ((area.width() / 90.0) as usize).clamp(1, 12);
        let (marks, step) = across.marks(columns);
        painter.hline(area.x_range(), area.bottom(), line);
        // The unit stands at the end, and the last number gives way to it.
        let mut end = whole.right() - 2.0;
        if !across_unit.is_empty() {
            let unit = write(
                pos2(end, area.bottom() + 5.0),
                Align2::RIGHT_TOP,
                across_unit,
            );
            end = unit.left() - 6.0;
        }
        for mark in marks {
            let x = area.left() + across.part(mark) * area.width();
            painter.vline(x, area.bottom()..=area.bottom() + 3.0, line);
            let text = mark_text(mark, step);
            if x + width(&text) / 2.0 <= end {
                write(pos2(x, area.bottom() + 5.0), Align2::CENTER_TOP, &text);
            }
        }
        Some(Plot {
            area,
            across,
            up,
            response,
        })
    }

    fn place(&self, x: f64, y: f64) -> Pos2 {
        pos2(
            self.area.left() + self.across.part(x) * self.area.width(),
            self.area.bottom() - self.up.part(y) * self.area.height(),
        )
    }

    /// Shows this beside the pointer, without the wait that there is for hints.
    fn explain(&self, show: impl FnOnce(&mut Ui)) {
        let beside = Tooltip::for_widget(&self.response).at_pointer().gap(12.0);
        beside.show(show);
    }

    /// The number on the axis across that the pointer is at.
    fn pointed(&self) -> Option<f64> {
        let pointer = self.response.hover_pos()?;
        // Also a little beside it, so that the ends can be reached.
        let near = self.area.expand2(vec2(10.0, 20.0));
        let part = (pointer.x - self.area.left()) / self.area.width();
        (near.contains(pointer)).then(|| self.across.at(part.clamp(0.0, 1.0)))
    }
}

pub fn show_histogram(ui: &mut Ui, histogram: &Histogram, unit: &str, describe: &str) {
    let steps = histogram.counts.len();
    let highest = *histogram.counts.iter().max().unwrap_or(&0) as f64;
    let across = Axis::new(histogram.edge(0), histogram.edge(steps));
    let up = Axis::new(0.0, highest.max(1.0) * 1.05);
    let (Some(across), Some(up)) = (across, up) else {
        ui.weak("The values lie too far apart to show.");
        return;
    };
    let text = |count, step| count_text(count, step, highest);
    let Some(plot) = Plot::new(ui, (across, unit), (up, "pixels"), text, describe) else {
        return;
    };
    let painter = ui.painter_at(plot.area.expand(1.0));
    let pointed = plot.pointed().and_then(|value| histogram.step(value));
    let colour = colour(ui, 0);
    for (step, &count) in histogram.counts.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let mut bar = Rect::from_min_max(
            plot.place(histogram.edge(step), count as f64),
            plot.place(histogram.edge(step + 1), 0.0),
        );
        // Room between the bars, where they are wide enough for it. The few pixels of a rare value still show.
        if bar.width() > 4.0 {
            bar.max.x -= 1.0;
        }
        if bar.width() > 60.0 {
            bar = Rect::from_center_size(bar.center(), vec2(60.0, bar.height()));
        }
        bar.min.y = bar.min.y.min(bar.max.y - 1.0);
        let round = (bar.width() / 4.0).min(bar.height() / 2.0).min(4.0) as u8;
        let corners = CornerRadius {
            nw: round,
            ne: round,
            ..CornerRadius::ZERO
        };
        let colour = match pointed {
            Some(pointed) if pointed != step => colour.gamma_multiply(0.55),
            _ => colour,
        };
        painter.rect_filled(bar, corners, colour);
    }
    if let Some(step) = pointed {
        let all: u64 = histogram.counts.iter().sum();
        let count = histogram.counts[step];
        let share = count as f64 / all.max(1) as f64 * 100.0;
        plot.explain(|ui| {
            ui.strong(format!("{} {unit}", step_text(histogram, step)).trim_end());
            ui.label(format!("{count} pixels, {share:.2} %"));
        });
    }
}

/// The values that a step holds.
fn step_text(histogram: &Histogram, step: usize) -> String {
    let (low, high) = (histogram.edge(step), histogram.edge(step + 1));
    // Steps of whole numbers lie between them.
    if low.fract().abs() == 0.5 && high - low == 1.0 {
        return number_text(low + 0.5);
    }
    let width = high - low;
    format!(
        "{} to {}",
        mark_text(low, width / 10.0),
        mark_text(high, width / 10.0)
    )
}

/// Draws the lines, and returns the place on the map that the pointer is at.
pub fn show_profile(
    ui: &mut Ui,
    profile: &Profile,
    lines: &[Line],
    describe: &str,
) -> Option<(f64, f64)> {
    show_names(ui, lines);
    let length = profile.points.last().map_or(0.0, |point| point.distance);
    let values = lines.iter().flat_map(|line| line.values.iter().flatten());
    let (low, high) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), &value| {
        (low.min(value), high.max(value))
    });
    if low > high {
        ui.weak("There is no data along the line.");
        return None;
    }
    let (unit, name) = match profile.in_metres {
        true if length >= 10_000.0 => (1000.0, "km"),
        true => (1.0, "m"),
        false => (1.0, "units of the map"),
    };
    // Layers with different units share the axis, and the pointer says which is which.
    let mut units = lines.iter().map(|line| line.unit.unwrap_or_default());
    let first = units.next().unwrap_or_default();
    let up_unit = if units.all(|it| it == first) {
        first
    } else {
        ""
    };
    let (across, up) = (Axis::new(0.0, length / unit), Axis::new(low, high));
    let (Some(across), Some(up)) = (across, up) else {
        ui.weak("The values lie too far apart to show.");
        return None;
    };
    let plot = Plot::new(
        ui,
        (across, name),
        (up.wider(), up_unit),
        mark_text,
        describe,
    )?;
    let painter = ui.painter_at(plot.area.expand(2.0));
    let at = |index: usize, value: f64| plot.place(profile.points[index].distance / unit, value);
    for line in lines.iter().rev() {
        let colour = colour(ui, line.colour);
        let columns = plot.area.width().max(1.0) as usize;
        for part in unbroken(line.values, columns) {
            let points: Vec<_> = part.iter().map(|&(index, it)| at(index, it)).collect();
            match points[..] {
                [alone] => _ = painter.circle_filled(alone, 1.5, colour),
                _ => _ = painter.add(Shape::line(points, PathStroke::new(2.0, colour))),
            }
        }
    }

    let distance = plot.pointed()? * unit;
    let after = (profile.points).partition_point(|point| point.distance < distance);
    let index = [after.saturating_sub(1), after.min(profile.points.len() - 1)]
        .into_iter()
        .min_by(|&one, &other| {
            let away = |index: usize| (profile.points[index].distance - distance).abs();
            away(one).total_cmp(&away(other))
        })?;
    let ink = ui.visuals().weak_text_color();
    let x = plot.place(profile.points[index].distance / unit, 0.0).x;
    painter.vline(x, plot.area.y_range(), Stroke::new(1.0, ink));
    for line in lines.iter().rev() {
        if let Some(value) = line.values[index] {
            let ring = Stroke::new(2.0, ui.visuals().panel_fill);
            painter.circle(at(index, value), 5.0, colour(ui, line.colour), ring);
        }
    }
    let place = profile.points[index].place;
    plot.explain(|ui| {
        let distance = profile.points[index].distance / unit;
        let decimals = if unit > 1.0 { 3 } else { 2 };
        ui.strong(format!("{distance:.decimals$} {name}"));
        egui::Grid::new("values here")
            .num_columns(2)
            .show(ui, |ui| {
                for line in lines {
                    let value = match (line.values[index], line.unit) {
                        (None, _) => "no data".into(),
                        (Some(value), None) => number_text(value),
                        (Some(value), Some(unit)) => format!("{} {unit}", number_text(value)),
                    };
                    show_key(ui, line);
                    ui.label(value);
                    ui.end_row();
                }
            });
    });
    Some(place)
}

/// Which colour belongs to which layer.
fn show_names(ui: &mut Ui, lines: &[Line]) {
    ui.horizontal_wrapped(|ui| {
        for line in lines {
            show_key(ui, line);
            ui.add_space(8.0);
        }
    });
}

fn show_key(ui: &mut Ui, line: &Line) {
    ui.horizontal(|ui| {
        let (place, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        let stroke = Stroke::new(3.0, colour(ui, line.colour));
        ui.painter()
            .hline(place.x_range(), place.center().y, stroke);
        ui.label(line.name);
    });
}

/// The stretches of values without gaps, with the place of each value. Where there are more of them than columns to draw
/// them in, only the lowest and the highest of each column stay, which look the same.
fn unbroken(values: &[Option<f64>], columns: usize) -> Vec<Vec<(usize, f64)>> {
    let together = (values.len() / columns.max(1) / 2).max(1);
    let mut parts = Vec::new();
    let mut part: Vec<(usize, f64)> = Vec::new();
    for (number, group) in values.chunks(together).enumerate() {
        let start = number * together;
        let mut ends: Option<[(usize, f64); 2]> = None;
        let keep = |ends: Option<[(usize, f64); 2]>, part: &mut Vec<(usize, f64)>| {
            let Some([low, high]) = ends else {
                return;
            };
            let (first, second) = if low.0 < high.0 {
                (low, high)
            } else {
                (high, low)
            };
            part.push(first);
            if second.0 != first.0 {
                part.push(second);
            }
        };
        for (index, value) in group.iter().enumerate() {
            let Some(value) = *value else {
                keep(ends.take(), &mut part);
                if !part.is_empty() {
                    parts.push(std::mem::take(&mut part));
                }
                continue;
            };
            let here = (start + index, value);
            let [low, high] = ends.get_or_insert([here, here]);
            if value < low.1 {
                *low = here;
            }
            if value > high.1 {
                *high = here;
            }
        }
        keep(ends, &mut part);
    }
    if !part.is_empty() {
        parts.push(part);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_axis_is_marked_with_round_numbers() {
        let texts = |low: f64, high: f64, most: usize| {
            let (marks, step) = Axis::new(low, high).unwrap().marks(most);
            let texts = marks.iter().map(|&mark| mark_text(mark, step));
            texts.collect::<Vec<_>>()
        };
        assert_eq!(texts(0.0, 100.0, 5), ["0", "20", "40", "60", "80", "100"]);
        assert_eq!(texts(-0.13, 0.12, 3), ["-0.1", "0.0", "0.1"]);
        assert_eq!(texts(239.9, 261.4, 4), ["240", "250", "260"]);
        assert_eq!(texts(5.0, 5.0, 2), ["4.95", "5.00", "5.05"]);
        // Far apart, close together, and more than a number can hold.
        for (low, high) in [(-1e300, 1e300), (1e-300, 2e-300), (1e15, 1e15 + 1.0)] {
            assert!(texts(low, high, 8).len() <= 9, "{low} {high}");
        }
        assert_eq!(Axis::new(f64::MIN, f64::MAX), None);
        assert_eq!(Axis::new(f64::NAN, 1.0), None);
    }

    #[test]
    fn large_counts_are_shortened() {
        assert_eq!(count_text(2000.0, 1000.0, 9000.0), "2000");
        assert_eq!(count_text(20_000.0, 10_000.0, 50_000.0), "20K");
        assert_eq!(count_text(1_500_000.0, 500_000.0, 2e6), "1.5M");
        assert_eq!(count_text(0.0, 500_000.0, 2e6), "0");
    }

    #[test]
    fn a_gap_breaks_the_line_and_every_peak_stays() {
        let values = [Some(1.0), Some(2.0), None, Some(4.0), None, None, Some(5.0)];
        assert_eq!(
            unbroken(&values, 100),
            [vec![(0, 1.0), (1, 2.0)], vec![(3, 4.0)], vec![(6, 5.0)]]
        );
        let mut values = vec![Some(0.0); 100_000];
        values[70_001] = Some(9.0);
        values[80_001] = Some(-9.0);
        values[30_000] = None;
        let parts = unbroken(&values, 500);
        assert_eq!(parts.len(), 2);
        assert!(parts[1].contains(&(70_001, 9.0)) && parts[1].contains(&(80_001, -9.0)));
        let count: usize = parts.iter().map(Vec::len).sum();
        assert!(count <= 2 * 1000 + 4, "{count}");
        let is_in_order = |part: &Vec<(usize, f64)>| part.windows(2).all(|it| it[0].0 < it[1].0);
        assert!(parts.iter().all(is_in_order));
    }
}
