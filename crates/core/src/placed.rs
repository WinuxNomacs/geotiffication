use crate::crs::{Conversion, Crs};
use crate::error::{Error, Result};
use crate::identify::Pixel;
use crate::map_picture::{Drawn, draw_map};
use crate::picture::Picture;
use crate::raster::{Raster, Window};
use crate::style::Style;

/// A rectangle on a map, in the units of its coordinate system.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

impl Area {
    pub fn width(&self) -> f64 {
        self.east - self.west
    }

    pub fn height(&self) -> f64 {
        self.north - self.south
    }

    pub fn centre(&self) -> (f64, f64) {
        (
            (self.west + self.east) / 2.0,
            (self.south + self.north) / 2.0,
        )
    }

    /// The smallest area that holds both.
    pub fn with(&self, other: &Area) -> Area {
        Area {
            west: self.west.min(other.west),
            south: self.south.min(other.south),
            east: self.east.max(other.east),
            north: self.north.max(other.north),
        }
    }

    /// An area that a view or a picture can show. A single point, a level line, or points that differ only in their last
    /// digits (by less than a billionth of their coordinates: millimetres on a map in metres) have no width or height to
    /// speak of: such a side gets a millionth of its coordinates, or of 1 around nothing, and then the length of the
    /// other side. Whatever is larger stays as it is, however small.
    pub fn with_a_size(self) -> Area {
        let least = |centre: f64| (centre.abs() * 1e-6).max(1e-6);
        let (x, y) = self.centre();
        let has_length = |length: f64, centre: f64| length >= least(centre) * 1e-3;
        let (is_wide, is_high) = (has_length(self.width(), x), has_length(self.height(), y));
        let grown = |from: f64, to: f64, centre: f64, is_long: bool| match is_long {
            true => (from, to),
            false => (centre - least(centre), centre + least(centre)),
        };
        let ((west, east), (south, north)) = (
            grown(self.west, self.east, x, is_wide),
            grown(self.south, self.north, y, is_high),
        );
        // As wide as it is high, when one of them was nothing.
        let side = (east - west).max(north - south);
        let wider = |from: f64, to: f64, is_long: bool| match is_long {
            true => (from, to),
            false => ((from + to - side) / 2.0, (from + to + side) / 2.0),
        };
        let ((west, east), (south, north)) =
            (wider(west, east, is_wide), wider(south, north, is_high));
        Area {
            west,
            south,
            east,
            north,
        }
    }

    pub(crate) fn around(points: impl Iterator<Item = (f64, f64)>) -> Option<Area> {
        points
            .filter(is_real)
            .map(|(x, y)| Area {
                west: x,
                south: y,
                east: x,
                north: y,
            })
            .reduce(|all, point| all.with(&point))
    }
}

/// A raster on a map, which may have another coordinate system.
pub struct PlacedRaster {
    raster: Raster,
    to_raster: Option<Conversion>,
    /// From a column and a row to the coordinates of the raster.
    from_pixels: Affine,
    to_pixels: Affine,
    extent: Area,
    pixel_size: f64,
    shorter_side: f64,
}

/// Part of a map, drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drawing {
    pub picture: Picture,
    /// Drawn from samples, since reading every pixel would take too long without overviews.
    pub is_rough: bool,
}

/// The distance in pixels between the points that are converted exactly. Those between them follow a straight line.
const STEP: usize = 8;

