//! What has been drawn of the layers, and what is to be drawn next.

use std::collections::HashMap;

use eframe::egui::{self, Color32, Painter, Pos2, Rect, Stroke, TextureHandle, pos2};
use geotiffy_core::{Area, LayerId};

use super::reader::{Drawn, TILE, TileKey, Version, Wanted};
use super::view::View;

/// Pictures kept in the memory of the graphics card, of 1 MB each. Those in view always are.
const MOST_KEPT: usize = 512;

/// When more tiles than this would be in view, they are drawn at half the resolution, and so on.
const MOST_IN_VIEW: u64 = 400;

/// Pictures handed to the graphics card in one frame. More would make the window stutter.
const MOST_TAKEN_AT_ONCE: usize = 24;

/// How far to look for a coarser tile to show while a sharp one is being drawn.
const COARSER: i32 = 8;

/// Divides the map into tiles. A pixel of a tile of level 0 is `unit` wide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Division {
    /// The top left corner of tile 0, 0 on every level.
    pub corner: (f64, f64),
    pub unit: f64,
}

impl Division {
    fn side(&self, level: i32) -> f64 {
        self.unit * TILE as f64 * 2_f64.powi(level)
    }

    /// The level whose pixels are as large as those of the window, or somewhat smaller.
    fn level(&self, pixel: f64) -> i32 {
        ((pixel / self.unit).log2() + 0.001).floor() as i32
    }

    fn area(&self, level: i32, x: i64, y: i64) -> Area {
        let side = self.side(level);
        Area {
            west: self.corner.0 + x as f64 * side,
            east: self.corner.0 + (x + 1) as f64 * side,
            north: self.corner.1 - y as f64 * side,
            south: self.corner.1 - (y + 1) as f64 * side,
        }
    }

    fn seen(&self, level: i32, extent: &Area, view: &Area) -> Option<Span> {
        let west = extent.west.max(view.west);
        let east = extent.east.min(view.east);
        let north = extent.north.min(view.north);
        let south = extent.south.max(view.south);
        if !(west < east && south < north) {
            return None;
        }
        let side = self.side(level);
        let index = |distance: f64| (distance / side).floor() as i64;
        Some(Span {
            x: (index(west - self.corner.0), index(east - self.corner.0)),
            y: (index(self.corner.1 - north), index(self.corner.1 - south)),
        })
    }
}

/// The first and the last tile in each direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    x: (i64, i64),
    y: (i64, i64),
}

impl Span {
    fn count(&self) -> u64 {
        let length = |(first, last): (i64, i64)| last.abs_diff(first).saturating_add(1);
        length(self.x).saturating_mul(length(self.y))
    }
}

/// A layer as the map shows it.
pub struct Seen {
    pub layer: LayerId,
    pub extent: Area,
    pub opacity: f32,
    /// Of the source the layer is drawn from now.
    pub version: Version,
    /// Basemaps between this layer and the one below it, as they are drawn.
    pub under: Vec<egui::Shape>,
    /// The part of the window in which it is seen, when that is not all.
    pub part: Option<Rect>,
}

#[derive(Default)]
pub struct Tiles {
    kept: HashMap<TileKey, Tile>,
    frame: u64,
}

struct Tile {
    version: Version,
    picture: Content,
    last_seen: u64,
}

enum Content {
    Picture(TextureHandle),
    /// Nothing but pixels without data.
    Empty,
    Unreadable,
}

/// What became of the tiles that were drawn since the last frame.
#[derive(Default)]
pub struct News {
    pub problems: Vec<(LayerId, String)>,
    /// More are waiting for the next frame.
    pub has_more: bool,
}

