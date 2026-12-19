//! Points, lines and polygons on a map, drawn into tiles as rasters are.

use std::sync::Arc;

use crate::crs::{Conversion, Crs};
use crate::error::{Error, Result};
use crate::features::{Features, ShapeKind, between};
use crate::ink::Ink;
use crate::picture::Picture;
use crate::placed::{Area, MAX_DRAWING};

/// How a layer of features looks. Sizes are in pixels of what is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VectorStyle {
    pub colour: [u8; 3],
    /// Of lines and outlines.
    pub width: f32,
    /// Across a point.
    pub size: f32,
    /// How much of what lies below a fill hides, from 0 to 1.
    pub fill: f32,
}

/// Colours that are told apart easily, also by most of those who see colours differently, and on photos and heights alike.
const COLOURS: [[u8; 3]; 6] = [
    [230, 25, 75],
    [0, 130, 200],
    [255, 225, 25],
    [245, 130, 48],
    [145, 30, 180],
    [60, 180, 75],
];

impl VectorStyle {
    /// The style a layer gets when it is added: each in another colour, from the first counted from 0.
    pub fn nth(index: usize) -> Self {
        VectorStyle {
            colour: COLOURS[index % COLOURS.len()],
            width: 1.5,
            size: 6.0,
            fill: 0.25,
        }
    }

    /// The widest line and the largest point, in pixels.
    pub const WIDEST: f32 = 100.0;

    /// Whether it can be drawn, and kept in a project: sizes from 0 to [`Self::WIDEST`] and a fill from 0 to 1. Numbers
    /// that are none do not pass.
    pub fn is_possible(&self) -> bool {
        (0.0..=Self::WIDEST).contains(&self.width)
            && (0.0..=Self::WIDEST).contains(&self.size)
            && (0.0..=1.0).contains(&self.fill)
    }

    /// A colour written as `#rrggbb`.
    pub fn colour_from(text: &str) -> Option<[u8; 3]> {
        let digits = text.strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        let part = |index: usize| u8::from_str_radix(&digits[index * 2..index * 2 + 2], 16).ok();
        Some([part(0)?, part(1)?, part(2)?])
    }

    /// Its colour as `#rrggbb`.
    pub fn colour_text(&self) -> String {
        let [red, green, blue] = self.colour;
        format!("#{red:02x}{green:02x}{blue:02x}")
    }
}

/// Of each box, as many below it.
const NODE: usize = 16;

/// Rings with more corners than this are cut into runs, so that a tile reads only the runs that lie in it.
const LONG: usize = 256;

/// Corners in a run, with the last one also the first of the next run.
const RUN: usize = 16;

/// Smaller than this, in pixels, a run of corners is drawn as one straight piece.
const TINY: f64 = 0.5;

/// Features placed on a map, which may have another coordinate system than their file.
pub struct PlacedFeatures {
    features: Arc<Features>,
    /// The corners in the coordinates of the map. `None` when they are those of the file.
    corners: Option<Vec<(f64, f64)>>,
    /// The shapes that can be shown, by where they lie.
    shapes: Boxes,
    /// The shapes in the order of `shapes`.
    order: Vec<u32>,
    /// For each long ring, in order, the boxes around runs of its corners.
    chains: Vec<(u32, Boxes)>,
    extent: Option<Area>,
    missing: usize,
}

/// Boxes in levels, each of which holds up to [`NODE`] of the level below. The first level holds the boxes it was made of.
struct Boxes {
    levels: Vec<Vec<Area>>,
}

impl Boxes {
    fn new(boxes: Vec<Area>) -> Self {
        let mut levels = vec![boxes];
        while let Some(last) = levels.last()
            && last.len() > NODE
        {
            let above = (last.chunks(NODE))
                .map(|boxes| {
                    boxes
                        .iter()
                        .copied()
                        .reduce(|all, it| all.with(&it))
                        .unwrap()
                })
                .collect();
            levels.push(above);
        }
        Boxes { levels }
    }

    /// Calls `enter` from the top level down with each box, its level and its place in that level. Where it answers yes, it goes
    /// on with the boxes below.
    fn visit(&self, enter: &mut impl FnMut(usize, usize, &Area) -> bool) {
        let top = self.levels.len() - 1;
        for index in 0..self.levels[top].len() {
            self.enter(top, index, enter);
        }
    }

