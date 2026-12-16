//! Basemaps: map tiles from a web service, drawn under the rasters in the coordinate system of the map.
//!
//! Tiles follow the usual scheme of web maps: Web Mercator, level 0 is the whole world in one tile, and each level has
//! twice as many tiles across and down as the one before, counted from the west and from the north.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use crate::crs::{Conversion, Crs};
use crate::error::{Error, Result};
use crate::picture::Picture;
use crate::placed::Area;

/// Half the width of the world in Web Mercator, in metres.
pub(crate) const HALF: f64 = std::f64::consts::PI * 6_378_137.0;

/// The most tiles for one drawing. Coarser tiles are used beyond it, so that no picture downloads an area in bulk.
pub const MOST_TILES: usize = 300;

/// The finest level a service may have.
pub const FINEST_LEVEL: u8 = 22;

/// The distance in pixels between the points that are converted exactly.
const STEP: usize = 8;

/// The same on a screen, where the part between is straight, and drawn again with every movement.
const SCREEN_STEP: usize = 32;

/// How many levels to go up for a coarser tile, when a tile has not arrived.
const COARSER: u8 = 8;

/// The most characters in the name and in the credit of a service.
const LONGEST_NAME: usize = 100;
const LONGEST_CREDIT: usize = 300;

/// The most bytes in the address of a service.
const LONGEST_URL: usize = 2000;

/// A web service of map tiles.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Service {
    /// The word that names a listed service in projects and on the command line. `None` for one a user added.
    pub key: Option<String>,
    pub name: String,
    /// The address of a tile, with `{z}` for the level, `{x}` for the column and `{y}` for the row.
    pub url: String,
    /// The finest level it has. Finer drawings enlarge its tiles.
    pub finest_level: u8,
    /// To be shown wherever its tiles are.
    pub credit: String,
    /// A page about the service and its terms.
    pub link: Option<String>,
    /// Limits on its use, shown where it is chosen.
    pub terms: Option<String>,
}

/// Names a tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TileNumber {
    pub level: u8,
    /// Counted from the west.
    pub x: u32,
    /// Counted from the north.
    pub y: u32,
}

/// Tiles that have arrived. A tile that is present as `None` is one the service does not have: it is see-through.
#[derive(Debug, Clone, Default)]
pub struct Tiles(HashMap<TileNumber, Option<Arc<Picture>>>);

/// A service placed on a map.
pub struct Basemap {
    service: Service,
    /// From the map to Web Mercator. `None` when the map is in Web Mercator.
    to_mercator: Option<Conversion>,
}

