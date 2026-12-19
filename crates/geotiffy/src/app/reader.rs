//! Threads that draw tiles, so that the window never waits for a disk.

use std::collections::HashSet;
use std::collections::hash_map::{Entry, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eframe::egui;
use geotiffy_core::{
    Area, Crs, LayerId, Picture, PlacedFeatures, PlacedRaster, Style, VectorStyle,
};

use super::files::LayerFile;

/// The side of a tile, in pixels.
pub const TILE: usize = 512;

/// More threads than this mostly wait for the same disk.
const MOST_THREADS: usize = 6;

/// Tiles of one row that are drawn together at most, when the file is stored in wide blocks.
const MOST_TOGETHER: usize = 32;

/// Names a tile. Those of the next higher level are twice as wide and high.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub layer: LayerId,
    pub level: i32,
    /// Counted to the east and to the south.
    pub x: i64,
    pub y: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct Wanted {
    pub key: TileKey,
    pub area: Area,
}

/// Tells what was drawn before a change from what was drawn after it. Each change gets a higher number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    /// The file is opened again when this changes.
    pub file: u64,
    /// The file stays open when only this changes, with what has been read of it.
    pub style: u64,
}

/// How to draw a layer.
pub struct Source {
    pub version: Version,
    pub what: What,
}

/// What a layer is drawn from.
pub enum What {
    /// A file, which each thread opens for itself.
    Raster {
        file: LayerFile,
        /// In a box, since it is far larger than what a vector layer needs.
        style: Box<Style>,
        map: Option<Crs>,
        /// The file is stored in wide blocks, such as whole rows. Each is decoded whole, so neighbours are drawn together.
        has_wide_blocks: bool,
    },
    /// Points, lines and polygons that are in memory, with their place on the map. No file is open while they are drawn.
    Vector {
        features: Arc<PlacedFeatures>,
        style: VectorStyle,
    },
}

impl Source {
    /// Lines and edges that were smoothed stay so when a tile is shown larger. The pixels of a raster stay sharp.
    fn is_smooth(&self) -> bool {
        matches!(self.what, What::Vector { .. })
    }
}

pub struct Drawn {
    pub key: TileKey,
    /// Of the [`Source`] it was drawn from.
    pub version: Version,
    pub result: Result<Picture, String>,
    /// Whether it is shown smoothed when it is enlarged.
    pub is_smooth: bool,
}

pub struct Reader {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    drawn: Receiver<Drawn>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    sources: HashMap<LayerId, Arc<Source>>,
    /// The most urgent first. Replaced whenever the view changes, so what is no longer seen is never drawn.
    wanted: Vec<Wanted>,
    in_work: HashSet<TileKey>,
    /// How many threads have the file of a layer open.
    open: HashMap<LayerId, usize>,
    stop: bool,
}

impl Shared {
    /// A thread that panicked leaves the state usable: nothing that can panic runs under the lock.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Reader {
    pub fn new(context: &egui::Context) -> Self {
        Reader::drawing_with(context, draw)
    }