    fn enter(
        &self,
        level: usize,
        index: usize,
        enter: &mut impl FnMut(usize, usize, &Area) -> bool,
    ) {
        if enter(level, index, &self.levels[level][index]) && level > 0 {
            let below = self.levels[level - 1].len();
            for child in index * NODE..((index + 1) * NODE).min(below) {
                self.enter(level - 1, child, enter);
            }
        }
    }
}

fn overlaps(one: &Area, other: &Area) -> bool {
    one.west <= other.east
        && other.west <= one.east
        && one.south <= other.north
        && other.south <= one.north
}

/// How many points are converted at once, so that the copies made for it stay small.
const CONVERTED_AT_ONCE: usize = 65_536;

impl PlacedFeatures {
    /// Places features on a map. Those of a file that names no coordinate system are taken to be in the `assumed` one. Without
    /// a system on either side, they lie at the coordinates of their file.
    pub fn new(features: Arc<Features>, assumed: Option<&Crs>, map: Option<&Crs>) -> Result<Self> {
        let own = features.info().crs.as_ref().or(assumed);
        let conversion = match (own, map) {
            (Some(own), Some(map)) => Conversion::between(own, map)?,
            _ => None,
        };
        let corners = conversion.map(|conversion| {
            let mut all = features.corners.clone();
            for part in all.chunks_mut(CONVERTED_AT_ONCE) {
                conversion.convert(part);
            }
            all
        });
        let on_map = corners.as_deref().unwrap_or(&features.corners);

        let mut boxes = Vec::new();
        let mut order = Vec::new();
        let mut chains = Vec::new();
        let mut missing = 0;
        for feature in 0..features.ends.len() {
            let (first, end) = between(&features.ends, feature, |&end| end);
            let mut is_missing = false;
            for shape in first..end {
                let (first, end) = between(&features.shapes, shape, |shape| shape.1);
                let rings = || (first..end).map(|ring| between(&features.rings, ring, |&end| end));
                let corners = rings().flat_map(|(first, end)| &on_map[first..end]);
                let is_whole =
                    (corners.clone()).all(|point| point.0.is_finite() && point.1.is_finite());
                let around = Area::around(corners.copied());
                let (true, Some(around)) = (is_whole, around) else {
                    is_missing = true;
                    continue;
                };
                boxes.push(around);
                order.push(shape as u32);
                for (ring, (first, end)) in (first..end).zip(rings()) {
                    if end - first > LONG {
                        chains.push((ring as u32, Boxes::new(runs(&on_map[first..end]))));
                    }
                }
            }
            missing += usize::from(is_missing);
        }
        let extent = boxes.iter().copied().reduce(|all, it| all.with(&it));
        let (boxes, order) = sorted_by_place(boxes, order);
        Ok(PlacedFeatures {
            features,
            corners,
            shapes: Boxes::new(boxes),
            order,
            chains,
            extent,
            missing,
        })
    }

    pub fn features(&self) -> &Arc<Features> {
        &self.features
    }

    /// The part of the map that holds the features. `None` when there is nothing to show.
    pub fn extent(&self) -> Option<Area> {
        self.extent
    }

    /// How many features have a part that the coordinate system of the map cannot show. The rest of them is drawn all the same.
    pub fn missing(&self) -> usize {
        self.missing
    }

    fn corners(&self) -> &[(f64, f64)] {
        self.corners.as_deref().unwrap_or(&self.features.corners)
    }