/// A triangle of a tile on a screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub tile: TileNumber,
    pub corners: [Corner; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corner {
    /// Counted from the top left corner of the screen.
    pub at: (f64, f64),
    /// In the tile: from 0, 0 at its top left corner to 1, 1.
    pub in_tile: (f64, f64),
}

impl Service {
    /// The services that the program offers.
    pub fn listed() -> Vec<Service> {
        vec![
            Service {
                key: Some("openstreetmap".into()),
                name: "OpenStreetMap".into(),
                url: "https://tile.openstreetmap.org/{z}/{x}/{y}.png".into(),
                finest_level: 19,
                credit: "© OpenStreetMap contributors".into(),
                link: Some("https://www.openstreetmap.org/copyright".into()),
                terms: None,
            },
            // Its pixels are 10 m, as large as those of level 14 at the equator. Finer levels would only be enlarged.
            Service {
                key: Some("sentinel-2-cloudless".into()),
                name: "Sentinel-2 cloudless 2025".into(),
                url: "https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless-2025_3857/default/g/{z}/{y}/{x}.jpg"
                    .into(),
                finest_level: 15,
                credit: "EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified \
                         Copernicus Sentinel data 2025)"
                    .into(),
                link: Some("https://cloudless.eox.at".into()),
                terms: Some("non-commercial use only (CC BY-NC-SA 4.0)".into()),
            },
        ]
    }

    /// The listed service that a word names.
    pub fn find(key: &str) -> Option<Service> {
        Self::listed()
            .into_iter()
            .find(|service| service.key.as_deref() == Some(key))
    }

    /// A service that a user names by its address. Only HTTP and HTTPS are allowed, and the address must say where
    /// the level, column and row go.
    pub fn own(name: &str, url: &str, finest_level: u8, credit: &str) -> Result<Service> {
        Service::checked(name, url, finest_level, credit, true)
    }

    /// A service that a user added, as a project keeps it: its address can lack what followed `?`, so where the level,
    /// column and row go is not checked. It is not to be downloaded from.
    pub(crate) fn kept(name: &str, url: &str, finest_level: u8, credit: &str) -> Result<Service> {
        Service::checked(name, url, finest_level, credit, false)
    }

    fn checked(
        name: &str,
        url: &str,
        finest_level: u8,
        credit: &str,
        is_whole: bool,
    ) -> Result<Service> {
        let (name, credit) = (name.trim(), credit.trim());
        let has_control = |text: &str| text.chars().any(char::is_control);
        if name.is_empty() || name.chars().count() > LONGEST_NAME || has_control(name) {
            return Err(Error::new(format!(
                "a service needs a name of 1 to {LONGEST_NAME} characters, without control characters"
            )));
        }
        if credit.chars().count() > LONGEST_CREDIT || has_control(credit) {
            return Err(Error::new(format!(
                "the credit of a service has at most {LONGEST_CREDIT} characters, without control characters"
            )));
        }
        if finest_level > FINEST_LEVEL {
            return Err(Error::new(format!(
                "the finest level of a service is at most {FINEST_LEVEL}"
            )));
        }
        check_url(url, is_whole)?;
        Ok(Service {
            key: None,
            name: name.to_owned(),
            url: url.to_owned(),
            finest_level,
            credit: credit.to_owned(),
            link: None,
            terms: None,
        })
    }

    /// The address of a tile.
    pub fn tile_url(&self, tile: TileNumber) -> String {
        self.url
            .replace("{z}", &tile.level.to_string())
            .replace("{x}", &tile.x.to_string())
            .replace("{y}", &tile.y.to_string())
    }

    /// The address without what follows `?`, which can hold a key: what a project keeps of a service a user added.
    pub fn address(&self) -> &str {
        self.url.split('?').next().unwrap_or_default()
    }

    /// Whether both are the same service, perhaps with another key.
    pub fn is_same(&self, other: &Service) -> bool {
        let about = |it: &Service| (it.key.clone(), it.name.clone(), it.address().to_owned());
        about(self) == about(other)
    }
}

fn check_url(url: &str, is_whole: bool) -> Result<()> {
    let wrong = |why: &str| Err(Error::new(format!("the address of a service {why}")));
    if url.len() > LONGEST_URL {
        return wrong(&format!("has at most {LONGEST_URL} characters"));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return wrong("cannot hold spaces or control characters");
    }
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return wrong("starts with https:// or http://");
    }
    for part in ["{z}", "{x}", "{y}"] {
        if is_whole && !url.contains(part) {
            return wrong("needs {z}, {x} and {y}, where the level, column and row of a tile go");
        }
    }
    let filled = url
        .replace("{z}", "0")
        .replace("{x}", "0")
        .replace("{y}", "0");
    if filled.contains(['{', '}']) {
        return wrong("can only hold {z}, {x} and {y} between braces");
    }
    let Ok(uri) = filled.parse::<ureq::http::Uri>() else {
        return wrong("is not one that can be read");
    };
    if uri.host().is_none_or(str::is_empty) {
        return wrong("names no computer");
    }
    if uri.authority().is_some_and(|it| it.as_str().contains('@')) {
        // It would get into every project with the service.
        return wrong("cannot hold a user name or a password");
    }
    Ok(())
}

impl TileNumber {
    /// The part of the world it covers, in Web Mercator.
    pub fn area(&self) -> Area {
        let side = 2.0 * HALF / f64::from(1_u32 << self.level);
        Area {
            west: -HALF + f64::from(self.x) * side,
            east: -HALF + f64::from(self.x + 1) * side,
            north: HALF - f64::from(self.y) * side,
            south: HALF - f64::from(self.y + 1) * side,
        }
    }

    /// The tile of a coarser level that holds this one.
    pub fn above(&self, levels: u8) -> TileNumber {
        TileNumber {
            level: self.level - levels,
            x: self.x >> levels,
            y: self.y >> levels,
        }
    }
}

impl Tiles {
    pub fn insert(&mut self, tile: TileNumber, picture: Option<Arc<Picture>>) {
        self.0.insert(tile, picture);
    }