impl PlacedRaster {
    /// Places a raster on a map. One without a coordinate system, or on a map without one, lies at its own coordinates,
    /// and one that has no position at all has its top left corner at 0, 0 and pixels of size 1.
    pub fn new(raster: Raster, map: Option<&Crs>) -> Result<Self> {
        let (to_map, to_raster) = match (&raster.info().crs, map) {
            (Some(own), Some(map)) => (
                Conversion::between(own, map)?,
                Conversion::between(map, own)?,
            ),
            _ => (None, None),
        };
        let (from_pixels, to_pixels) = raster
            .dataset()
            .geo_transform()
            .ok()
            .and_then(|transform| {
                let affine = Affine(transform);
                Some((affine, affine.inverse()?))
            })
            .unwrap_or((Affine::UNPLACED, Affine::UNPLACED));

        let (width, height) = (raster.info().width as f64, raster.info().height as f64);
        let on_map = |points: &mut [(f64, f64)]| {
            for point in points.iter_mut() {
                *point = from_pixels.apply(*point);
            }
            if let Some(conversion) = &to_map {
                conversion.convert(points);
            }
        };
        // A net over the whole raster: the widest place need not be on the edge.
        const NET: usize = 32;
        let mut net: Vec<_> = (0..=NET)
            .flat_map(|row| (0..=NET).map(move |column| (column, row)))
            .map(|(column, row)| {
                (
                    width * column as f64 / NET as f64,
                    height * row as f64 / NET as f64,
                )
            })
            .collect();
        let pixels = net.clone();
        on_map(&mut net);
        let cannot = || Error::new("it cannot be shown in the coordinate system of the map");
        let extent = Area::around(net.iter().copied()).ok_or_else(cannot)?;

        // Beside the point nearest to the middle that the map can show.
        let from_middle = |index: &usize| {
            let (column, row) = (index % (NET + 1), index / (NET + 1));
            column.abs_diff(NET / 2) + row.abs_diff(NET / 2)
        };
        let nearest = (0..net.len())
            .filter(|&index| is_real(&net[index]))
            .min_by_key(from_middle)
            .ok_or_else(cannot)?;
        let (x, y) = pixels[nearest];
        let mut pixel = [(x - 0.5, y), (x + 0.5, y), (x, y - 0.5), (x, y + 0.5)];
        on_map(&mut pixel);
        let across = (pixel[1].0 - pixel[0].0, pixel[1].1 - pixel[0].1);
        let down = (pixel[3].0 - pixel[2].0, pixel[3].1 - pixel[2].1);
        let pixel_size = (across.0 * down.1 - across.1 * down.0).abs().sqrt();
        if !(pixel_size.is_finite() && pixel_size > 0.0) {
            return Err(cannot());
        }
        Ok(PlacedRaster {
            raster,
            to_raster,
            from_pixels,
            to_pixels,
            extent,
            pixel_size,
            shorter_side: (across.0.hypot(across.1)).min(down.0.hypot(down.1)),
        })
    }

    pub fn raster(&self) -> &Raster {
        &self.raster
    }

    /// The part of the map that holds the raster.
    pub fn extent(&self) -> Area {
        self.extent
    }

    /// The side of a pixel near the middle of the raster, in the units of the map.
    pub fn pixel_size(&self) -> f64 {
        self.pixel_size
    }

    /// The shorter side of a pixel there. Steps of this length along a line pass over none.
    pub fn shorter_side(&self) -> f64 {
        self.shorter_side
    }

    /// Whether the file says where it lies. If not, its pixels are counted from 0, 0.
    pub fn has_position(&self) -> bool {
        self.from_pixels != Affine::UNPLACED
    }

    /// The pixel at a place on the map, as the file stores it. `None` beside the raster.
    pub fn identify(&self, place: (f64, f64)) -> Result<Option<Pixel>> {
        let mut place = [place];
        self.find_pixels(&mut place);
        let [(x, y)] = place;
        let info = self.raster.info();
        if !(x >= 0.0 && y >= 0.0 && x < info.width as f64 && y < info.height as f64) {
            return Ok(None);
        }
        self.raster.pixel(x as usize, y as usize).map(Some)
    }

    /// Takes places on the map to columns and rows of the raster, also beside it.
    pub(crate) fn find_pixels(&self, places: &mut [(f64, f64)]) {
        if let Some(conversion) = &self.to_raster {
            conversion.convert(places);
        }
        for place in places {
            *place = self.to_pixels.apply(*place);
        }
    }

    /// The style with its ranges found again, from the whole file or from what `view` shows of it, as each asks for.
    pub fn find_ranges(&self, style: &Style, view: Area) -> Result<Style> {
        self.raster.find_ranges_in(style, Some(self.window(view)))
    }