    /// Draws part of the map in `width` by `height` pixels. Where there is nothing, the picture is see-through.
    pub fn draw(
        &self,
        style: &VectorStyle,
        area: Area,
        width: usize,
        height: usize,
    ) -> Result<Picture> {
        let pixels = width
            .checked_mul(height)
            .filter(|&pixels| pixels > 0 && pixels <= MAX_DRAWING);
        if pixels.is_none() || !(area.width() > 0.0 && area.height() > 0.0) {
            return Err(Error::new(format!(
                "cannot draw {width} x {height} pixels at once"
            )));
        }
        let mut picture = Picture {
            width,
            height,
            rgba: vec![0; width * height * 4],
        };
        let tile = Tile {
            area,
            scale: (width as f64 / area.width(), height as f64 / area.height()),
            size: (width as f64, height as f64),
            margin: f64::from(style.width.max(style.size)) / 2.0 + 1.5,
        };
        let reach = tile.reach();
        let mut found = Vec::new();
        self.shapes.visit(&mut |level, index, around| {
            let is_in = overlaps(around, &reach);
            if is_in && level == 0 {
                found.push(self.order[index] as usize);
            }
            is_in
        });
        // Lower numbers first, so that a picture does not depend on how the shapes were sorted.
        found.sort_unstable();

        let mut ink = Ink::new(width, height);
        let features = &*self.features;
        let kind = |shape: usize| features.shapes[shape].0;
        let rings = |shape: usize| {
            let (first, end) = between(&features.shapes, shape, |shape| shape.1);
            first..end
        };
        for &shape in found
            .iter()
            .filter(|&&shape| kind(shape) == ShapeKind::Polygon)
        {
            for ring in rings(shape) {
                self.pieces(ring, &tile, &reach, true, &mut |from, to| {
                    tile.side(&mut ink, from, to);
                });
            }
            ink.fill(style.fill);
        }
        ink.print(&mut picture.rgba, style.colour);

        for &shape in found
            .iter()
            .filter(|&&shape| kind(shape) != ShapeKind::Points)
        {
            for ring in rings(shape) {
                self.pieces(ring, &tile, &reach, false, &mut |from, to| {
                    tile.line(&mut ink, from, to, style.width);
                });
            }
        }
        for &shape in found
            .iter()
            .filter(|&&shape| kind(shape) == ShapeKind::Points)
        {
            for ring in rings(shape) {
                let (first, end) = between(&features.rings, ring, |&end| end);
                for &point in &self.corners()[first..end] {
                    tile.line(&mut ink, point, point, style.size);
                }
            }
        }
        ink.print(&mut picture.rgba, style.colour);
        Ok(picture)
    }

    /// Gives the pieces of a ring that a tile needs, as pairs of corners on the map. For a fill, a run of corners that lies
    /// outside the tile becomes one piece from its first corner to its last, which adds as much to every row of the tile.
    /// For a line it is left out.
    fn pieces(
        &self,
        ring: usize,
        tile: &Tile,
        reach: &Area,
        is_fill: bool,
        piece: &mut impl FnMut((f64, f64), (f64, f64)),
    ) {
        let (first, end) = between(&self.features.rings, ring, |&end| end);
        let corners = &self.corners()[first..end];
        let chain = (self.chains)
            .binary_search_by_key(&(ring as u32), |chain| chain.0)
            .ok()
            .map(|index| &self.chains[index].1);
        let Some(chain) = chain else {
            tile.follow(corners, is_fill, piece);
            return;
        };
        let runs = chain.levels[0].len();
        chain.visit(&mut |level, index, around| {
            let per_box = RUN * NODE.pow(level as u32);
            let first = index * per_box;
            let last = ((index + 1) * per_box)
                .min(runs * RUN)
                .min(corners.len() - 1);
            let is_in = overlaps(around, reach);
            let is_tiny =
                around.width() * tile.scale.0 < TINY && around.height() * tile.scale.1 < TINY;
            if (is_in && is_tiny) || (!is_in && is_fill) {
                piece(corners[first], corners[last]);
                return false;
            }
            if is_in && level == 0 {
                tile.follow(&corners[first..=last], is_fill, piece);
            }
            is_in
        });
    }
}

/// The boxes around runs of [`RUN`] corners, each with the first corner of the next.
fn runs(corners: &[(f64, f64)]) -> Vec<Area> {
    let pieces = (corners.len() - 1).div_ceil(RUN).max(1);
    (0..pieces)
        .map(|run| {
            let end = ((run + 1) * RUN + 1).min(corners.len());
            Area::around(corners[run * RUN..end].iter().copied()).unwrap()
        })
        .collect()
}

