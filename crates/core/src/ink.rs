//! Draws points, lines and filled outlines with smooth edges.

/// Where something is drawn: how much of each pixel it covers, from 0 to 1.
pub(crate) struct Ink {
    width: usize,
    height: usize,
    cover: Vec<f32>,
    /// What an outline adds from each pixel on to the right. One more for each row than there are pixels.
    sums: Vec<f32>,
    /// The rows that outlines have touched since they were last added up.
    rows: Option<(usize, usize)>,
    /// The part that is not empty: from a column and a row up to others.
    touched: Option<[usize; 4]>,
}

impl Ink {
    pub(crate) fn new(width: usize, height: usize) -> Self {
        Ink {
            width,
            height,
            cover: vec![0.0; width * height],
            sums: Vec::new(),
            rows: None,
            touched: None,
        }
    }

    fn touch(&mut self, [left, top, right, bottom]: [usize; 4]) {
        self.touched = Some(match self.touched {
            None => [left, top, right, bottom],
            Some(all) => [
                all[0].min(left),
                all[1].min(top),
                all[2].max(right),
                all[3].max(bottom),
            ],
        });
    }

    /// Draws from one point to another with round ends. From a point to itself, that is a dot. Where a line meets itself or
    /// others, nothing gets darker.
    pub(crate) fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32) {
        // Thinner than a pixel, it gets fainter instead.
        let (radius, strength) = ((width / 2.0).max(0.5), width.min(1.0));
        let reach = radius + 0.5;
        let (low, high) = (
            (from.0.min(to.0), from.1.min(to.1)),
            (from.0.max(to.0), from.1.max(to.1)),
        );
        // The first and the last pixel whose middle is in reach.
        let span = |low: f32, high: f32, length: usize| {
            let first = (low - reach - 0.5).ceil().max(0.0);
            let end = (high + reach + 0.5).floor().min(length as f32);
            (first < end).then_some((first as usize, end as usize))
        };
        let (Some((left, right)), Some((top, bottom))) = (
            span(low.0, high.0, self.width),
            span(low.1, high.1, self.height),
        ) else {
            return;
        };
        self.touch([left, top, right, bottom]);
        let along = (to.0 - from.0, to.1 - from.1);
        let squared = along.0 * along.0 + along.1 * along.1;
        let inverse = if squared > 0.0 { 1.0 / squared } else { 0.0 };
        // How far to the side the line can be from where it crosses the middle of a row.
        let is_steep_enough = along.1.abs() > 1e-3;
        let length = squared.sqrt();
        let aside = reach * length / along.1.abs().max(1e-3);
        for row in top..bottom {
            let y = row as f32 + 0.5;
            let (mut first, mut end) = (left, right);
            if is_steep_enough {
                let x = from.0 + (y - from.1) * along.0 / along.1;
                first = first.max((x - aside - 0.5).ceil().max(0.0) as usize);
                end = end.min((x + aside + 0.5).floor().max(0.0) as usize);
            }
            if first >= end {
                continue;
            }
            let cover = &mut self.cover[row * self.width..][first..end];
            for (column, cover) in (first..).zip(cover) {
                let place = (column as f32 + 0.5 - from.0, y - from.1);
                let part = ((place.0 * along.0 + place.1 * along.1) * inverse).clamp(0.0, 1.0);
                let off = (place.0 - part * along.0, place.1 - part * along.1);
                let squared = off.0 * off.0 + off.1 * off.1;
                if squared < reach * reach {
                    let covered = (reach - squared.sqrt()).min(1.0) * strength;
                    *cover = cover.max(covered);
                }
            }
        }
    }

    /// Adds one side of an outline, which [`Ink::fill`] fills when all sides are there.
    pub(crate) fn side(&mut self, from: (f32, f32), to: (f32, f32)) {
        if from.1 == to.1 {
            return;
        }
        let (direction, top, bottom) = match from.1 < to.1 {
            true => (1.0, from, to),
            false => (-1.0, to, from),
        };
        let height = self.height as f32;
        if bottom.1 <= 0.0 || top.1 >= height {
            return;
        }
        if self.sums.is_empty() {
            self.sums = vec![0.0; (self.width + 1) * self.height];
        }
        let slope = (bottom.0 - top.0) / (bottom.1 - top.1);
        let (start, stop) = (top.1.max(0.0), bottom.1.min(height));
        let first = start as usize;
        let end = (stop.ceil() as usize).min(self.height);
        self.rows = Some(match self.rows {
            None => (first, end),
            Some((all_first, all_end)) => (all_first.min(first), all_end.max(end)),
        });
        let width = self.width as f32;
        for row in first..end {
            let (upper, lower) = (start.max(row as f32), stop.min(row as f32 + 1.0));
            let tall = (lower - upper) * direction;
            let at = |y: f32| (top.0 + (y - top.1) * slope).clamp(0.0, width);
            let (one, other) = (at(upper), at(lower));
            let (left, right) = (one.min(other), one.max(other));
            let sums = &mut self.sums[row * (self.width + 1)..][..=self.width];
            let first = left as usize;
            if right <= first as f32 + 1.0 || first >= self.width {
                // Within a single pixel, of which the part to the right of the side is covered.
                let first = first.min(self.width);
                let covered = 1.0 - ((left + right) / 2.0 - first as f32);
                sums[first] += tall * covered;
                if first < self.width {
                    sums[first + 1] += tall * (1.0 - covered);
                }
                continue;
            }
            // Each pixel gets what it has more than the one to the left of it.
            let per_pixel = tall / (right - left);
            let mut before = 0.0;
            for column in first..=(right as usize).min(self.width) {
                // What lies to the right of the side, from its beginning up to the end of this pixel.
                let edge = (column as f32 + 1.0).min(right) - left;
                let beyond = (column as f32 + 1.0 - right).max(0.0);
                let before_edge = (column as f32 - left).max(0.0);
                let area =
                    (edge * edge - before_edge * before_edge) / 2.0 * per_pixel + beyond * tall;
                sums[column] += area - before;
                before = area;
            }
            let last = (right as usize).min(self.width);
            if last < self.width {
                sums[last + 1] += tall - before;
            }
        }
    }

    /// Fills the outline whose sides were added. Where it holds another one, that is a hole, whichever way each goes round.
    pub(crate) fn fill(&mut self, strength: f32) {
        let Some((first, end)) = self.rows.take() else {
            return;
        };
        self.touch([0, first, self.width, end]);
        for row in first..end {
            let sums = &mut self.sums[row * (self.width + 1)..][..=self.width];
            let cover = &mut self.cover[row * self.width..][..self.width];
            let mut sum = 0.0;
            for (cover, added) in cover.iter_mut().zip(&*sums) {
                sum += added;
                let turns = sum.abs() % 2.0;
                let inside = 1.0 - (1.0 - turns).abs();
                // Rounding leaves next to nothing where there is nothing.
                if inside > 1e-3 {
                    *cover = cover.max(inside * strength);
                }
            }
            sums.fill(0.0);
        }
    }

    /// Lays all of it over a picture in one colour, and starts over.
    pub(crate) fn print(&mut self, rgba: &mut [u8], colour: [u8; 3]) {
        let Some([left, top, right, bottom]) = self.touched.take() else {
            return;
        };
        for row in top..bottom {
            let cover = &mut self.cover[row * self.width..][left..right];
            let pixels = &mut rgba[(row * self.width + left) * 4..][..(right - left) * 4];
            for (cover, pixel) in cover.iter_mut().zip(pixels.as_chunks_mut::<4>().0) {
                let above = std::mem::take(cover);
                if above > 0.0 {
                    over(pixel, colour, above);
                }
            }
        }
    }
}