impl Tiles {
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.kept.len()
    }

    /// How many tiles of a layer hold something that was drawn.
    #[cfg(test)]
    pub fn pictures(&self, layer: LayerId) -> usize {
        let of_layer = self.kept.iter().filter(|(key, _)| key.layer == layer);
        of_layer
            .filter(|(_, tile)| matches!(tile.picture, Content::Picture(_)))
            .count()
    }

    pub fn clear(&mut self) {
        self.kept.clear();
    }

    pub fn remove(&mut self, layer: LayerId) {
        self.kept.retain(|key, _| key.layer != layer);
    }

    /// Takes drawn tiles in. `version` says which source a layer is drawn from now, if it still exists.
    pub fn take(
        &mut self,
        context: &egui::Context,
        mut next: impl FnMut() -> Option<Drawn>,
        version: impl Fn(LayerId) -> Option<Version>,
    ) -> News {
        let mut news = News::default();
        for _ in 0..MOST_TAKEN_AT_ONCE {
            let Some(drawn) = next() else {
                return news;
            };
            // Drawn from a source that has been replaced, perhaps in another coordinate system.
            if version(drawn.key.layer).is_none_or(|now| now.file != drawn.version.file) {
                continue;
            }
            // A style that has changed again meanwhile is still newer than what is seen. Without it nothing would move while
            // the user drags a slider.
            let is_late = |tile: &Tile| {
                tile.version.file == drawn.version.file && tile.version.style > drawn.version.style
            };
            if self.kept.get(&drawn.key).is_some_and(is_late) {
                continue;
            }
            let picture = match drawn.result {
                Err(message) => {
                    news.problems.push((drawn.key.layer, message));
                    Content::Unreadable
                }
                Ok(picture) if picture.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0) => {
                    Content::Empty
                }
                Ok(picture) => {
                    let size = [picture.width, picture.height];
                    let image = egui::ColorImage::from_rgba_unmultiplied(size, &picture.rgba);
                    // Enlarged pixels stay sharp: each one is a measurement. Lines stay smooth.
                    let options = match drawn.is_smooth {
                        true => egui::TextureOptions::LINEAR,
                        false => egui::TextureOptions {
                            magnification: egui::TextureFilter::Nearest,
                            ..egui::TextureOptions::LINEAR
                        },
                    };
                    Content::Picture(context.load_texture("tile", image, options))
                }
            };
            let tile = Tile {
                version: drawn.version,
                picture,
                last_seen: self.frame,
            };
            self.kept.insert(drawn.key, tile);
        }
        news.has_more = true;
        news
    }

    /// Draws the layers, given from the bottom up, and returns the tiles that are missing, the most urgent first.
    pub fn draw(
        &mut self,
        painter: &Painter,
        window: Rect,
        view: View,
        division: Division,
        layers: &[Seen],
    ) -> Vec<Wanted> {
        self.frame += 1;
        let area = view.area(window);
        let mut level = division.level(view.scale / f64::from(painter.pixels_per_point()));
        let spans = |level: i32| -> Vec<Option<Span>> {
            let span = |seen: &Seen| division.seen(level, &seen.extent, &area);
            layers.iter().map(span).collect()
        };
        let in_view = |level: i32| spans(level).iter().flatten().map(Span::count).sum::<u64>();
        while in_view(level) > MOST_IN_VIEW.max(layers.len() as u64 * 4) {
            level += 1;
        }

        let mut wanted = Vec::new();
        for (seen, span) in layers.iter().zip(spans(level)) {
            painter.extend(seen.under.iter().cloned());
            let Some(span) = span else {
                continue;
            };
            let tint = Color32::from_white_alpha((seen.opacity * 255.0).round() as u8);
            // The tiles outside are asked for all the same, so that they are there when the part changes.
            let painter = match seen.part {
                Some(part) => &painter.with_clip_rect(part.intersect(painter.clip_rect())),
                None => painter,
            };
            for y in span.y.0..=span.y.1 {
                for x in span.x.0..=span.x.1 {
                    let key = TileKey {
                        layer: seen.layer,
                        level,
                        x,
                        y,
                    };
                    let place = on_pixels(painter, window, view, &division.area(level, x, y));
                    let found = self.draw_best(painter, window, view, division, key, place, tint);
                    if found != Some(seen.version) {
                        // First what cannot be seen at all, and from the middle outwards.
                        let distance = (place.center() - window.center()).length();
                        let area = division.area(level, x, y);
                        wanted.push((found.is_some(), distance, Wanted { key, area }));
                    }
                }
            }
        }
        wanted.sort_by(|one, other| {
            (one.0, one.1)
                .partial_cmp(&(other.0, other.1))
                .expect("no NaN")
        });
        self.forget_oldest();
        wanted.into_iter().map(|(_, _, wanted)| wanted).collect()
    }

    /// Draws a tile, or else a part of a coarser one, or finer ones in its place. Never two over each other, which would
    /// show when the layer is half see-through. Returns the version of the source that the tile itself was drawn from,
    /// or `None` when it has not been drawn yet.
    #[expect(clippy::too_many_arguments)]
    fn draw_best(
        &mut self,
        painter: &Painter,
        window: Rect,
        view: View,
        division: Division,
        key: TileKey,
        place: Rect,
        tint: Color32,
    ) -> Option<Version> {
        if let Some(tile) = self.kept.get_mut(&key) {
            tile.last_seen = self.frame;
            tile.draw(painter, place, WHOLE, tint);
            return Some(tile.version);
        }
        for up in 1..=COARSER {
            let coarser = TileKey {
                level: key.level + up,
                x: key.x >> up,
                y: key.y >> up,
                ..key
            };
            if let Some(tile) = self.kept.get_mut(&coarser) {
                tile.last_seen = self.frame;
                let part = 1.0 / (1_u32 << up) as f32;
                let inside = |index: i64| (index & ((1 << up) - 1)) as f32 * part;
                let (x, y) = (inside(key.x), inside(key.y));
                let part = Rect::from_min_max(pos2(x, y), pos2(x + part, y + part));
                tile.draw(painter, place, part, tint);
                return None;
            }
        }
        for down in 1..=2 {
            let across = 1 << down;
            let mut is_any = false;
            for (x, y) in (0..across).flat_map(|y| (0..across).map(move |x| (x, y))) {
                let finer = TileKey {
                    level: key.level - down,
                    x: key.x * across + x,
                    y: key.y * across + y,
                    ..key
                };
                if let Some(tile) = self.kept.get_mut(&finer) {
                    tile.last_seen = self.frame;
                    let area = division.area(finer.level, finer.x, finer.y);
                    tile.draw(
                        painter,
                        on_pixels(painter, window, view, &area),
                        WHOLE,
                        tint,
                    );
                    is_any = true;
                }
            }
            if is_any {
                break;
            }
        }
        None
    }

    fn forget_oldest(&mut self) {
        if self.kept.len() <= MOST_KEPT {
            return;
        }
        let mut seen: Vec<u64> = self.kept.values().map(|tile| tile.last_seen).collect();
        let too_many = seen.len() - MOST_KEPT;
        let oldest_kept = *seen.select_nth_unstable(too_many).1;
        let frame = self.frame;
        self.kept
            .retain(|_, tile| tile.last_seen >= oldest_kept.min(frame));
    }
}