    /// `None` when it has not arrived, `Some(None)` when the service has no such tile.
    pub fn get(&self, tile: TileNumber) -> Option<Option<&Arc<Picture>>> {
        self.0.get(&tile).map(Option::as_ref)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Points of a drawing every `step` pixels, in Web Mercator.
struct Net {
    points: Vec<(f64, f64)>,
    columns: usize,
    step: usize,
}

impl Net {
    fn corners(&self, column: usize, row: usize) -> Option<[(f64, f64); 4]> {
        let at = |column: usize, row: usize| self.points[row * self.columns + column];
        let corners = [
            at(column, row),
            at(column + 1, row),
            at(column, row + 1),
            at(column + 1, row + 1),
        ];
        let is_real = corners.iter().all(|(x, y)| x.is_finite() && y.is_finite());
        is_real.then_some(corners)
    }

    /// The corners counted in tiles. Those of a cell across the 180th meridian go on to the east of the world, where it
    /// begins again. `None` for a cell that has no place in one piece.
    fn places(&self, (column, row): (usize, usize), count: f64) -> Option<[(f64, f64); 4]> {
        let mut places = self.corners(column, row)?.map(|point| global(point, count));
        let width = |places: &[(f64, f64); 4]| {
            let xs = places.map(|(x, _)| x);
            xs.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                - xs.iter().copied().fold(f64::INFINITY, f64::min)
        };
        if width(&places) > count / 2.0 {
            for (x, _) in &mut places {
                *x = x.rem_euclid(count);
                if *x < count / 2.0 {
                    *x += count;
                }
            }
        }
        (width(&places) <= count / 2.0).then_some(places)
    }

    fn cells(&self) -> impl Iterator<Item = (usize, usize)> + use<'_> {
        let rows = self.points.len() / self.columns - 1;
        (0..rows).flat_map(|row| (0..self.columns - 1).map(move |column| (column, row)))
    }
}

impl Basemap {
    pub fn new(service: Service, map: &Crs) -> Result<Basemap> {
        let mercator = Crs::from_epsg(3857)?;
        Ok(Basemap {
            service,
            to_mercator: Conversion::between(map, &mercator)?,
        })
    }

    pub fn service(&self) -> &Service {
        &self.service
    }

    /// The level of tiles for a drawing: the one whose pixels are as large as those drawn or a little smaller, as long
    /// as no more than [`MOST_TILES`] are needed. `None` when no part of the area lies in the world of the tiles.
    pub fn level(&self, area: Area, width: usize, height: usize) -> Option<u8> {
        let net = self.net(area, width, height, STEP)?;
        self.level_of(&net, |wanted| (wanted - 0.05).ceil())
    }

    /// The level of tiles for a screen: the one whose pixels are closest to those of the screen, so that the writing on
    /// a map can be read.
    pub fn screen_level(&self, area: Area, width: usize, height: usize) -> Option<u8> {
        let net = self.net(area, width, height, SCREEN_STEP)?;
        self.level_of(&net, f64::round)
    }

    fn level_of(&self, net: &Net, choose: impl Fn(f64) -> f64) -> Option<u8> {
        let mut sizes: Vec<f64> = net
            .cells()
            .filter_map(|(column, row)| net.corners(column, row))
            .map(|[top_left, top_right, bottom_left, _]| {
                let across = (top_right.0 - top_left.0, top_right.1 - top_left.1);
                let down = (bottom_left.0 - top_left.0, bottom_left.1 - top_left.1);
                (across.0 * down.1 - across.1 * down.0).abs().sqrt() / net.step as f64
            })
            .filter(|size| size.is_finite() && *size > 0.0)
            .collect();
        if sizes.is_empty() {
            return None;
        }
        let middle = sizes.len() / 2;
        let size = *sizes.select_nth_unstable_by(middle, f64::total_cmp).1;
        // Tiles of level 0 have 256 pixels across the world.
        let wanted = choose((2.0 * HALF / (256.0 * size)).log2());
        let mut level = wanted.clamp(0.0, f64::from(self.service.finest_level)) as u8;
        while level > 0 && tiles_in(net, level, MOST_TILES).is_none() {
            level -= 1;
        }
        Some(level)
    }

    /// The tiles of a level that a drawing shows, at most [`MOST_TILES`].
    pub fn needed(&self, area: Area, width: usize, height: usize, level: u8) -> Vec<TileNumber> {
        let Some(net) = self.net(area, width, height, STEP) else {
            return Vec::new();
        };
        let tiles = tiles_in(&net, level, MOST_TILES).unwrap_or_default();
        tiles.into_iter().collect()
    }