    /// The pixels that lie in part of the map, with those around them where another coordinate system bends it.
    fn window(&self, area: Area) -> Option<Window> {
        let area = Area {
            west: area.west.max(self.extent.west),
            south: area.south.max(self.extent.south),
            east: area.east.min(self.extent.east),
            north: area.north.min(self.extent.north),
        };
        if !(area.width() > 0.0 && area.height() > 0.0) {
            return None;
        }
        const SIDE: usize = 256;
        let seen = Area::around(self.net(area, SIDE, SIDE).points.into_iter())?;
        let info = self.raster.info();
        let along = |from: f64, to: f64, whole: usize| {
            let start = from.floor().clamp(0.0, whole as f64) as usize;
            let end = to.ceil().clamp(0.0, whole as f64) as usize;
            (end > start).then(|| (start, end - start))
        };
        let (x, width) = along(seen.west, seen.east, info.width)?;
        let (y, height) = along(seen.south, seen.north, info.height)?;
        Some(Window {
            x,
            y,
            width,
            height,
        })
    }

    /// Draws part of the map in `width` by `height` pixels, each with the nearest pixel of the raster, or of an overview
    /// when the raster is finer than the drawing.
    pub fn draw(&self, style: &Style, area: Area, width: usize, height: usize) -> Result<Drawing> {
        let pixels = width
            .checked_mul(height)
            .filter(|&pixels| pixels > 0 && pixels <= MAX_DRAWING);
        if pixels.is_none() || !(area.width() > 0.0 && area.height() > 0.0) {
            return Err(Error::new(format!(
                "cannot draw {width} x {height} pixels at once"
            )));
        }
        let mut drawing = Drawing {
            picture: Picture {
                width,
                height,
                rgba: vec![0; width * height * 4],
            },
            is_rough: false,
        };
        let net = self.net(area, width, height);
        let whole = Window {
            x: 0,
            y: 0,
            width,
            height,
        };
        self.draw_part(style, &net, whole, &mut drawing)?;
        Ok(drawing)
    }

    /// Draws the whole raster, with its longer side at most `longest_side` pixels, and no finer than the raster itself.
    pub fn draw_whole(&self, style: &Style, longest_side: usize) -> Result<Drawing> {
        let (width, height) = self.whole_size(longest_side);
        let drawn = Drawn::Raster {
            raster: self,
            style,
            opacity: 1.0,
        };
        draw_map(&[drawn], self.extent, width, height)
    }

    /// The width and height of what [`PlacedRaster::draw_whole`] draws.
    pub fn whole_size(&self, longest_side: usize) -> (usize, usize) {
        let across = self.extent.width() / self.pixel_size;
        let down = self.extent.height() / self.pixel_size;
        let scale = (longest_side as f64 / across.max(down)).min(1.0);
        let side = |length: f64| ((length * scale).round() as usize).clamp(1, longest_side.max(1));
        (side(across), side(down))
    }

    fn net(&self, area: Area, width: usize, height: usize) -> Net {
        // Without a conversion everything is a straight line, and one cell covers exactly what is drawn.
        let step = match self.to_raster {
            Some(_) => (STEP, STEP),
            None => (width, height),
        };
        let (columns, rows) = (width.div_ceil(step.0) + 1, height.div_ceil(step.1) + 1);
        let mut points: Vec<_> = (0..rows)
            .flat_map(|row| (0..columns).map(move |column| (column, row)))
            .map(|(column, row)| {
                (
                    area.west + area.width() * (column * step.0) as f64 / width as f64,
                    area.north - area.height() * (row * step.1) as f64 / height as f64,
                )
            })
            .collect();
        self.find_pixels(&mut points);
        Net::new(points, columns, step)
    }