    /// The tests draw with something that fails.
    fn drawing_with(context: &egui::Context, draw: Draw) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
        });
        let (sender, drawn) = channel();
        let count = thread::available_parallelism().map_or(2, |count| count.get());
        let threads = (0..count.saturating_sub(1).clamp(1, MOST_THREADS))
            .map(|_| {
                let (shared, sender, context) = (shared.clone(), sender.clone(), context.clone());
                thread::spawn(move || work(&shared, &sender, &context, draw))
            })
            .collect();
        Reader {
            shared,
            threads,
            drawn,
        }
    }

    /// `None` when the layer is not to be read any more.
    pub fn set_source(&self, layer: LayerId, source: Option<Source>) {
        let mut state = self.shared.lock();
        match source {
            Some(source) => state.sources.insert(layer, Arc::new(source)),
            None => state.sources.remove(&layer),
        };
        // Those that have its file open close it.
        self.shared.changed.notify_all();
    }

    /// Replaces what was wanted before.
    pub fn want(&self, wanted: Vec<Wanted>) {
        let mut state = self.shared.lock();
        let is_empty = wanted.is_empty();
        state.wanted = wanted;
        if !is_empty {
            self.shared.changed.notify_all();
        }
    }

    pub fn next_drawn(&self) -> Option<Drawn> {
        self.drawn.try_recv().ok()
    }

    /// Nothing is left to draw or to close.
    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        let state = self.shared.lock();
        let has_source = |wanted: &Wanted| state.sources.contains_key(&wanted.key.layer);
        let is_closed = state
            .open
            .keys()
            .all(|layer| state.sources.contains_key(layer));
        is_closed && state.in_work.is_empty() && !state.wanted.iter().any(has_source)
    }

    /// Something to close the file of a layer with, from another thread.
    pub fn closer(&self) -> Closer {
        Closer(self.shared.clone())
    }

    /// Ends the threads, and says whether all have ended in time.
    pub fn stop(&mut self, within: Duration) -> bool {
        self.shared.lock().stop = true;
        self.shared.changed.notify_all();
        let deadline = Instant::now() + within;
        while self.threads.iter().any(|thread| !thread.is_finished()) {
            if Instant::now() > deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
        true
    }
}

pub struct Closer(Arc<Shared>);

impl Closer {
    /// Takes the source of a layer away and waits until no thread has its file open. Says whether that came about.
    pub fn close(&self, layer: LayerId, within: Duration) -> bool {
        let mut state = self.0.lock();
        state.sources.remove(&layer);
        self.0.changed.notify_all();
        let is_open = |state: &mut State| state.open.contains_key(&layer);
        let (state, _) = self
            .0
            .changed
            .wait_timeout_while(state, within, is_open)
            .unwrap_or_else(PoisonError::into_inner);
        !state.open.contains_key(&layer)
    }
}

struct Open {
    /// As in [`Version`].
    file: u64,
    raster: PlacedRaster,
    /// Goes after the raster, since temporary files go with it.
    _opened: LayerFile,
}

type Draw =
    fn(&mut HashMap<LayerId, Open>, &Arc<Source>, &[Wanted]) -> Result<Vec<Picture>, String>;