    /// Where the tiles of a level lie on a screen that shows part of the map, as triangles for a graphics card to draw.
    /// They cover the screen without overlapping, where there are tiles, and may reach over its edges.
    pub fn pieces(&self, area: Area, width: usize, height: usize, level: u8) -> Vec<Piece> {
        let Some(net) = self.net(area, width, height, SCREEN_STEP) else {
            return Vec::new();
        };
        let count = f64::from(1_u32 << level);
        let mut pieces = Vec::new();
        for (column, row) in net.cells() {
            let Some(places) = net.places((column, row), count) else {
                continue;
            };
            let Some(tiles) = Span::of(&places, count).filter(|span| span.len() <= MOST_TILES)
            else {
                continue;
            };
            let at = |right: usize, down: usize| {
                let pixel = |index: usize| (index * SCREEN_STEP) as f64;
                (pixel(column + right), pixel(row + down))
            };
            let [top_left, top_right, bottom_left, bottom_right] = [
                (at(0, 0), places[0]),
                (at(1, 0), places[1]),
                (at(0, 1), places[2]),
                (at(1, 1), places[3]),
            ];
            for triangle in [
                [top_left, top_right, bottom_left],
                [top_right, bottom_right, bottom_left],
            ] {
                for (x, y) in tiles.tiles() {
                    let inside = cut_to_tile(&triangle, (x as f64, y as f64));
                    let tile = TileNumber {
                        level,
                        x: x.rem_euclid(count as i64) as u32,
                        y: y as u32,
                    };
                    let corner = |index: usize| {
                        let (at, place) = inside[index];
                        let part = |place: f64, first: i64| (place - first as f64).clamp(0.0, 1.0);
                        Corner {
                            at,
                            in_tile: (part(place.0, x), part(place.1, y)),
                        }
                    };
                    pieces.extend((2..inside.len()).map(|last| Piece {
                        tile,
                        corners: [corner(0), corner(last - 1), corner(last)],
                    }));
                }
            }
        }
        pieces
    }

    /// Draws part of the map from the tiles of a level, each pixel with the nearest pixel of a tile. Where a tile has not
    /// arrived, a coarser one is used if it has; otherwise the pixel is see-through.
    pub fn draw(
        &self,
        area: Area,
        width: usize,
        height: usize,
        level: u8,
        tiles: &Tiles,
    ) -> Result<Picture> {
        let pixels = width.checked_mul(height).filter(|&pixels| pixels > 0);
        if pixels.is_none() || !(area.width() > 0.0 && area.height() > 0.0) {
            return Err(Error::new(format!(
                "cannot draw {width} x {height} pixels of a basemap"
            )));
        }
        let mut picture = Picture {
            width,
            height,
            rgba: vec![0; width * height * 4],
        };
        let Some(net) = self.net(area, width, height, STEP) else {
            return Ok(picture);
        };
        let count = f64::from(1_u32 << level);
        let to = picture.rgba.as_chunks_mut::<4>().0;
        for (column, row) in net.cells() {
            let Some(places) = net.places((column, row), count) else {
                continue;
            };
            for y in row * STEP..((row + 1) * STEP).min(height) {
                let down = (y - row * STEP) as f64 + 0.5;
                for x in column * STEP..((column + 1) * STEP).min(width) {
                    let across = (x - column * STEP) as f64 + 0.5;
                    let place = between(places, across / STEP as f64, down / STEP as f64);
                    if let Some(colour) = colour_at(place, level, count, tiles) {
                        to[y * width + x] = colour;
                    }
                }
            }
        }
        Ok(picture)
    }