    fn draw_part(
        &self,
        style: &Style,
        net: &Net,
        part: Window,
        drawing: &mut Drawing,
    ) -> Result<()> {
        let info = self.raster.info();
        // A slope and a smooth colour follow from the pixels around, also at the edge of the drawing.
        let smoothing = style.finish.smoothing;
        let around = u8::from(style.light().is_some()) + smoothing.reach();
        let cells: Vec<Cell> = net.cells(part).collect();
        let corners = cells.iter().flat_map(|cell| cell.corners);
        let Some(seen) = Area::around(corners) else {
            return Ok(());
        };
        let mut scales: Vec<f64> = cells.iter().map(|cell| cell.scale(net.step)).collect();
        let middle = scales.len() / 2;
        let scale = *scales.select_nth_unstable_by(middle, f64::total_cmp).1;

        // Read in steps of a power of two, as overviews are stored, from a place where one of their pixels begins.
        let mut power = (scale.max(1.0).log2() + 0.25).floor().min(30.0) as u32;
        let window = loop {
            let along = |from: f64, to: f64, whole: usize| {
                let reduction = 1_usize << power;
                // One more on each side, for the bend between the points of the net.
                let more = 1.0 + f64::from(around) * reduction as f64;
                let start = (from.floor() - more).clamp(0.0, whole as f64) as usize;
                let end = (to.ceil() + more).clamp(0.0, whole as f64) as usize;
                let start = start / reduction * reduction;
                let end = end.next_multiple_of(reduction).min(whole);
                (end > start).then(|| (start, end - start))
            };
            let (Some((x, width)), Some((y, height))) = (
                along(seen.west, seen.east, info.width),
                along(seen.south, seen.north, info.height),
            ) else {
                return Ok(());
            };
            let window = Window {
                x,
                y,
                width,
                height,
            };
            let read = (width >> power)
                .max(1)
                .saturating_mul((height >> power).max(1));
            let enough = 8 * part.width * part.height + 4096;
            if read <= enough {
                break window;
            }
            // Bent so much that most of what would be read is not seen. Smaller parts are bent less.
            if part.width > 4 * STEP && part.height > 4 * STEP && self.to_raster.is_some() {
                for quarter in quarters(part) {
                    self.draw_part(style, net, quarter, drawing)?;
                }
                return Ok(());
            }
            power += 1;
        };

        let width = window.width.div_ceil(1 << power);
        let height = window.height.div_ceil(1 << power);
        let source = if self.raster.is_worth_reading(window, width, height) {
            self.raster.draw_window(style, window, width, height)?
        } else {
            drawing.is_rough = true;
            self.raster.draw_roughly(style, window)?
        };
        let across = source.width as f64 / window.width as f64;
        let down = source.height as f64 / window.height as f64;
        let from = source.rgba.as_chunks::<4>().0;
        let row_length = drawing.picture.width;
        let to = drawing.picture.rgba.as_chunks_mut::<4>().0;
        for cell in &cells {
            for row in cell.y.max(part.y)..(cell.y + net.step.1).min(part.y + part.height) {
                for column in cell.x.max(part.x)..(cell.x + net.step.0).min(part.x + part.width) {
                    let (x, y) = cell.at(column, row, net.step);
                    let is_inside =
                        x >= 0.0 && y >= 0.0 && x < info.width as f64 && y < info.height as f64;
                    if !is_inside {
                        continue;
                    }
                    // The bend between the points of the net can lie just outside what was read.
                    let place = ((x - window.x as f64) * across, (y - window.y as f64) * down);
                    to[row * row_length + column] = smoothing.colour(from, source.width, place);
                }
            }
        }
        Ok(())
    }
}

/// The most pixels in one drawing.
pub(crate) const MAX_DRAWING: usize = 16 * 1024 * 1024;

fn quarters(part: Window) -> [Window; 4] {
    // Cut between cells, so that no cell is drawn by halves.
    let (left, top) = (
        (part.width / 2).next_multiple_of(STEP),
        (part.height / 2).next_multiple_of(STEP),
    );
    let quarter = |right: bool, bottom: bool| Window {
        x: part.x + if right { left } else { 0 },
        y: part.y + if bottom { top } else { 0 },
        width: if right { part.width - left } else { left },
        height: if bottom { part.height - top } else { top },
    };
    [
        quarter(false, false),
        quarter(true, false),
        quarter(false, true),
        quarter(true, true),
    ]
}

