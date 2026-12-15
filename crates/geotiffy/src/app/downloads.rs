//! Threads that get the tiles of basemaps, so that neither the window nor the drawing of files waits for a network.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;

use eframe::egui;
use geotiffy_core::{LayerId, Picture, Service, TileNumber, Web};

const THREADS: usize = 4;

/// Tiles of one layer that are got at the same time at most. More requests would only wait for each other, and keep the
/// threads from the layers of other services.
const AT_ONCE: usize = 2;

/// The way to the network, for the threads and for saving a picture. Made when it is first used: before that nothing
/// connects, and no certificate is read.
#[derive(Clone, Default)]
pub struct SharedWeb(Arc<OnceLock<Web>>);

impl SharedWeb {
    pub fn get(&self) -> &Web {
        self.0.get_or_init(|| {
            // Tests leave the tiles that the user has kept alone.
            let cache = if cfg!(test) { None } else { Web::usual_cache() };
            Web::new(cache)
        })
    }
}

#[derive(Clone)]
pub struct Asked {
    pub layer: LayerId,
    pub service: Arc<Service>,
    pub tile: TileNumber,
}

pub struct Arrived {
    pub asked: Asked,
    /// `None` when the service has no such tile.
    pub result: Result<Option<Arc<Picture>>, String>,
}

pub struct Downloads {
    shared: Arc<Shared>,
    arrived: Receiver<Arrived>,
    sender: Sender<Arrived>,
    is_started: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    /// The most urgent first. Replaced whenever the view changes, so what is no longer seen is never asked for.
    wanted: Vec<Asked>,
    in_work: Vec<(LayerId, TileNumber)>,
    /// Have arrived, and the window does not know yet. It may still want them, and they must not be asked for again.
    waiting: Vec<(LayerId, TileNumber)>,
    stop: bool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn take(&mut self) -> Option<Asked> {
        let is_free = |asked: &Asked| {
            let this = (asked.layer, asked.tile);
            let of_layer = (self.in_work.iter()).filter(|(layer, _)| *layer == asked.layer);
            of_layer.count() < AT_ONCE
                && !self.in_work.contains(&this)
                && !self.waiting.contains(&this)
        };
        let next = self.wanted.iter().position(is_free)?;
        let asked = self.wanted.remove(next);
        self.in_work.push((asked.layer, asked.tile));
        Some(asked)
    }
}

impl Downloads {
    pub fn new() -> Self {
        let (sender, arrived) = channel();
        Downloads {
            shared: Arc::default(),
            arrived,
            sender,
            is_started: false,
        }
    }

    /// Replaces what was wanted before. The threads start with the first tile.
    pub fn want(&mut self, wanted: Vec<Asked>, web: &SharedWeb, context: &egui::Context) {
        if !self.is_started {
            if wanted.is_empty() {
                return;
            }
            self.is_started = true;
            for _ in 0..THREADS {
                let (shared, sender) = (self.shared.clone(), self.sender.clone());
                let (web, context) = (web.clone(), context.clone());
                thread::spawn(move || work(&shared, &sender, &web, &context));
            }
        }
        self.shared.lock().wanted = wanted;
        self.shared.changed.notify_all();
    }

    pub fn next(&self) -> Option<Arrived> {
        let arrived = self.arrived.try_recv().ok()?;
        let this = (arrived.asked.layer, arrived.asked.tile);
        let mut state = self.shared.lock();
        state.waiting.retain(|other| *other != this);
        (state.wanted).retain(|other| (other.layer, other.tile) != this);
        Some(arrived)
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        let state = self.shared.lock();
        state.wanted.is_empty() && state.in_work.is_empty() && state.waiting.is_empty()
    }
}

/// A thread that waits for a service ends once it has answered or has taken too long. Nobody waits for it.
impl Drop for Downloads {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.changed.notify_all();
    }
}

fn work(shared: &Shared, sender: &Sender<Arrived>, web: &SharedWeb, context: &egui::Context) {
    loop {
        let mut state = shared.lock();
        let asked = loop {
            if state.stop {
                return;
            }
            match state.take() {
                Some(asked) => break asked,
                None => {
                    state = (shared.changed.wait(state)).unwrap_or_else(PoisonError::into_inner);
                }
            }
        };
        drop(state);
        let get = || web.get().tile(&asked.service, asked.tile);
        let result = match catch_unwind(AssertUnwindSafe(get)) {
            Ok(result) => result.map_err(|error| error.to_string()),
            Err(_) => Err("getting a tile stopped unexpectedly".into()),
        };
        let done = (asked.layer, asked.tile);
        let mut state = shared.lock();
        state.in_work.retain(|other| *other != done);
        state.waiting.push(done);
        drop(state);
        let _ = sender.send(Arrived { asked, result });
        // Another tile of the layer may go now.
        shared.changed.notify_all();
        context.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use geotiffy_core::{BasemapLayer, LayerData, Map};

    use super::*;

    #[test]
    fn a_tile_that_has_arrived_is_not_asked_for_again_unless_the_window_then_wants_it() {
        let service = Service::own("Mine", "http://127.0.0.1:9/{z}/{x}/{y}.png", 19, "").unwrap();
        let data = LayerData::Basemap(Box::new(BasemapLayer {
            service: service.clone(),
        }));
        let asked = Asked {
            layer: Map::default().add("Mine", data),
            service: Arc::new(service),
            tile: TileNumber {
                level: 3,
                x: 4,
                y: 5,
            },
        };
        // As a thread leaves it when the window has wanted the tile once more in the meantime.
        let downloads = Downloads::new();
        let this = (asked.layer, asked.tile);
        downloads.shared.lock().waiting.push(this);
        downloads.shared.lock().wanted.push(asked.clone());
        let arrived = Arrived {
            asked: asked.clone(),
            result: Ok(None),
        };
        downloads.sender.send(arrived).unwrap();
        assert!(downloads.shared.lock().take().is_none());
        assert!(downloads.next().is_some());
        assert!(downloads.shared.lock().take().is_none());

        downloads.shared.lock().wanted.push(asked);
        assert!(downloads.shared.lock().take().is_some());
    }
}