    /// `None` when no point of the area can be converted.
    fn net(&self, area: Area, width: usize, height: usize, step: usize) -> Option<Net> {
        if width == 0 || height == 0 {
            return None;
        }
        let (columns, rows) = (width.div_ceil(step) + 1, height.div_ceil(step) + 1);
        let mut points: Vec<_> = (0..rows)
            .flat_map(|row| (0..columns).map(move |column| (column, row)))
            .map(|(column, row)| {
                (
                    area.west + area.width() * (column * step) as f64 / width as f64,
                    area.north - area.height() * (row * step) as f64 / height as f64,
                )
            })
            .collect();
        if let Some(conversion) = &self.to_mercator {
            conversion.convert(&mut points);
        }
        let is_any_real = points.iter().any(|(x, y)| x.is_finite() && y.is_finite());
        is_any_real.then_some(Net {
            points,
            columns,
            step,
        })
    }
}

/// The tiles that a cell of a net may touch, the last ones included. Columns go on beyond the world.
struct Span {
    columns: (i64, i64),
    rows: (i64, i64),
}

impl Span {
    /// `None` when the cell lies north or south of all tiles.
    fn of(places: &[(f64, f64); 4], count: f64) -> Option<Span> {
        let (mut west, mut east) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut north, mut south) = (f64::INFINITY, f64::NEG_INFINITY);
        for &(x, y) in places {
            (west, east) = (west.min(x), east.max(x));
            (north, south) = (north.min(y), south.max(y));
        }
        let span = Span {
            columns: (west.floor() as i64, east.floor() as i64),
            rows: (
                north.max(0.0).floor() as i64,
                south.min(count - 1.0).floor() as i64,
            ),
        };
        (span.rows.0 <= span.rows.1).then_some(span)
    }

    fn len(&self) -> usize {
        let length = |(first, last): (i64, i64)| last.abs_diff(first) as usize + 1;
        length(self.columns).saturating_mul(length(self.rows))
    }

    fn tiles(&self) -> impl Iterator<Item = (i64, i64)> + use<> {
        let (columns, rows) = (self.columns, self.rows);
        (rows.0..=rows.1).flat_map(move |y| (columns.0..=columns.1).map(move |x| (x, y)))
    }
}

/// `None` when there are more than `most`.
fn tiles_in(net: &Net, level: u8, most: usize) -> Option<BTreeSet<TileNumber>> {
    let count = f64::from(1_u32 << level);
    let mut tiles = BTreeSet::new();
    let spans = net
        .cells()
        .filter_map(|cell| Span::of(&net.places(cell, count)?, count));
    for span in spans {
        for (x, y) in span.tiles() {
            tiles.insert(TileNumber {
                level,
                x: x.rem_euclid(count as i64) as u32,
                y: y as u32,
            });
            if tiles.len() > most {
                return None;
            }
        }
    }
    Some(tiles)
}

/// A corner of a shape: where it lies on the screen, and where that is, counted in tiles.
type Place = ((f64, f64), (f64, f64));

/// The part of a triangle that lies in the tile whose top left corner is at `x`, `y`.
fn cut_to_tile(triangle: &[Place; 3], (x, y): (f64, f64)) -> Vec<Place> {
    let mut shape = triangle.to_vec();
    for (edge, is_across, keeps_larger) in [
        (x, true, true),
        (x + 1.0, true, false),
        (y, false, true),
        (y + 1.0, false, false),
    ] {
        let along = |place: &Place| if is_across { place.1.0 } else { place.1.1 };
        let is_inside = |place: &Place| match keeps_larger {
            true => along(place) >= edge,
            false => along(place) <= edge,
        };
        let mut cut = Vec::with_capacity(shape.len() + 1);
        for (index, &from) in shape.iter().enumerate() {
            let to = shape[(index + 1) % shape.len()];
            if is_inside(&from) {
                cut.push(from);
            }
            if is_inside(&from) != is_inside(&to) {
                // From the same end for both triangles at a side, or rounding leaves a gap between them.
                let (one, other) = if along(&from) < along(&to) {
                    (from, to)
                } else {
                    (to, from)
                };
                let part = (edge - along(&one)) / (along(&other) - along(&one));
                let between = |one: f64, other: f64| one + (other - one) * part;
                let pair = |one: (f64, f64), other: (f64, f64)| {
                    (between(one.0, other.0), between(one.1, other.1))
                };
                let mut place = (pair(one.0, other.0), pair(one.1, other.1));
                match is_across {
                    true => place.1.0 = edge,
                    false => place.1.1 = edge,
                }
                cut.push(place);
            }
        }
        shape = cut;
    }
    shape
}

/// A place in Web Mercator, counted in tiles of a level with `count` tiles across, from the north west corner.
fn global((x, y): (f64, f64), count: f64) -> (f64, f64) {
    (
        (x + HALF) / (2.0 * HALF) * count,
        (HALF - y) / (2.0 * HALF) * count,
    )
}