/// Points of the drawing, evenly spread, with the place in the raster that each of them shows.
struct Net {
    points: Vec<(f64, f64)>,
    columns: usize,
    /// The width and height of a cell, in pixels of the drawing.
    step: (usize, usize),
    /// Cells that stretch further than this lie across a seam of the map, such as the 180th meridian.
    longest: f64,
}

/// A square between four points of the net.
struct Cell {
    /// In the drawing.
    x: usize,
    y: usize,
    /// In the raster: top left, top right, bottom left, bottom right.
    corners: [(f64, f64); 4],
}

impl Net {
    fn new(points: Vec<(f64, f64)>, columns: usize, step: (usize, usize)) -> Self {
        let mut net = Net {
            points,
            columns,
            step,
            longest: f64::INFINITY,
        };
        let mut lengths: Vec<f64> = net.all_cells().map(|cell| cell.length()).collect();
        if !lengths.is_empty() {
            let middle = lengths.len() / 2;
            net.longest = 20.0 * *lengths.select_nth_unstable_by(middle, f64::total_cmp).1;
        }
        net
    }

    fn all_cells(&self) -> impl Iterator<Item = Cell> {
        let rows = self.points.len() / self.columns;
        (0..rows - 1)
            .flat_map(move |row| (0..self.columns - 1).map(move |column| (column, row)))
            .filter_map(move |(column, row)| {
                let first = row * self.columns + column;
                let corners = [
                    first,
                    first + 1,
                    first + self.columns,
                    first + self.columns + 1,
                ]
                .map(|index| self.points[index]);
                corners.iter().all(is_real).then_some(Cell {
                    x: column * self.step.0,
                    y: row * self.step.1,
                    corners,
                })
            })
    }

    /// Those that lie in this part of the drawing and can be shown.
    fn cells(&self, part: Window) -> impl Iterator<Item = Cell> {
        self.all_cells().filter(move |cell| {
            cell.x < part.x + part.width
                && cell.x + self.step.0 > part.x
                && cell.y < part.y + part.height
                && cell.y + self.step.1 > part.y
                && cell.length() <= self.longest
        })
    }
}

impl Cell {
    /// The longer diagonal, in pixels of the raster.
    fn length(&self) -> f64 {
        let [a, b, c, d] = self.corners;
        let between = |p: (f64, f64), q: (f64, f64)| (p.0 - q.0).hypot(p.1 - q.1);
        between(a, d).max(between(b, c))
    }

    /// Pixels of the raster for each pixel of the drawing.
    fn scale(&self, step: (usize, usize)) -> f64 {
        let [a, b, c, _] = self.corners;
        let (across, down) = ((b.0 - a.0, b.1 - a.1), (c.0 - a.0, c.1 - a.1));
        let pixels = step.0 as f64 * step.1 as f64;
        ((across.0 * down.1 - across.1 * down.0).abs() / pixels).sqrt()
    }

    /// The place in the raster that the middle of a pixel of the drawing shows.
    fn at(&self, column: usize, row: usize, step: (usize, usize)) -> (f64, f64) {
        let across = ((column - self.x) as f64 + 0.5) / step.0 as f64;
        let down = ((row - self.y) as f64 + 0.5) / step.1 as f64;
        let between = |from: f64, to: f64, part: f64| from + (to - from) * part;
        let [a, b, c, d] = self.corners;
        (
            between(between(a.0, b.0, across), between(c.0, d.0, across), down),
            between(between(a.1, b.1, across), between(c.1, d.1, across), down),
        )
    }
}

/// GDAL's six numbers: where the top left corner lies, and how far a column and a row go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Affine(pub(crate) [f64; 6]);

impl Affine {
    /// Its own inverse.
    pub(crate) const UNPLACED: Affine = Affine([0.0, 1.0, 0.0, 0.0, 0.0, -1.0]);

    pub(crate) fn apply(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let t = &self.0;
        (t[0] + x * t[1] + y * t[2], t[3] + x * t[4] + y * t[5])
    }