/// Sorts boxes so that those that lie near each other come together: in strips from west to east, each from south to north.
/// Only their numbers are moved while sorting, since there can be tens of millions.
fn sorted_by_place(boxes: Vec<Area>, order: Vec<u32>) -> (Vec<Area>, Vec<u32>) {
    let mut places: Vec<u32> = (0..boxes.len() as u32).collect();
    let centre = |place: &u32| boxes[*place as usize].centre();
    places.sort_unstable_by(|one, other| centre(one).0.total_cmp(&centre(other).0));
    let nodes = places.len().div_ceil(NODE);
    let strip = (nodes as f64).sqrt().ceil().max(1.0) as usize * NODE;
    for strip in places.chunks_mut(strip) {
        strip.sort_unstable_by(|one, other| centre(one).1.total_cmp(&centre(other).1));
    }
    let sorted = places.iter().map(|&place| boxes[place as usize]).collect();
    for place in &mut places {
        *place = order[*place as usize];
    }
    (sorted, places)
}

/// Part of a map that is drawn.
struct Tile {
    area: Area,
    /// Pixels for each unit of the map, across and down.
    scale: (f64, f64),
    /// In pixels.
    size: (f64, f64),
    /// How far beyond the edge something can lie and still be seen, in pixels.
    margin: f64,
}

impl Tile {
    /// The area with what is near enough to be seen in it.
    fn reach(&self) -> Area {
        let (across, down) = (self.margin / self.scale.0, self.margin / self.scale.1);
        Area {
            west: self.area.west - across,
            south: self.area.south - down,
            east: self.area.east + across,
            north: self.area.north + down,
        }
    }

    fn pixel(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (
            (x - self.area.west) * self.scale.0,
            (self.area.north - y) * self.scale.1,
        )
    }

    /// Gives one piece for each two corners that follow each other. For a line, corners closer than [`TINY`] pixels to the last
    /// one given are left out, since they would not be seen.
    fn follow(
        &self,
        corners: &[(f64, f64)],
        is_fill: bool,
        piece: &mut impl FnMut((f64, f64), (f64, f64)),
    ) {
        let Some((&start, rest)) = corners.split_first() else {
            return;
        };
        if rest.is_empty() {
            piece(start, start);
            return;
        }
        let mut last = start;
        for (index, &corner) in rest.iter().enumerate() {
            let is_end = index + 1 == rest.len();
            let (one, other) = (self.pixel(last), self.pixel(corner));
            let is_near = (one.0 - other.0).hypot(one.1 - other.1) < TINY;
            if is_near && !is_fill && !is_end {
                continue;
            }
            piece(last, corner);
            last = corner;
        }
    }

    /// Draws a line from one place on the map to another, with what lies far outside the tile cut off first.
    fn line(&self, ink: &mut Ink, from: (f64, f64), to: (f64, f64), width: f32) {
        let (from, to) = (self.pixel(from), self.pixel(to));
        let edge = f64::from(width) / 2.0 + 2.0;
        let Some((from, to)) = cut(
            from,
            to,
            [-edge, -edge, self.size.0 + edge, self.size.1 + edge],
        ) else {
            return;
        };
        ink.line(narrow(from), narrow(to), width);
    }

    /// Adds a side of an outline. What lies above or below the tile adds nothing, and what lies left of it adds as much as a side
    /// straight down its left edge. Cutting it so, before the numbers are made shorter, keeps them exact.
    fn side(&self, ink: &mut Ink, from: (f64, f64), to: (f64, f64)) {
        let (from, to) = (self.pixel(from), self.pixel(to));
        let (width, height) = self.size;
        let Some((from, to)) = cut(from, to, [f64::NEG_INFINITY, 0.0, f64::INFINITY, height])
        else {
            return;
        };
        // Where it crosses the left and the right edge, in order.
        let along = |x: f64| (x - from.0) / (to.0 - from.0);
        let mut parts = [0.0, along(0.0), along(width), 1.0];
        for part in &mut parts[1..3] {
            if !part.is_finite() {
                *part = 0.0;
            }
            *part = part.clamp(0.0, 1.0);
        }
        parts.sort_unstable_by(f64::total_cmp);
        let at = |part: f64| {
            (
                from.0 + (to.0 - from.0) * part,
                from.1 + (to.1 - from.1) * part,
            )
        };
        for pair in parts.windows(2) {
            let (one, other) = (at(pair[0]), at(pair[1]));
            if one == other {
                continue;
            }
            match (one.0 + other.0) / 2.0 {
                middle if middle < 0.0 => ink.side((0.0, narrow(one).1), (0.0, narrow(other).1)),
                middle if middle > width => {}
                _ => ink.side(narrow(one), narrow(other)),
            }
        }
    }
}

