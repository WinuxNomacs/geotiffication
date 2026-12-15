//! One change to the pixels of a raster and of its overviews, piece by piece.

use std::collections::HashMap;

use crate::edit::{About, Editing, whole};
use crate::error::Result;
use crate::job::{OnProgress, report};
use crate::numbers::Numbers;
use crate::pieces::{Changed, Layer, Place, Reader, Writers};
use crate::raster::Window;
use crate::retouch::{Chosen, Counts, How, Retouch};
use crate::shrink::Shrinking;

/// The most pixels that are read at once to work out those of an overview.
const PIXELS_AT_ONCE: usize = 4 * 1024 * 1024;

/// The part of the work that is changing the pixels. The rest is working out the overviews.
const CHANGING: f64 = 0.7;

pub(crate) struct Repaint<'a> {
    pub(crate) editing: &'a Editing,
    /// What the raster says about itself after the change.
    pub(crate) about: &'a About,
    /// Whether a mask hides pixels of the overviews too.
    pub(crate) masks_overviews: bool,
    pub(crate) rule: Rule<'a>,
}

pub(crate) enum Rule<'a> {
    Set {
        /// `None` when all pixels change.
        chosen: Option<&'a Chosen>,
        /// What the layers store from now on.
        values: &'a [(Layer, f64)],
        /// Counts those inside.
        pixels: &'a mut u64,
    },
    /// One stored value becomes another in all bands, also in the overviews.
    Replace { from: f64, to: f64 },
    /// New values worked out from the old ones and those around them.
    Retouch {
        /// `None` when all pixels can change.
        chosen: Option<&'a Chosen>,
        retouch: &'a Retouch,
        /// The layers that hide pixels, with the value that shows them. Pixels that get data are shown.
        hiding: &'a [(Layer, f64)],
        /// Counts those inside.
        pixels: &'a mut u64,
        counts: &'a mut Counts,
    },
}

/// Whether a stored value says that there is no data. The same as [`crate::BandInfo::is_missing`].
pub(crate) fn is_missing(numbers: Numbers, nodata: Option<f64>, value: f64) -> bool {
    !value.is_finite() || nodata.is_some_and(|nodata| is_same(numbers, value, nodata))
}

/// Files write the nodata value as text, often with fewer digits than the pixels have.
fn is_same(numbers: Numbers, value: f64, nodata: f64) -> bool {
    value == nodata
        || value.is_nan() && nodata.is_nan()
        || numbers == Numbers::Float32 && value as f32 == nodata as f32
}

/// For each piece of a level, by its column and row, the pixels that a change has reached.
type Reached = HashMap<(usize, usize), Window>;

fn reach(reached: &mut Reached, piece: (usize, usize), pixels: Window) {
    let all = reached.entry(piece).or_insert(pixels);
    *all = all.around(pixels);
}