const WHOLE: Rect = Rect {
    min: Pos2::ZERO,
    max: pos2(1.0, 1.0),
};

impl Tile {
    fn draw(&self, painter: &Painter, place: Rect, part: Rect, tint: Color32) {
        match &self.picture {
            Content::Picture(texture) => {
                painter.image(texture.id(), place, part, tint);
            }
            Content::Empty => {}
            Content::Unreadable => {
                let red = Color32::from_rgb(200, 60, 60);
                painter.rect_filled(place, 0.0, red.gamma_multiply(0.25));
                let stroke = Stroke::new(1.0, red);
                painter.line_segment([place.left_top(), place.right_bottom()], stroke);
                painter.line_segment([place.right_top(), place.left_bottom()], stroke);
            }
        }
    }
}

/// Where an area lies in the window, with its edges between two pixels of the screen: neighbours neither overlap nor
/// leave a gap.
fn on_pixels(painter: &Painter, window: Rect, view: View, area: &Area) -> Rect {
    let pixels = painter.pixels_per_point();
    let round = |point: Pos2| {
        pos2(
            (point.x * pixels).round() / pixels,
            (point.y * pixels).round() / pixels,
        )
    };
    Rect::from_min_max(
        round(view.to_window(window, (area.west, area.north))),
        round(view.to_window(window, (area.east, area.south))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIVISION: Division = Division {
        corner: (500_000.0, 4_983_000.0),
        unit: 10.0,
    };

    #[test]
    fn at_the_size_of_a_pixel_tiles_are_not_resized() {
        assert_eq!(DIVISION.level(10.0), 0);
        assert_eq!(DIVISION.level(9.999_999), 0);
        assert_eq!(DIVISION.level(19.0), 0);
        assert_eq!(DIVISION.level(20.0), 1);
        assert_eq!(DIVISION.level(4.0), -2);
    }

    /// Otherwise nothing would change while the user drags a slider, and a slow thread could bring back an old style.
    #[test]
    fn a_tile_is_replaced_by_one_in_a_newer_style_only() {
        use geotiffy_core::{LayerData, Map, Picture, Raster, RasterLayer};

        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("map.tif");
        test_files::write(&file, "ZSTD");
        let raster = Raster::open(&file).unwrap();
        let (info, style) = (raster.info().clone(), raster.first_style().unwrap());
        let data = LayerData::Raster(Box::new(RasterLayer { info, style }));
        let layer = Map::default().add("map", data);
        let key = TileKey {
            layer,
            level: 0,
            x: 0,
            y: 0,
        };
        let context = egui::Context::default();
        let mut tiles = Tiles::default();
        let now = Version { file: 2, style: 9 };
        let mut take = |file, style| {
            let picture = Picture {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            };
            let mut drawn = Some(Drawn {
                key,
                version: Version { file, style },
                result: Ok(picture),
                is_smooth: false,
            });
            tiles.take(&context, || drawn.take(), |_| Some(now));
            tiles.kept.get(&key).map(|tile| tile.version.style)
        };
        assert_eq!(take(1, 1), None, "from the file before");
        assert_eq!(take(2, 5), Some(5));
        assert_eq!(take(2, 7), Some(7));
        assert_eq!(take(2, 6), Some(7));
        assert_eq!(take(2, 9), Some(9));
    }

    #[test]
    fn only_tiles_with_a_part_in_view_are_wanted() {
        let extent = Area {
            west: 500_000.0,
            south: 4_900_000.0,
            east: 600_000.0,
            north: 4_983_000.0,
        };
        let view = Area {
            west: 400_000.0,
            south: 4_970_000.0,
            east: 506_000.0,
            north: 5_000_000.0,
        };
        let span = DIVISION.seen(0, &extent, &view).unwrap();
        assert_eq!((span.x, span.y), ((0, 1), (0, 2)));
        assert_eq!(span.count(), 6);
        let elsewhere = Area {
            west: 700_000.0,
            east: 800_000.0,
            ..view
        };
        assert_eq!(DIVISION.seen(0, &extent, &elsewhere), None);
    }

    #[test]
    fn four_tiles_cover_one_of_the_next_level() {
        let large = DIVISION.area(3, -1, 2);
        let corners = [(-2, 4), (-1, 4), (-2, 5), (-1, 5)];
        let together = corners
            .iter()
            .map(|&(x, y)| DIVISION.area(2, x, y))
            .reduce(|all, area| all.with(&area));
        assert_eq!(together, Some(large));
    }
}
