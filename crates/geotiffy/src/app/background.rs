use eframe::egui::{Color32, Painter, Rect, Stroke, pos2};

/// Draws an empty floor of squares, seen from above and behind, that shows wherever the map has nothing to show. It
/// belongs to the window, not to the map: it stays still when the map moves.
pub fn draw(painter: &Painter, window: Rect, is_dark: bool) {
    let (floor, line, strong) = if is_dark {
        (
            Color32::from_rgb(22, 24, 29),
            Color32::from_rgb(45, 52, 64),
            Color32::from_rgb(70, 84, 106),
        )
    } else {
        (
            Color32::from_rgb(236, 239, 243),
            Color32::from_rgb(208, 215, 224),
            Color32::from_rgb(174, 186, 202),
        )
    };
    painter.rect_filled(window, 0.0, floor);
    if window.width() < 1.0 || window.height() < 1.0 {
        return;
    }
    // The horizon lies above the window, so that the floor fills all of it. Depth is 1 at the lower edge.
    let horizon = window.top() - 0.35 * window.height();
    let reach = window.bottom() - horizon;
    let farthest = reach / (window.top() - horizon);
    let square = SQUARE / reach;
    let middle = window.center().x;
    let stroke = |number: i32| match number % 5 {
        0 => Stroke::new(1.5, strong),
        _ => Stroke::new(1.0, line),
    };

    let rows = ((farthest - 1.0) / square) as i32 + 1;
    for row in 0..=rows {
        let depth = 1.0 + row as f32 * square;
        painter.hline(window.x_range(), horizon + reach / depth, stroke(row));
    }
    let columns = (window.width() / 2.0 * farthest / SQUARE) as i32 + 1;
    for column in -columns..=columns {
        let across = column as f32 * SQUARE;
        painter.line_segment(
            [
                pos2(middle + across, window.bottom()),
                pos2(middle + across / farthest, window.top()),
            ],
            stroke(column),
        );
    }
}

/// The width of the nearest squares, in points.
const SQUARE: f32 = 90.0;