impl Repaint<'_> {
    /// Returns the pieces that are different, of the raster and of its overviews. Those in `window` can change.
    pub(crate) fn run(
        mut self,
        mut reader: Reader,
        window: Window,
        on_progress: OnProgress,
    ) -> Result<Changed> {
        let editing = self.editing;
        let pieces = &editing.pieces;
        let levels = pieces.levels.len();
        let layers: Vec<Layer> = match &self.rule {
            Rule::Set { values, .. } => values.iter().map(|value| value.0).collect(),
            Rule::Replace { .. } => (1..=pieces.numbers.len()).map(Layer::Band).collect(),
            Rule::Retouch {
                retouch, hiding, ..
            } => {
                let bands = retouch.bands.iter().map(|band| Layer::Band(band.band));
                let shows = matches!(retouch.how, How::Fill { .. });
                bands
                    .chain(hiding.iter().filter(|_| shows).map(|hiding| hiding.0))
                    .collect()
            }
        };
        let shrunk = self.shrunk(&layers, &reader);
        let counts: Vec<usize> = (0..levels)
            .scan(Vec::new(), |windows: &mut Vec<Window>, level| {
                let window = match (level, &self.rule) {
                    (0, _) => window,
                    (_, Rule::Replace { .. }) => whole(pieces.levels[level]),
                    _ => {
                        let source = self.source(level);
                        Shrinking::new(pieces.levels[source], pieces.levels[level])
                            .reached(windows[source])
                    }
                };
                windows.push(window);
                Some(pieces.touched(window).count())
            })
            .collect();
        let mut all_layers = layers.clone();
        all_layers.extend(shrunk.iter().filter(|layer| !layers.contains(layer)));
        let mut writers = Writers::create(
            editing.folder.path(),
            &format!("pieces-{}", editing.next),
            &all_layers,
            pieces,
            counts.iter().sum(),
        )?;
        writers.show(&reader);

        let mut changed = Changed::new();
        let mut reached = vec![Reached::new()];
        for (done, piece) in pieces.touched(window).enumerate() {
            report(
                &mut |part| on_progress(part * CHANGING),
                done,
                counts[0].max(1),
            )?;
            let found = match self.rule {
                Rule::Retouch { .. } => self.retouch(&reader, window, piece, &mut writers)?,
                _ => self.change(&reader, 0, window, piece, &layers, &mut writers)?,
            };
            for (layer, part) in found {
                changed.insert(layer.0, layer.1);
                reach(&mut reached[0], piece, part);
            }
        }
        reader.changed.extend(copied(&changed));

        let rest = counts[1..].iter().sum();
        let mut done = 0;
        let mut before_each = || {
            done += 1;
            report(
                &mut |part| on_progress(CHANGING + part * (1.0 - CHANGING)),
                done - 1,
                rest,
            )
        };
        for level in 1..levels {
            let mut own = Reached::new();
            let mut fresh = Changed::new();
            if matches!(self.rule, Rule::Replace { .. }) {
                let window = whole(pieces.levels[level]);
                for piece in pieces.touched(window) {
                    before_each()?;
                    let found =
                        self.change(&reader, level, window, piece, &layers, &mut writers)?;
                    fresh.extend(found.into_iter().map(|(layer, _)| layer));
                }
            } else {
                let source = self.source(level);
                let shrinking = Shrinking::new(pieces.levels[source], pieces.levels[level]);
                for &window in reached[source].values() {
                    let window = shrinking.reached(window);
                    for piece in pieces.touched(window) {
                        let part = pieces.window(level, piece).overlap(window);
                        reach(&mut own, piece, part.expect("the window touches the piece"));
                    }
                }
                let mut parts: Vec<_> = own.iter().collect();
                parts.sort_unstable_by_key(|((column, row), _)| (*row, *column));
                for (&(column, row), &part) in parts {
                    before_each()?;
                    for &layer in &shrunk {
                        let place = Place {
                            level,
                            row,
                            column,
                            layer,
                        };
                        let stored = self.shrink(&reader, place, part, (source, shrinking))?;
                        fresh.insert(place, writers.write(place, &stored)?);
                    }
                }
            }
            reader.changed.extend(copied(&fresh));
            changed.extend(fresh);
            reached.push(own);
        }
        drop(reader);
        writers.finish()?;
        report(on_progress, 1, 1)?;
        Ok(changed)
    }

    /// The layers whose overviews change with these. Pixels that are hidden have no part in those of the overviews, so
    /// hiding some changes all bands.
    fn shrunk(&self, layers: &[Layer], reader: &Reader) -> Vec<Layer> {
        let opacity = reader.file.hiding_band().map(Layer::Band);
        let hides = |layer: &Layer| *layer == Layer::Mask || Some(*layer) == opacity;
        let numbers = &self.editing.pieces.numbers;
        let mut shrunk: Vec<Layer> = match layers.iter().any(hides) {
            true => (1..=numbers.len())
                .filter(|band| numbers[band - 1].is_some())
                .map(Layer::Band)
                .collect(),
            false => layers.to_vec(),
        };
        if self.masks_overviews && layers.contains(&Layer::Mask) && !shrunk.contains(&Layer::Mask) {
            shrunk.push(Layer::Mask);
        }
        shrunk
    }

    /// Changes the pixels of one piece that lie in `window`. Returns the layers in which some differ now, with the window
    /// around those.
    fn change(
        &mut self,
        reader: &Reader,
        level: usize,
        window: Window,
        (column, row): (usize, usize),
        layers: &[Layer],
        writers: &mut Writers,
    ) -> Result<Vec<((Place, crate::pieces::Piece), Window)>> {
        let pieces = &self.editing.pieces;
        let whole = pieces.window(level, (column, row));
        let part = whole.overlap(window).expect("the window touches the piece");
        let mut inside = Vec::new();
        if let Rule::Set { chosen, pixels, .. } = &mut self.rule {
            inside = match chosen {
                Some(chosen) => chosen.inside(part),
                None => vec![true; part.width * part.height],
            };
            let count = inside.iter().filter(|&&inside| inside).count();
            **pixels += count as u64;
            if count == 0 {
                return Ok(Vec::new());
            }
        }
        let mut found = Vec::new();
        let (mut stored, mut values) = (Vec::new(), Vec::new());
        for (index, &layer) in layers.iter().enumerate() {
            let place = Place {
                level,
                row,
                column,
                layer,
            };
            let numbers = pieces.numbers(layer)?;
            let bytes = numbers.bytes();
            let mut new = [0; 8];
            let new = &mut new[..bytes];
            reader.read(layer, level, whole, &mut stored)?;
            let mut bounds = Bounds::default();
            match &self.rule {
                Rule::Set { values, .. } => {
                    numbers.store(values[index].1, new);
                    for (line, inside) in inside.chunks_exact(part.width).enumerate() {
                        let y = part.y + line;
                        let start = (y - whole.y) * whole.width + part.x - whole.x;
                        let row = &mut stored[start * bytes..][..part.width * bytes];
                        for (index, old) in row.chunks_exact_mut(bytes).enumerate() {
                            if inside[index] && *old != *new {
                                old.copy_from_slice(new);
                                bounds.add(part.x + index, y);
                            }
                        }
                    }
                }
                &Rule::Replace { from, to } => {
                    numbers.store(to, new);
                    numbers.values(&stored, &mut values);
                    let pixels = stored.chunks_exact_mut(bytes).zip(&values);
                    for (index, (old, &value)) in pixels.enumerate() {
                        if is_same(numbers, value, from) {
                            old.copy_from_slice(new);
                            bounds
                                .add(whole.x + index % whole.width, whole.y + index / whole.width);
                        }
                    }
                }
                Rule::Retouch { .. } => unreachable!("worked out by retouch"),
            }
            if let Some(window) = bounds.window() {
                found.push(((place, writers.write(place, &stored)?), window));
            }
        }
        Ok(found)
    }

    /// Works out new values for the pixels of one piece of the raster that lie in `window`, as [`change`](Self::change) does.
    fn retouch(
        &mut self,
        reader: &Reader,
        window: Window,
        (column, row): (usize, usize),
        writers: &mut Writers,
    ) -> Result<Vec<((Place, crate::pieces::Piece), Window)>> {
        let Rule::Retouch {
            chosen,
            retouch,
            hiding,
            pixels,
            counts,
        } = &mut self.rule
        else {
            unreachable!("only for retouching")
        };
        let pieces = &self.editing.pieces;
        let size = pieces.levels[0];
        let whole = pieces.window(0, (column, row));
        let part = whole.overlap(window).expect("the window touches the piece");
        let shows = matches!(retouch.how, How::Fill { .. });
        let margin = retouch.margin();
        let layers = (retouch.bands.iter().map(|band| Layer::Band(band.band)))
            .chain(hiding.iter().filter(|_| shows).map(|hiding| hiding.0));
        // What the piece stores, changed step by step.
        let mut stored: Vec<(Layer, Vec<u8>, Bounds)> = Vec::new();
        for layer in layers {
            let mut pixels = Vec::new();
            reader.read(layer, 0, whole, &mut pixels)?;
            stored.push((layer, pixels, Bounds::default()));
        }
        let (mut raw, mut values, mut other) = (Vec::new(), Vec::new(), Vec::new());
        for step in Retouch::steps(part) {
            let inside = match chosen {
                Some(chosen) => chosen.inside(step),
                None => vec![true; step.width * step.height],
            };
            let count = inside.iter().filter(|&&inside| inside).count();
            **pixels += count as u64;
            if count == 0 {
                continue;
            }
            let (x, y) = (step.x.saturating_sub(margin), step.y.saturating_sub(margin));
            let around = Window {
                x,
                y,
                width: (step.x + step.width + margin).min(size.0) - x,
                height: (step.y + step.height + margin).min(size.1) - y,
            };
            // Which pixels can be seen.
            let mut shown = vec![true; around.width * around.height];
            for &(layer, _) in hiding.iter() {
                reader.values(layer, 0, around, &mut raw, &mut other)?;
                for (shown, value) in shown.iter_mut().zip(&other) {
                    *shown &= *value > 0.0;
                }
            }
            let at = |index: usize| {
                (step.y - around.y + index / step.width) * around.width + step.x - around.x
                    + index % step.width
            };
            // All pixels to be filled count as gaps, also those of other pieces in the margin.
            let mut wiped = Vec::new();
            if let How::Fill {
                only_gaps: false, ..
            } = retouch.how
                && let Some(shared) = around.overlap(window)
            {
                let inside = match chosen {
                    Some(chosen) => chosen.inside(shared),
                    None => vec![true; shared.width * shared.height],
                };
                for (index, _) in inside.iter().enumerate().filter(|(_, inside)| **inside) {
                    let (x, y) = (
                        shared.x + index % shared.width,
                        shared.y + index / shared.width,
                    );
                    wiped.push((y - around.y) * around.width + x - around.x);
                }
            }
            // Those that get a value, and those that were to get one.
            let mut got = vec![false; step.width * step.height];
            let mut targets = vec![false; step.width * step.height];
            for (band, (layer, piece, bounds)) in retouch.bands.iter().zip(&mut stored) {
                reader.values(*layer, 0, around, &mut raw, &mut values)?;
                for (value, &shown) in values.iter_mut().zip(&shown) {
                    if !shown || is_missing(band.numbers, retouch.nodata, *value) {
                        *value = f64::NAN;
                    }
                }
                for &index in &wiped {
                    values[index] = f64::NAN;
                }
                if let How::Fill { only_gaps, .. } = retouch.how {
                    for (index, target) in targets.iter_mut().enumerate() {
                        *target |= inside[index] && (!only_gaps || values[at(index)].is_nan());
                    }
                }
                let new = retouch.work_out(band, &mut values, around, step, &inside);
                let bytes = band.numbers.bytes();
                let mut fitted = [0; 8];
                for (index, value) in new.into_iter().enumerate() {
                    let Some(value) = value else { continue };
                    got[index] = true;
                    let fitted = &mut fitted[..bytes];
                    band.numbers.store(retouch.fit(band, value, counts), fitted);
                    let (x, y) = (step.x + index % step.width, step.y + index / step.width);
                    let at = ((y - whole.y) * whole.width + x - whole.x) * bytes;
                    let old = &mut piece[at..][..bytes];
                    if *old != *fitted {
                        old.copy_from_slice(fitted);
                        bounds.add(x, y);
                    }
                }
            }
            counts.reached += got.iter().filter(|&&got| got).count() as u64;
            if shows {
                counts.targets += targets.iter().filter(|&&target| target).count() as u64;
                let missed = targets
                    .iter()
                    .zip(&got)
                    .filter(|(target, got)| **target && !**got);
                counts.out_of_reach += missed.count() as u64;
                let hidden = stored.iter_mut().skip(retouch.bands.len());
                for ((_, piece, bounds), &(layer, show)) in hidden.zip(hiding.iter()) {
                    let numbers = pieces.numbers(layer)?;
                    let bytes = numbers.bytes();
                    let mut new = [0; 8];
                    numbers.store(show, &mut new[..bytes]);
                    for (index, _) in got.iter().enumerate().filter(|(_, got)| **got) {
                        let (x, y) = (step.x + index % step.width, step.y + index / step.width);
                        let at = ((y - whole.y) * whole.width + x - whole.x) * bytes;
                        let old = &mut piece[at..][..bytes];
                        if *old != new[..bytes] {
                            old.copy_from_slice(&new[..bytes]);
                            bounds.add(x, y);
                        }
                    }
                }
            }
        }
        let mut found = Vec::new();
        for (layer, piece, bounds) in stored {
            if let Some(changed) = bounds.window() {
                let place = Place {
                    level: 0,
                    row,
                    column,
                    layer,
                };
                found.push(((place, writers.write(place, &piece)?), changed));
            }
        }
        Ok(found)
    }

    /// What an overview is worked out from: the one before it if that is larger, as GDAL does, or the raster.
    fn source(&self, level: usize) -> usize {
        let levels = &self.editing.pieces.levels;
        // Only the raster says what is hidden when the mask has no overviews.
        let says_all = self.masks_overviews || !self.about.has_mask;
        match level > 1 && says_all && levels[level - 1].0 > levels[level].0 {
            true => level - 1,
            false => 0,
        }
    }

    /// A piece of an overview, in which the pixels in `part` are worked out anew.
    fn shrink(
        &self,
        reader: &Reader,
        place: Place,
        part: Window,
        (source, shrinking): (usize, Shrinking),
    ) -> Result<Vec<u8>> {
        let pieces = &self.editing.pieces;
        let layer = place.layer;
        let numbers = pieces.numbers(layer)?;
        let bytes = numbers.bytes();
        let whole = pieces.window(place.level, (place.column, place.row));
        let mut stored = Vec::new();
        reader.read(layer, place.level, whole, &mut stored)?;

        let opacity = reader.file.hiding_band().map(Layer::Band);
        let hides = layer == Layer::Mask || Some(layer) == opacity;
        // No nodata value has a say in what hides pixels.
        let nodata = (self.about.description.nodata).filter(|_| !hides);
        let mut hiding: Vec<Layer> = Vec::new();
        if !hides {
            hiding.extend(opacity);
            if self.about.has_mask && (source == 0 || self.masks_overviews) {
                hiding.push(Layer::Mask);
            }
        }
        // Between two classes lies no meaning. The same pixel then says what is hidden, so that none shows that is.
        let mixes = !self.editing.has_classes;
        let each = shrinking.pixels();
        // As many rows and columns as can be worked out at once.
        let side = ((PIXELS_AT_ONCE as f64 / each).sqrt() as usize).max(1);
        let (mut raw, mut values, mut other, mut means) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for y in (part.y..part.y + part.height).step_by(side) {
            for x in (part.x..part.x + part.width).step_by(side) {
                let target = Window {
                    x,
                    y,
                    width: side.min(part.x + part.width - x),
                    height: side.min(part.y + part.height - y),
                };
                let pixels = (0..target.width * target.height)
                    .map(|index| (x + index % target.width, y + index / target.width));
                let at =
                    |(x, y): (usize, usize)| ((y - whole.y) * whole.width + x - whole.x) * bytes;
                if each > PIXELS_AT_ONCE as f64 {
                    // No overview that a program makes is so small. One pixel stands for all.
                    for pixel in pixels {
                        let (x, y) = shrinking.nearest(pixel.0, pixel.1);
                        let one = Window {
                            x,
                            y,
                            width: 1,
                            height: 1,
                        };
                        reader.read(layer, source, one, &mut raw)?;
                        stored[at(pixel)..][..bytes].copy_from_slice(&raw);
                    }
                    continue;
                }
                let needed = shrinking.needed(target);
                if !mixes {
                    reader.read(layer, source, needed, &mut raw)?;
                    for pixel in pixels {
                        let (x, y) = shrinking.nearest(pixel.0, pixel.1);
                        let from = (y - needed.y) * needed.width + x - needed.x;
                        stored[at(pixel)..][..bytes].copy_from_slice(&raw[from * bytes..][..bytes]);
                    }
                    continue;
                }
                reader.values(layer, source, needed, &mut raw, &mut values)?;
                let mut shown: Vec<bool> = (values.iter())
                    .map(|&value| match hides {
                        // A pixel of which any part can be seen can be seen.
                        true => value > 0.0,
                        false => !is_missing(numbers, nodata, value),
                    })
                    .collect();
                for &layer in &hiding {
                    reader.values(layer, source, needed, &mut raw, &mut other)?;
                    for (shown, value) in shown.iter_mut().zip(&other) {
                        *shown &= *value > 0.0;
                    }
                }
                shrinking.average(target, &values, &shown, &mut means);
                for (pixel, &mean) in pixels.zip(&means) {
                    let value = if mean.is_nan() {
                        match nodata {
                            Some(nodata) => nodata,
                            None if hides || numbers.is_whole() => 0.0,
                            None => f64::NAN,
                        }
                    } else {
                        let nearest = numbers.nearest(mean).0;
                        match is_missing(numbers, nodata, nearest) {
                            // Otherwise the pixel would vanish.
                            true => numbers.beside(nearest),
                            false => nearest,
                        }
                    };
                    numbers.store(value, &mut stored[at(pixel)..][..bytes]);
                }
            }
        }
        Ok(stored)
    }
}

fn copied(changed: &Changed) -> impl Iterator<Item = (Place, crate::pieces::Piece)> {
    (changed.iter()).map(|(place, piece)| (*place, piece.clone()))
}

/// The smallest window around some pixels.
#[derive(Default)]
struct Bounds(Option<(usize, usize, usize, usize)>);

impl Bounds {
    fn add(&mut self, x: usize, y: usize) {
        let (west, north, east, south) = self.0.unwrap_or((x, y, x, y));
        self.0 = Some((west.min(x), north.min(y), east.max(x), south.max(y)));
    }

    fn window(&self) -> Option<Window> {
        self.0.map(|(west, north, east, south)| Window {
            x: west,
            y: north,
            width: east - west + 1,
            height: south - north + 1,
        })
    }
}