fn narrow((x, y): (f64, f64)) -> (f32, f32) {
    (x as f32, y as f32)
}

/// The part of a line from one point to another that lies within the edges west, north, east and south, in that direction.
fn cut(
    from: (f64, f64),
    to: (f64, f64),
    [left, top, right, bottom]: [f64; 4],
) -> Option<((f64, f64), (f64, f64))> {
    let (mut start, mut end) = (0.0_f64, 1.0_f64);
    let along = (to.0 - from.0, to.1 - from.1);
    for (towards, distance) in [
        (-along.0, from.0 - left),
        (along.0, right - from.0),
        (-along.1, from.1 - top),
        (along.1, bottom - from.1),
    ] {
        if towards == 0.0 {
            if distance < 0.0 {
                return None;
            }
            continue;
        }
        let part = distance / towards;
        if towards < 0.0 {
            start = start.max(part);
        } else {
            end = end.min(part);
        }
    }
    let at = |part: f64| (from.0 + along.0 * part, from.1 + along.1 * part);
    (start <= end).then(|| (at(start), at(end)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(features: &[crate::features::Shapes]) -> PlacedFeatures {
        PlacedFeatures::new(Arc::new(Features::from_shapes(None, features)), None, None).unwrap()
    }

    fn style() -> VectorStyle {
        VectorStyle {
            colour: [255, 0, 0],
            width: 2.0,
            size: 6.0,
            fill: 1.0,
        }
    }

    fn area(west: f64, south: f64, east: f64, north: f64) -> Area {
        Area {
            west,
            south,
            east,
            north,
        }
    }

    /// How much of the picture is covered, in pixels.
    fn covered(picture: &Picture) -> f64 {
        let alpha = picture
            .rgba
            .chunks(4)
            .map(|pixel| f64::from(pixel[3]) / 255.0);
        alpha.sum()
    }

    /// A circle of many corners around a place.
    fn circle(centre: (f64, f64), radius: f64, corners: usize) -> Vec<(f64, f64)> {
        (0..=corners)
            .map(|index| {
                let angle = std::f64::consts::TAU * (index % corners) as f64 / corners as f64;
                (
                    centre.0 + radius * angle.cos(),
                    centre.1 + radius * angle.sin(),
                )
            })
            .collect()
    }

    #[test]
    fn a_long_outline_is_filled_as_a_short_one_is() {
        let fill_only = VectorStyle {
            width: 0.0,
            ..style()
        };
        for corners in [64, 100_000] {
            let features = placed(&[vec![(
                ShapeKind::Polygon,
                vec![circle((50.0, 50.0), 40.0, corners)],
            )]]);
            let picture = features
                .draw(&fill_only, area(0.0, 0.0, 100.0, 100.0), 100, 100)
                .unwrap();
            let expected = std::f64::consts::PI * 40.0 * 40.0;
            // Lines of no width still leave a faint trace.
            assert!(
                (covered(&picture) - expected).abs() < expected * 0.01,
                "{corners}: {}",
                covered(&picture)
            );
        }
    }

    /// Tiles are drawn one by one, and together make one picture, also where most of an outline lies outside a tile.
    #[test]
    fn tiles_side_by_side_make_the_whole_picture() {
        let features = placed(&[
            vec![(
                ShapeKind::Polygon,
                vec![
                    circle((40.0, 55.0), 70.0, 5_000),
                    circle((45.0, 50.0), 10.0, 300),
                ],
            )],
            vec![(ShapeKind::Line, vec![circle((60.0, 30.0), 25.0, 2_000)])],
            vec![(
                ShapeKind::Points,
                vec![vec![(49.5, 50.5)], vec![(10.0, 90.0)]],
            )],
        ]);
        let style = VectorStyle {
            fill: 0.5,
            ..style()
        };
        let whole = features
            .draw(&style, area(0.0, 0.0, 100.0, 100.0), 100, 100)
            .unwrap();
        for (left, top) in [(0, 0), (50, 0), (0, 50), (50, 50)] {
            let (west, north) = (left as f64, 100.0 - top as f64);
            let part = features
                .draw(&style, area(west, north - 50.0, west + 50.0, north), 50, 50)
                .unwrap();
            for (index, pixel) in part.rgba.chunks(4).enumerate() {
                let (column, row) = (left + index % 50, top + index / 50);
                let expected = &whole.rgba[(row * 100 + column) * 4..][..4];
                for (found, expected) in pixel.iter().zip(expected) {
                    assert!(
                        found.abs_diff(*expected) <= 1,
                        "at {column}, {row}: {pixel:?} and {expected:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn what_lies_far_beyond_the_tile_is_cut_off_exactly() {
        // A field much larger than the tile, with one side across it: at 50 on the left edge, and at 51 on the right.
        let field = vec![
            (-1e9, -1e9),
            (1e9, -1e9),
            (1e9, 50.0 + 1e7),
            (-1e9, 50.0 - 1e7),
            (-1e9, -1e9),
        ];
        let features = placed(&[vec![(ShapeKind::Polygon, vec![field])]]);
        let fill_only = VectorStyle {
            width: 0.0,
            ..style()
        };
        let picture = features
            .draw(&fill_only, area(0.0, 0.0, 100.0, 100.0), 100, 100)
            .unwrap();
        let alpha = |column: usize, row: usize| picture.rgba[(row * 100 + column) * 4 + 3];
        assert_eq!((alpha(10, 90), alpha(90, 90)), (255, 255));
        assert_eq!((alpha(10, 10), alpha(90, 10)), (0, 0));
        // The side passes through the middle of this pixel.
        assert!(alpha(50, 49).abs_diff(128) <= 2, "{}", alpha(50, 49));
    }

    /// An outline left open would be filled to the right edge of every tile that its box reaches.
    #[test]
    fn an_outline_given_open_is_filled_as_a_closed_one() {
        let triangle = vec![(10.0, 10.0), (20.0, 10.0), (20.0, 20.0)];
        let wide = vec![(ShapeKind::Line, vec![vec![(0.0, 50.0), (100.0, 50.0)]])];
        let features = placed(&[vec![(ShapeKind::Polygon, vec![triangle])], wide]);
        let fill_only = VectorStyle {
            width: 0.0,
            ..style()
        };
        let picture = features
            .draw(&fill_only, area(0.0, 0.0, 100.0, 100.0), 100, 100)
            .unwrap();
        let alpha = |column: usize, row: usize| picture.rgba[(row * 100 + column) * 4 + 3];
        assert_eq!((alpha(17, 87), alpha(13, 83), alpha(60, 85)), (255, 0, 0));
    }

    #[test]
    fn features_of_a_file_without_a_system_are_placed_by_the_assumed_one() {
        let points = [vec![(ShapeKind::Points, vec![vec![(3.0, 45.0)]])]];
        let (degrees, mercator) = (Crs::from_epsg(4326).unwrap(), Crs::from_epsg(3857).unwrap());
        let place = |assumed: Option<&Crs>| {
            let features = Arc::new(Features::from_shapes(None, &points));
            let placed = PlacedFeatures::new(features, assumed, Some(&mercator)).unwrap();
            placed.extent().unwrap().west
        };
        assert_eq!(place(None), 3.0);
        assert!((place(Some(&degrees)) - 333_958.47).abs() < 1.0);
    }

    #[test]
    fn a_single_point_and_a_level_line_are_drawn_and_have_an_extent() {
        let features = placed(&[
            vec![(ShapeKind::Points, vec![vec![(5.0, 5.0)]])],
            vec![(ShapeKind::Line, vec![vec![(2.0, 7.0), (8.0, 7.0)]])],
        ]);
        assert_eq!(features.extent(), Some(area(2.0, 5.0, 8.0, 7.0)));
        let picture = features
            .draw(&style(), area(0.0, 0.0, 10.0, 10.0), 100, 100)
            .unwrap();
        let alpha = |column: usize, row: usize| picture.rgba[(row * 100 + column) * 4 + 3];
        assert_eq!(
            (alpha(50, 50), alpha(50, 30), alpha(20, 30)),
            (255, 255, 255)
        );
        assert_eq!(alpha(50, 80), 0);
    }

    #[test]
    fn features_the_map_cannot_show_are_counted_and_the_others_drawn() {
        let features = Features::from_shapes(
            Some(Crs::from_epsg(4326).unwrap()),
            &[
                vec![(ShapeKind::Points, vec![vec![(3.0, -45.0)]])],
                // Beyond the pole, as a damaged file can have it. PROJ gives even the poles a place.
                vec![(ShapeKind::Points, vec![vec![(0.0, 100.0)]])],
            ],
        );
        let map = Crs::from_epsg(3857).unwrap();
        let placed = PlacedFeatures::new(Arc::new(features), None, Some(&map)).unwrap();
        assert_eq!(placed.missing(), 1);
        let extent = placed.extent().unwrap();
        assert!(
            extent.west.is_finite() && extent.west == extent.east,
            "{extent:?}"
        );
        let around = area(
            extent.west - 50.0,
            extent.south - 50.0,
            extent.west + 50.0,
            extent.south + 50.0,
        );
        let picture = placed.draw(&style(), around, 100, 100).unwrap();
        assert_eq!(picture.rgba[(50 * 100 + 50) * 4 + 3], 255);
    }

    #[test]
    fn many_shapes_are_found_by_where_they_lie() {
        // A grid of short lines, in an order that has nothing to do with where they lie.
        let mut lines: Vec<_> = (0..10_000)
            .map(|index| {
                let (x, y) = (
                    (index * 7919 % 100) as f64,
                    (index * 7919 / 100 % 100) as f64,
                );
                vec![(
                    ShapeKind::Line,
                    vec![vec![(x + 0.2, y + 0.5), (x + 0.8, y + 0.5)]],
                )]
            })
            .collect();
        lines.rotate_left(3);
        let features = placed(&lines);
        let thin = VectorStyle {
            width: 1.0,
            ..style()
        };
        let picture = features
            .draw(&thin, area(10.0, 10.0, 20.0, 20.0), 100, 100)
            .unwrap();
        // Each of the 100 lines in view covers 6 pixels by 1, and its round ends another one.
        let found = covered(&picture);
        assert!((690.0..730.0).contains(&found), "{found}");
    }

    #[test]
    fn a_piece_is_cut_to_the_edges() {
        let edges = [0.0, 0.0, 10.0, 10.0];
        assert_eq!(
            cut((-10.0, 5.0), (20.0, 5.0), edges),
            Some(((0.0, 5.0), (10.0, 5.0)))
        );
        assert_eq!(
            cut((5.0, 20.0), (5.0, 5.0), edges),
            Some(((5.0, 10.0), (5.0, 5.0)))
        );
        assert_eq!(cut((-1.0, -1.0), (-1.0, 20.0), edges), None);
        assert_eq!(
            cut((3.0, 3.0), (3.0, 3.0), edges),
            Some(((3.0, 3.0), (3.0, 3.0)))
        );
    }

    /// Not a test: how long a tile with a million corners takes. `cargo nextest run --release -E 'test(time_)' --run-ignored only --no-capture`
    #[test]
    #[ignore]
    fn time_a_million_corners() {
        // Contours: many long rings near each other.
        let rings: Vec<_> = (0..100)
            .map(|index| {
                vec![(
                    ShapeKind::Line,
                    vec![circle((500.0, 500.0), 5.0 + 4.9 * index as f64, 10_000)],
                )]
            })
            .collect();
        let fields: Vec<_> = (0..100)
            .map(|index| {
                vec![(
                    ShapeKind::Polygon,
                    vec![circle((500.0, 500.0), 5.0 + 4.9 * index as f64, 10_000)],
                )]
            })
            .collect();
        for (name, shapes) in [("lines", rings), ("polygons", fields)] {
            let start = std::time::Instant::now();
            let features = placed(&shapes);
            println!("{name}: placed in {:?}", start.elapsed());
            for (view, side) in [("all", 1000.0), ("a tenth", 100.0), ("a hundredth", 10.0)] {
                let start = std::time::Instant::now();
                let tile = area(450.0, 450.0, 450.0 + side, 450.0 + side);
                let tile = if side == 1000.0 {
                    area(0.0, 0.0, 1000.0, 1000.0)
                } else {
                    tile
                };
                for _ in 0..10 {
                    features.draw(&style(), tile, 256, 256).unwrap();
                }
                println!(
                    "{name}, {view} in a tile of 256 pixels: {:?}",
                    start.elapsed() / 10
                );
            }
        }
    }
}
