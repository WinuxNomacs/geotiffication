//! Reading the part of rasters that lies inside outlines, pixel by pixel, with the ground that each pixel covers.

use crate::areas::PixelAreas;
use crate::convert::{Plan, touched};
use crate::crs::Crs;
use crate::cut::{Cut, Fill, Outlines, Polygon, Shape};
use crate::error::{Error, Result};
use crate::job::OnProgress;
use crate::placed::{Affine, Area};
use crate::raster::{Raster, Window};
use crate::task::values_together;

/// Along outlines, in pixels.
const LONGEST_RIM: usize = 10_000_000;

/// One or two bands on the pixels of the first one, and outlines on the same pixels.
pub(crate) struct Within<'a> {
    /// Only for the pixels that are looked at.
    plan: Plan<'a>,
    seen: Window,
    areas: PixelAreas,
    /// The width and the height of the first band.
    size: (usize, usize),
    /// One for each outline, or one for everything.
    zones: Vec<Zone>,
}

struct Zone {
    /// `None` for everything.
    fill: Option<Fill>,
    /// The pixels that it touches, if there are any.
    place: Option<Window>,
    /// The corners of its outer edges, in columns and rows.
    edges: Vec<Vec<(f64, f64)>>,
    /// Its ground beside the raster.
    beside: f64,
}

/// Beside the raster, an outline is laid on squares, which are pixels unless it covers too many. These are the most across and
/// down for one outline, and for each of very many.
const MOST_SQUARES: f64 = 2048.0;
const LEAST_SQUARES: f64 = 64.0;

/// How much ground of an outline lies beside a raster of this size, with at most so many squares across and down. What is inside
/// follows the same rule as in the raster, also where an outline crosses itself. `areas` are those of the pixels of a larger
/// raster, whose top left corner lies at `corner`.
fn ground_beside(
    (polygons, around): (&[Polygon], Area),
    to_pixels: Affine,
    size: (usize, usize),
    most: f64,
    areas: &PixelAreas,
    corner: (f64, f64),
) -> f64 {
    let (width, height) = (size.0 as f64, size.1 as f64);
    let (left, right) = (around.west.floor(), around.east.ceil());
    // An area counts upwards and rows downwards, so its lowest one is at the top.
    let (top, bottom) = (around.south.floor(), around.north.ceil());
    let (upper, lower) = (top.max(0.0), bottom.min(height));
    let parts = [
        (left, right, top, bottom.min(0.0)),
        (left, right, top.max(height), bottom),
        (left, right.min(0.0), upper, lower),
        (left.max(width), right, upper, lower),
    ];
    let mut ground = 0.0;
    let mut sizes = Vec::new();
    for (left, right, top, bottom) in parts {
        if !(left < right && top < bottom) {
            continue;
        }
        let window = Window {
            x: 0,
            y: 0,
            width: (right - left).min(most) as usize,
            height: (bottom - top).min(most) as usize,
        };
        let across = (right - left) / window.width as f64;
        let down = (bottom - top) / window.height as f64;
        let fill = Fill::new(polygons, |corner| {
            let (column, row) = to_pixels.apply(corner);
            ((column - left) / across, (row - top) / down)
        });
        for (row, inside) in fill.inside(window).chunks_exact(window.width).enumerate() {
            let row = top - corner.1 + (row as f64 + 0.5) * down;
            let columns = 0..window.width;
            let columns = columns.map(|column| left - corner.0 + (column as f64 + 0.5) * across);
            areas.along(row, columns, &mut sizes);
            let inside = inside.iter().zip(&sizes).filter(|(inside, _)| **inside);
            ground += inside.map(|(_, size)| size * across * down).sum::<f64>();
        }
    }
    ground
}

/// Some pixels of one row, from left to right.
pub(crate) struct Row<'a> {
    pub(crate) zone: usize,
    pub(crate) row: usize,
    /// That of the first pixel.
    pub(crate) column: usize,
    /// What the values of each band stand for. Those of a pixel without data are not numbers.
    pub(crate) bands: &'a [&'a [f64]],
    /// Which of the pixels have their middle inside the outline.
    pub(crate) inside: &'a [bool],
    pub(crate) areas: &'a [f64],
}

/// A place on the edge of an outline.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RimPixel {
    pub(crate) zone: usize,
    pub(crate) row: usize,
    pub(crate) column: usize,
    /// The length of the edge that it stands for, in pixels.
    pub(crate) length: f64,
    /// That of the first band. Not a number without data.
    pub(crate) height: f64,
}