    /// The same numbers for pixels that are counted from this column and row.
    pub(crate) fn from(&self, (column, row): (f64, f64)) -> [f64; 6] {
        let (x, y) = self.apply((column, row));
        let [_, across, x_down, _, y_across, down] = self.0;
        [x, across, x_down, y, y_across, down]
    }

    /// `None` when the pixels have no size, or lie on one line.
    pub(crate) fn inverse(&self) -> Option<Affine> {
        let t = &self.0;
        let size = t[1] * t[5] - t[2] * t[4];
        let inverse = [
            (t[2] * t[3] - t[0] * t[5]) / size,
            t[5] / size,
            -t[2] / size,
            (t[0] * t[4] - t[1] * t[3]) / size,
            -t[4] / size,
            t[1] / size,
        ];
        (size != 0.0 && inverse.iter().all(|number| number.is_finite())).then_some(Affine(inverse))
    }
}

fn is_real(point: &(f64, f64)) -> bool {
    point.0.is_finite() && point.1.is_finite()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_area_without_a_size_to_speak_of_gets_one() {
        let area = |west: f64, south: f64, east: f64, north: f64| Area {
            west,
            south,
            east,
            north,
        };
        // What has a size stays as it is.
        let field = area(500_000.0, 4_000_000.0, 500_100.0, 4_000_050.0);
        assert_eq!(field.with_a_size(), field);
        // Also a small one: two metres are far more than last digits.
        let small = area(391_000.0, 5_818_000.0, 391_002.0, 5_818_002.0);
        assert_eq!(small.with_a_size(), small);
        // A point gets a millionth of its coordinates to each side.
        let point = area(500_000.0, 4_000_000.0, 500_000.0, 4_000_000.0).with_a_size();
        assert_eq!((point.width(), point.height()), (8.0, 8.0));
        assert_eq!(point.centre(), (500_000.0, 4_000_000.0));
        let nothing = area(0.0, 0.0, 0.0, 0.0).with_a_size();
        assert_eq!((nothing.width(), nothing.height()), (2e-6, 2e-6));
        // A level line becomes as high as it is long.
        let line = area(3.0, 45.0, 3.5, 45.0).with_a_size();
        assert_eq!(
            (line.west, line.east, line.south, line.north),
            (3.0, 3.5, 44.75, 45.25)
        );
        // Two points that differ in their last digits are one point to a view.
        let close = area(
            500_000.0,
            4_000_000.0,
            500_000.000_000_1,
            4_000_000.000_000_1,
        );
        let close = close.with_a_size();
        assert!(close.width() > 7.9 && close.height() > 7.9, "{close:?}");
    }

    #[test]
    fn the_inverse_takes_a_place_back_to_its_pixel() {
        let affine = Affine([500_000.0, 8.0, 3.0, 4_983_000.0, 2.0, -9.0]);
        let (x, y) = affine
            .inverse()
            .unwrap()
            .apply(affine.apply((120.5, 77.25)));
        assert!(
            (x - 120.5).abs() < 1e-6 && (y - 77.25).abs() < 1e-6,
            "{x} {y}"
        );
        assert_eq!(Affine::UNPLACED.inverse(), Some(Affine::UNPLACED));
    }

    #[test]
    fn pixels_without_a_size_have_no_inverse() {
        for transform in [[0.0; 6], [1.0, 2.0, 4.0, 1.0, 1.0, 2.0], [f64::NAN; 6]] {
            assert_eq!(Affine(transform).inverse(), None);
        }
    }

    #[test]
    fn quarters_cover_every_pixel_once() {
        for (width, height) in [(512, 512), (40, 100), (35, 33)] {
            let part = Window {
                x: 16,
                y: 8,
                width,
                height,
            };
            let covered: usize = quarters(part).iter().map(|q| q.width * q.height).sum();
            assert_eq!(covered, width * height);
            assert!(quarters(part).iter().all(|q| q.width > 0 && q.height > 0));
        }
    }
}