fn over(pixel: &mut [u8; 4], colour: [u8; 3], above: f32) {
    let below = f32::from(pixel[3]) / 255.0 * (1.0 - above);
    let all = above + below;
    for (channel, new) in pixel.iter_mut().zip(colour) {
        let mixed = (f32::from(new) * above + f32::from(*channel) * below) / all;
        *channel = mixed.round() as u8;
    }
    pixel[3] = (all * 255.0).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total(ink: &Ink) -> f32 {
        ink.cover.iter().sum()
    }

    fn outline(ink: &mut Ink, corners: &[(f32, f32)]) {
        let next = corners.iter().cycle().skip(1);
        for (&from, &to) in corners.iter().zip(next) {
            ink.side(from, to);
        }
    }

    fn close(found: f32, expected: f32, tolerance: f32) {
        assert!(
            (found - expected).abs() < tolerance,
            "{found} is not {expected}"
        );
    }

    #[test]
    fn a_line_covers_its_width_at_every_angle() {
        for degrees in (0..360).step_by(7) {
            let (sine, cosine) = (degrees as f32).to_radians().sin_cos();
            let mut ink = Ink::new(100, 100);
            let end = (50.3 + 40.0 * cosine, 50.6 + 40.0 * sine);
            ink.line((50.3, 50.6), end, 3.0);
            // With half a disc at both ends.
            let area = 40.0 * 3.0 + std::f32::consts::PI * 1.5 * 1.5;
            close(total(&ink), area, 2.0);
        }
    }

    #[test]
    fn many_short_pieces_look_like_one_line() {
        let (from, to) = ((10.2, 20.4), (80.7, 61.3));
        let mut whole = Ink::new(100, 100);
        whole.line(from, to, 1.5);
        let mut pieces = Ink::new(100, 100);
        let at = |index: i32| {
            let part = index as f32 / 200.0;
            (
                from.0 + (to.0 - from.0) * part,
                from.1 + (to.1 - from.1) * part,
            )
        };
        for index in 0..200 {
            pieces.line(at(index), at(index + 1), 1.5);
        }
        for (one, other) in whole.cover.iter().zip(&pieces.cover) {
            close(*one, *other, 0.01);
        }
    }

    #[test]
    fn a_fill_covers_the_area_of_its_outline_less_that_of_its_holes() {
        let triangle = [(10.5_f32, 10.25_f32), (70.75, 22.5), (33.1, 81.9)];
        let hole = [(30.0, 25.0), (40.0, 25.0), (40.0, 35.0), (30.0, 35.0)];
        let area = {
            let [a, b, c] = triangle;
            ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)).abs() / 2.0
        };
        let mut turned = hole;
        turned.reverse();
        for hole in [hole, turned] {
            let mut ink = Ink::new(100, 100);
            outline(&mut ink, &triangle);
            outline(&mut ink, &hole);
            ink.fill(1.0);
            close(total(&ink), area - 100.0, 0.5);
            assert_eq!(ink.cover[30 * 100 + 35], 0.0);
            close(ink.cover[30 * 100 + 45], 1.0, 1e-3);
        }
    }

    /// Tiles are drawn one by one, and together make one picture.
    #[test]
    fn a_part_of_a_picture_is_drawn_as_in_the_whole() {
        let corners = [(-30.0, 12.2), (64.9, -20.0), (140.0, 55.5), (20.3, 130.0)];
        let draw = |ink: &mut Ink, left: f32, top: f32| {
            let moved = corners.map(|(x, y)| (x - left, y - top));
            outline(ink, &moved);
            ink.fill(0.5);
            for (index, &from) in moved.iter().enumerate() {
                ink.line(from, moved[(index + 1) % 4], 4.0);
            }
        };
        let mut whole = Ink::new(100, 100);
        draw(&mut whole, 0.0, 0.0);
        for (left, top) in [(0, 0), (50, 0), (0, 50), (50, 50)] {
            let mut part = Ink::new(50, 50);
            draw(&mut part, left as f32, top as f32);
            for (index, cover) in part.cover.iter().enumerate() {
                let (column, row) = (left + index % 50, top + index / 50);
                close(*cover, whole.cover[row * 100 + column], 2e-3);
            }
        }
    }

    #[test]
    fn colours_mix_by_how_much_of_the_pixel_is_covered() {
        let mut rgba = vec![0, 0, 0, 0, 0, 0, 255, 255];
        let mut ink = Ink::new(2, 1);
        outline(&mut ink, &[(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (0.0, 1.0)]);
        ink.fill(0.5);
        ink.print(&mut rgba, [255, 0, 0]);
        assert_eq!(rgba, [255, 0, 0, 128, 128, 0, 128, 255]);
        // It starts over.
        ink.print(&mut rgba, [0, 255, 0]);
        assert_eq!(rgba, [255, 0, 0, 128, 128, 0, 128, 255]);
    }
}