impl<'a> Within<'a> {
    /// The second band is brought onto the pixels of the first one. `has_zones` says that its values are names, between
    /// which lies nothing.
    pub(crate) fn new(
        bands: &[(&'a Raster, usize)],
        has_zones: bool,
        outlines: Option<&Outlines>,
    ) -> Result<Self> {
        let mut plan = values_together(bands, has_zones)?;
        let transform = plan.transform.unwrap_or(Affine::UNPLACED.0);
        let everything = Window {
            x: 0,
            y: 0,
            ..plan.window
        };
        let size = (everything.width, everything.height);
        let first = bands[0].0.info();
        let crs = first.crs.as_ref();
        let reference = crs.map(Crs::reference).transpose()?;
        let areas = PixelAreas::under(reference.as_ref(), transform, size);
        let Some(outlines) = outlines else {
            let zone = Zone {
                fill: None,
                place: Some(everything),
                edges: Vec::new(),
                beside: 0.0,
            };
            return Ok(Within {
                plan,
                seen: everything,
                areas,
                size,
                zones: vec![zone],
            });
        };

        // All at once, since preparing a conversion takes longer than most outlines.
        let counts = outlines.list.iter().map(|outline| outline.polygons.len());
        let polygons: Vec<Polygon> = (outlines.list.iter())
            .flat_map(|outline| outline.polygons.iter().cloned())
            .collect();
        let cut = Cut {
            shape: Shape::Polygons(polygons),
            crs: outlines.crs.clone(),
        };
        let exactness = transform[1]
            .hypot(transform[4])
            .min(transform[2].hypot(transform[5]))
            / 10.0;
        let polygons = cut.outlines(crs, exactness)?;
        let to_pixels = Affine(transform)
            .inverse()
            .ok_or_else(|| Error::new("its pixels have no size"))?;
        let mut outside: Vec<(usize, &[Polygon], Area)> = Vec::new();
        let mut rest = &polygons[..];
        let mut zones = Vec::with_capacity(outlines.list.len());
        for count in counts {
            let (own, others) = rest.split_at(count);
            rest = others;
            let edges: Vec<Vec<(f64, f64)>> = (own.iter().filter_map(|polygon| polygon.first()))
                .map(|edge| edge.iter().map(|&corner| to_pixels.apply(corner)).collect())
                .collect();
            let around = Area::around(edges.iter().flatten().copied());
            let reaches_out = around.filter(|around| {
                around.west < -0.01
                    || around.south < -0.01
                    || around.east > size.0 as f64 + 0.01
                    || around.north > size.1 as f64 + 0.01
            });
            outside.extend(reaches_out.map(|around| (zones.len(), own, around)));
            zones.push(Zone {
                fill: Some(Fill::new(own, |corner| to_pixels.apply(corner))),
                place: touched(own, transform, size).ok(),
                edges,
                beside: 0.0,
            });
        }
        if let Some(all) = (outside.iter().map(|it| it.2)).reduce(|all, next| all.with(&next)) {
            // Measured once for all of them, since that takes longer than most outlines.
            let corner = (all.west.floor(), all.south.floor());
            let around = (
                (all.east.ceil() - corner.0) as usize,
                (all.north.ceil() - corner.1) as usize,
            );
            let areas =
                PixelAreas::under(reference.as_ref(), Affine(transform).from(corner), around);
            let most = MOST_SQUARES / (outside.len() as f64).sqrt();
            let most = most.max(LEAST_SQUARES).floor();
            for (zone, polygons, around) in outside {
                let part = (polygons, around);
                zones[zone].beside = ground_beside(part, to_pixels, size, most, &areas, corner);
            }
        }
        let places = zones.iter().filter_map(|zone| zone.place);
        let place = places
            .reduce(Window::around)
            .ok_or_else(|| Error::new("the outlines lie outside the file"))?;
        plan.narrow(place);
        Ok(Within {
            plan,
            seen: place,
            areas,
            size,
            zones,
        })
    }

    pub(crate) fn count(&self) -> usize {
        self.zones.len()
    }

    /// Whether areas are in square metres. If not, they are in square units of the raster.
    pub(crate) fn in_metres(&self) -> bool {
        self.areas.in_metres()
    }

    /// The ground of a zone that lies beside the raster.
    pub(crate) fn beside(&self, zone: usize) -> f64 {
        self.zones[zone].beside
    }

    /// Hands over every row of every zone. A pixel in several outlines is one of each of them.
    pub(crate) fn each_row(
        &self,
        on_progress: OnProgress,
        take: &mut dyn FnMut(&Row) -> Result<()>,
    ) -> Result<()> {
        let mut areas = Vec::new();
        self.each_part(on_progress, &mut |part, values| {
            let count = part.width * part.height;
            for (index, zone) in self.zones.iter().enumerate() {
                let Some(place) = zone.place.and_then(|place| place.overlap(part)) else {
                    continue;
                };
                let inside = match &zone.fill {
                    Some(fill) => fill.inside(place),
                    None => vec![true; place.width * place.height],
                };
                for (line, inside) in inside.chunks_exact(place.width).enumerate() {
                    let row = place.y + line;
                    let start = (row - part.y) * part.width + place.x - part.x;
                    let bands: Vec<&[f64]> = (values.chunks_exact(count))
                        .map(|band| &band[start..start + place.width])
                        .collect();
                    self.areas.row(row, place.x, place.width, &mut areas);
                    take(&Row {
                        zone: index,
                        row,
                        column: place.x,
                        bands: &bands,
                        inside,
                        areas: &areas,
                    })?;
                }
            }
            Ok(())
        })
    }

    fn each_part(
        &self,
        on_progress: OnProgress,
        take: &mut dyn FnMut(Window, &[f64]) -> Result<()>,
    ) -> Result<()> {
        let computed = self.plan.computed.as_ref();
        let mut y = self.seen.y;
        computed
            .expect("they are always computed")
            .rows(on_progress, &mut |values, height| {
                let part = Window {
                    y,
                    height,
                    ..self.seen
                };
                y += height;
                take(part, values)
            })
    }

    /// The heights along the outer edges, and for each zone the length of its edges beside the raster.
    pub(crate) fn rims(&self, on_progress: OnProgress) -> Result<(Vec<RimPixel>, Vec<f64>)> {
        let mut pixels = Vec::new();
        let mut beside = vec![0.0; self.zones.len()];
        for (index, zone) in self.zones.iter().enumerate() {
            let Some(place) = zone.place else {
                continue;
            };
            for edge in &zone.edges {
                for (&from, &to) in edge.iter().zip(edge.iter().cycle().skip(1)) {
                    beside[index] += self.follow(index, place, from, to, &mut pixels);
                    if pixels.len() > LONGEST_RIM {
                        return Err(Error::new(
                            "the outlines are too long to look at the heights along them",
                        ));
                    }
                }
            }
        }
        pixels.sort_unstable_by_key(|pixel| (pixel.row, pixel.column));
        let mut next = 0;
        self.each_part(on_progress, &mut |part, values| {
            while let Some(pixel) = pixels.get_mut(next)
                && pixel.row < part.y + part.height
            {
                let index = (pixel.row - part.y) * part.width + pixel.column - part.x;
                pixel.height = values[index];
                next += 1;
            }
            Ok(())
        })?;
        Ok((pixels, beside))
    }

    /// Adds the pixels on a side of an outline. Returns the length of the part beside the raster.
    fn follow(
        &self,
        zone: usize,
        place: Window,
        from: (f64, f64),
        to: (f64, f64),
        pixels: &mut Vec<RimPixel>,
    ) -> f64 {
        let (across, down) = (to.0 - from.0, to.1 - from.1);
        let length = across.hypot(down);
        if length == 0.0 {
            return 0.0;
        }
        // The parts of the side at which it enters the raster and leaves it.
        let (mut start, mut end) = (0.0_f64, 1.0_f64);
        for (from, step, size) in [(from.0, across, self.size.0), (from.1, down, self.size.1)] {
            let (one, other) = ((0.0 - from) / step, (size as f64 - from) / step);
            if step != 0.0 {
                start = start.max(one.min(other));
                end = end.min(one.max(other));
            } else if from < 0.0 || from > size as f64 {
                end = -1.0;
            }
        }
        if end <= start {
            return length;
        }
        let share = end - start;
        let count = ((across.abs().max(down.abs()) * share).ceil() as usize).max(1);
        // The places in a window that the edge only just leaves, by rounding, count as the next ones in it.
        let within = |at: f64, first: usize, size: usize| {
            (at.max(0.0) as usize).clamp(first, first + size - 1)
        };
        pixels.extend((0..count).map(|index| {
            let part = start + share * (index as f64 + 0.5) / count as f64;
            RimPixel {
                zone,
                row: within(from.1 + down * part, place.y, place.height),
                column: within(from.0 + across * part, place.x, place.width),
                length: length * share / count as f64,
                height: f64::NAN,
            }
        }));
        length * (1.0 - share)
    }
}