/// The place `across` and `down` of the way between four corners.
fn between(corners: [(f64, f64); 4], across: f64, down: f64) -> (f64, f64) {
    let [top_left, top_right, bottom_left, bottom_right] = corners;
    let top = (
        top_left.0 + (top_right.0 - top_left.0) * across,
        top_left.1 + (top_right.1 - top_left.1) * across,
    );
    let bottom = (
        bottom_left.0 + (bottom_right.0 - bottom_left.0) * across,
        bottom_left.1 + (bottom_right.1 - bottom_left.1) * across,
    );
    (
        top.0 + (bottom.0 - top.0) * down,
        top.1 + (bottom.1 - top.1) * down,
    )
}

fn colour_at((x, y): (f64, f64), level: u8, count: f64, tiles: &Tiles) -> Option<[u8; 4]> {
    if !(0.0..count).contains(&y) {
        return None;
    }
    let x = x.rem_euclid(count);
    let tile = TileNumber {
        level,
        x: (x.floor() as u32).min(count as u32 - 1),
        y: (y.floor() as u32).min(count as u32 - 1),
    };
    for up in 0..=COARSER.min(level) {
        let above = tile.above(up);
        match tiles.get(above) {
            None => continue,
            Some(None) => return None,
            Some(Some(picture)) => {
                let scale = f64::from(1_u32 << up);
                let inside = |place: f64, first: u32, side: usize| {
                    let part = place / scale - f64::from(first);
                    ((part * side as f64) as usize).min(side - 1)
                };
                let column = inside(x, above.x, picture.width);
                let row = inside(y, above.y, picture.height);
                let at = (row * picture.width + column) * 4;
                let pixel = picture.rgba.get(at..at + 4)?;
                return Some([pixel[0], pixel[1], pixel[2], pixel[3]]);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_of_a_user_needs_an_address_that_says_where_each_tile_is() {
        let own = |url: &str| Service::own("Mine", url, 19, "© me");
        let service = own("https://tiles.example.org/{z}/{x}/{y}.png?key=secret").unwrap();
        assert_eq!(
            service.address(),
            "https://tiles.example.org/{z}/{x}/{y}.png"
        );
        let tile = TileNumber {
            level: 3,
            x: 4,
            y: 5,
        };
        assert_eq!(
            service.tile_url(tile),
            "https://tiles.example.org/3/4/5.png?key=secret"
        );
        assert!(own("HTTP://tiles.example.org/{z}/{y}/{x}.jpg").is_ok());
        for (url, why) in [
            ("file:///c/tiles/{z}/{x}/{y}.png", "starts with https"),
            (
                "ftp://tiles.example.org/{z}/{x}/{y}.png",
                "starts with https",
            ),
            (
                "https://tiles.example.org/{z}/{x}.png",
                "needs {z}, {x} and {y}",
            ),
            (
                "https://{s}.tiles.example.org/{z}/{x}/{y}.png",
                "between braces",
            ),
            ("https://tiles.example.org/{z}/{x}/{y} .png", "spaces"),
            ("https:///{z}/{x}/{y}.png", "is not one that can be read"),
            ("https://:443/{z}/{x}/{y}.png", "names no computer"),
            (
                "https://me:secret@tiles.example.org/{z}/{x}/{y}.png",
                "a user name or a password",
            ),
        ] {
            let error = own(url).unwrap_err().to_string();
            assert!(error.contains(why), "{url}: {error}");
        }
        assert!(
            own(&format!(
                "https://a.org/{{z}}/{{x}}/{{y}}{}",
                "a".repeat(2000)
            ))
            .is_err()
        );
        assert!(Service::own("", "https://a.org/{z}/{x}/{y}", 19, "").is_err());
        assert!(Service::own("Mine\u{1b}[2J", "https://a.org/{z}/{x}/{y}", 19, "").is_err());
        assert!(Service::own("Mine", "https://a.org/{z}/{x}/{y}", 23, "").is_err());
    }

    #[test]
    fn listed_services_are_found_by_their_word_and_are_well_formed() {
        for service in Service::listed() {
            let key = service.key.clone().unwrap();
            assert_eq!(Service::find(&key), Some(service.clone()));
            let own = Service::own(
                &service.name,
                &service.url,
                service.finest_level,
                &service.credit,
            );
            assert!(own.is_ok(), "{key}: {own:?}");
            assert!(service.url.starts_with("https://"), "{key}");
            assert!(!service.credit.is_empty(), "{key}");
        }
        assert_eq!(Service::find("esri"), None);
    }
}