fn work(shared: &Shared, sender: &Sender<Drawn>, context: &egui::Context, draw: Draw) {
    let mut open: HashMap<LayerId, Open> = HashMap::new();
    loop {
        let mut state = shared.lock();
        let (source, tiles) = loop {
            let is_old = |layer: &LayerId, open: &Open| {
                state
                    .sources
                    .get(layer)
                    .is_none_or(|source| source.version.file != open.file)
            };
            let old: Vec<LayerId> = open
                .iter()
                .filter(|(layer, open)| is_old(layer, open))
                .map(|(layer, _)| *layer)
                .collect();
            if state.stop || !old.is_empty() {
                // Closing can take a while, so it happens outside the lock.
                drop(state);
                let closing = if old.is_empty() {
                    open.keys().copied().collect()
                } else {
                    old
                };
                for &layer in &closing {
                    open.remove(&layer);
                }
                state = shared.lock();
                for layer in closing {
                    if let Some(count) = state.open.get_mut(&layer) {
                        *count -= 1;
                        if *count == 0 {
                            state.open.remove(&layer);
                        }
                    }
                }
                shared.changed.notify_all();
                if state.stop && open.is_empty() {
                    return;
                }
                continue;
            }
            match state.take() {
                Some(taken) => break taken,
                None => {
                    state = shared
                        .changed
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
        };
        let layer = tiles[0].key.layer;
        if !open.contains_key(&layer) {
            // Before the file is opened, so that whoever waits for it to be closed knows.
            *state.open.entry(layer).or_default() += 1;
        }
        drop(state);

        // A panic ends only this piece of work. The file is opened again for the next one.
        let outcome = catch_unwind(AssertUnwindSafe(|| draw(&mut open, &source, &tiles)))
            .unwrap_or_else(|_| Err("drawing it stopped unexpectedly".into()));
        let results: Vec<_> = match outcome {
            Ok(pictures) => pictures.into_iter().map(Ok).collect(),
            Err(message) => {
                open.remove(&layer);
                tiles.iter().map(|_| Err(message.clone())).collect()
            }
        };
        let mut state = shared.lock();
        if !open.contains_key(&layer)
            && let Some(count) = state.open.get_mut(&layer)
        {
            *count -= 1;
            if *count == 0 {
                state.open.remove(&layer);
                shared.changed.notify_all();
            }
        }
        for tile in &tiles {
            state.in_work.remove(&tile.key);
        }
        drop(state);
        for (tile, result) in tiles.iter().zip(results) {
            // Fails only when the window is gone.
            let _ = sender.send(Drawn {
                key: tile.key,
                version: source.version,
                result,
                is_smooth: source.is_smooth(),
            });
        }
        context.request_repaint();
    }
}

impl State {
    /// The most urgent tile, with others of its row if they are best drawn together.
    fn take(&mut self) -> Option<(Arc<Source>, Vec<Wanted>)> {
        let is_free = |state: &State, wanted: &Wanted| {
            state.sources.contains_key(&wanted.key.layer) && !state.in_work.contains(&wanted.key)
        };
        let first = self
            .wanted
            .iter()
            .position(|wanted| is_free(self, wanted))?;
        let first = self.wanted[first];
        let source = self.sources.get(&first.key.layer)?.clone();
        let mut tiles = vec![first];
        if matches!(
            source.what,
            What::Raster {
                has_wide_blocks: true,
                ..
            }
        ) {
            let TileKey {
                layer, level, y, ..
            } = first.key;
            let mut row: Vec<Wanted> = self
                .wanted
                .iter()
                .filter(|wanted| {
                    let key = wanted.key;
                    (key.layer, key.level, key.y) == (layer, level, y) && is_free(self, wanted)
                })
                .copied()
                .collect();
            row.sort_by_key(|wanted| wanted.key.x);
            row.dedup_by_key(|wanted| wanted.key.x);
            // Only those next to each other.
            let runs = row.chunk_by(|one, next| next.key.x == one.key.x + 1);
            for run in runs.flat_map(|run| run.chunks(MOST_TOGETHER)) {
                if run.iter().any(|wanted| wanted.key == first.key) {
                    tiles = run.to_vec();
                }
            }
        }
        for tile in &tiles {
            self.in_work.insert(tile.key);
        }
        self.wanted
            .retain(|wanted| !self.in_work.contains(&wanted.key));
        Some((source, tiles))
    }
}

/// Draws tiles that lie next to each other from west to east.
fn draw(
    open: &mut HashMap<LayerId, Open>,
    source: &Arc<Source>,
    tiles: &[Wanted],
) -> Result<Vec<Picture>, String> {
    let layer = tiles[0].key.layer;
    let (file, style, map) = match &source.what {
        What::Raster {
            file, style, map, ..
        } => (file, style, map),
        // Never several at once, and nothing to open.
        What::Vector { features, style } => {
            let draw = |tile: &Wanted| features.draw(style, tile.area, TILE, TILE);
            let pictures: Result<Vec<Picture>, _> = tiles.iter().map(draw).collect();
            return pictures.map_err(|error| error.to_string());
        }
    };
    if let Entry::Vacant(place) = open.entry(layer) {
        let raster = file.open_to_draw()?;
        let raster = PlacedRaster::new(raster, map.as_ref()).map_err(|error| error.to_string())?;
        place.insert(Open {
            file: source.version.file,
            raster,
            _opened: file.clone(),
        });
    }
    let raster = &open[&layer].raster;
    let area = tiles
        .iter()
        .map(|tile| tile.area)
        .reduce(|all, area| all.with(&area))
        .expect("there is a tile");
    let drawing = raster
        .draw(style, area, TILE * tiles.len(), TILE)
        .map_err(|error| error.to_string())?;
    if tiles.len() == 1 {
        return Ok(vec![drawing.picture]);
    }
    let row = drawing.picture.width * 4;
    let cut = |index: usize| {
        let rgba = drawing
            .picture
            .rgba
            .chunks_exact(row)
            .flat_map(|pixels| &pixels[index * TILE * 4..(index + 1) * TILE * 4])
            .copied()
            .collect();
        Picture {
            width: TILE,
            height: TILE,
            rgba,
        }
    };
    Ok((0..tiles.len()).map(cut).collect())
}

#[cfg(test)]
mod tests {
    use geotiffy_core::{LayerData, Map, Raster, RasterLayer};

    use super::*;

    fn layer(raster: &Raster) -> LayerId {
        let (info, style) = (raster.info().clone(), raster.first_style().unwrap());
        let data = LayerData::Raster(Box::new(RasterLayer { info, style }));
        Map::default().add("map", data)
    }

    #[test]
    fn a_panic_while_drawing_is_reported_and_the_next_tile_is_drawn() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("map.tif");
        test_files::write(&file, "ZSTD");
        let raster = Raster::open(&file).unwrap();
        let mut reader = Reader::drawing_with(&egui::Context::default(), |open, source, tiles| {
            let pictures = draw(open, source, tiles);
            assert!(tiles[0].key.x != 0, "on purpose");
            pictures
        });
        let layer = layer(&raster);
        let source = Source {
            version: Version { file: 1, style: 1 },
            what: What::Raster {
                style: Box::new(raster.first_style().unwrap()),
                file: LayerFile::new(file),
                map: None,
                has_wide_blocks: false,
            },
        };
        reader.set_source(layer, Some(source));
        let area = Area {
            west: 500_000.0,
            south: 4_981_000.0,
            east: 502_000.0,
            north: 4_983_000.0,
        };
        // More panics than there are threads, so that none can be left if a panic ends one.
        for x in [0; MOST_THREADS + 2].into_iter().chain([1]) {
            let (level, y) = (0, 0);
            let key = TileKey { layer, level, x, y };
            reader.want(vec![Wanted { key, area }]);
            let drawn = reader.drawn.recv_timeout(Duration::from_secs(20)).unwrap();
            assert_eq!(drawn.key, key);
            match drawn.result {
                Ok(picture) => assert!(x == 1 && picture.width == TILE),
                Err(message) => assert!(x == 0 && message.contains("stopped unexpectedly")),
            }
        }
        assert!(reader.closer().close(layer, Duration::from_secs(20)));
        assert!(reader.stop(Duration::from_secs(20)));
    }

    #[test]
    fn tiles_drawn_together_are_the_same_as_one_by_one() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("large.tif");
        test_files::write_large(&file);
        let raster = Raster::open(&file).unwrap();
        let source = Arc::new(Source {
            version: Version { file: 1, style: 1 },
            what: What::Raster {
                style: Box::new(raster.first_style().unwrap()),
                file: LayerFile::new(file),
                map: None,
                has_wide_blocks: true,
            },
        });
        let layer = layer(&raster);
        let side = TILE as f64;
        let tile = |x: i64| Wanted {
            key: TileKey {
                layer,
                level: 0,
                x,
                y: 1,
            },
            area: Area {
                west: x as f64 * side,
                east: (x + 1) as f64 * side,
                north: -side,
                south: -2.0 * side,
            },
        };
        let mut open = HashMap::new();
        let together = draw(&mut open, &source, &[tile(2), tile(3), tile(4)]).unwrap();
        assert_eq!(together.len(), 3);
        for (x, picture) in (2..).zip(together) {
            assert!(
                draw(&mut open, &source, &[tile(x)]).unwrap() == [picture],
                "{x}"
            );
        }

        let mut state = State {
            sources: HashMap::from([(layer, source)]),
            wanted: [7, 4, 2, 3, 9].map(tile).to_vec(),
            ..State::default()
        };
        let mut taken = || -> Vec<i64> {
            let (_, tiles) = state.take().unwrap();
            tiles.iter().map(|tile| tile.key.x).collect()
        };
        assert_eq!(
            [taken(), taken(), taken()],
            [vec![7], vec![2, 3, 4], vec![9]]
        );
        assert!(state.take().is_none());
    }
}
