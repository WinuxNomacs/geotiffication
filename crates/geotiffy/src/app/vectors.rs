//! Layers of points, lines and polygons, as the window knows them. Their features are in memory whole, so no file is open
//! while they are drawn.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;
use geotiffy_core::{
    Area, Crs, Features, LayerData, LayerId, PlacedFeatures, VectorLayer, VectorStyle,
};

use super::jobs::{Job, Progress};
use super::reader::{Source, Version, What};
use super::{App, PLACING, basemaps};

/// What the window knows about a vector layer of the map.
pub struct VectorShown {
    pub features: Arc<Features>,
    /// On the map, or the reason why it has no place there.
    pub placed: Result<Arc<PlacedFeatures>, String>,
    /// Of the source that the reader has now.
    pub version: Version,
    /// Why what is shown may be old, or cannot be drawn.
    pub problem: Option<String>,
}

/// A vector file as it has just been read, or placed again.
pub struct OpenedVector {
    pub features: Arc<Features>,
    pub placed: Result<PlacedFeatures, String>,
    /// The coordinate system of the map that it was placed on.
    pub map: Option<Crs>,
}

/// A vector file that is being read to become a layer.
pub struct Opening {
    pub file: PathBuf,
    /// Reading a large file takes a while, and can be stopped.
    pub progress: Progress,
    pub job: Job<Result<OpenedVector, String>>,
    /// How a project says the layer looks, and what its numbers are taken to be in.
    pub look: Option<(VectorStyle, Option<Crs>)>,
    /// What this program wrote the file in, for a file that cannot say so itself.
    pub written_in: Option<Crs>,
}

/// Reads a file whole and places it on a map. Not for the thread of the window.
pub fn open(
    file: &Path,
    assumed: Option<&Crs>,
    map: Option<&Crs>,
    progress: &Progress,
) -> Result<OpenedVector, String> {
    let features = Features::open(file, &mut |done| progress.report(done));
    let features = features.map_err(|error| error.to_string())?;
    Ok(place(Arc::new(features), assumed, map))
}

/// Places features that are in memory already. Converting millions of corners is not for the thread of the window either.
pub fn place(features: Arc<Features>, assumed: Option<&Crs>, map: Option<&Crs>) -> OpenedVector {
    let placed = PlacedFeatures::new(features.clone(), assumed, map);
    OpenedVector {
        features,
        placed: placed.map_err(|error| error.to_string()),
        map: map.cloned(),
    }
}

/// A job that reads the file of a layer again, or only places its features again.
pub struct VectorJob {
    pub layer: LayerId,
    pub is_reload: bool,
    pub job: Job<Result<OpenedVector, String>>,
}

/// The look of a layer as a tile is drawn in. The window counts widths and sizes in points, a tile has the pixels of the
/// screen, and is shown at between half its size and all of it: so that a line is as wide as asked in the middle of that.
pub fn for_tiles(style: VectorStyle, pixels_per_point: f32) -> VectorStyle {
    in_pixels(style, pixels_per_point * std::f32::consts::SQRT_2)
}

/// The look of a layer in a picture that has so many pixels to a point.
pub fn in_pixels(style: VectorStyle, pixels_per_point: f32) -> VectorStyle {
    VectorStyle {
        width: style.width * pixels_per_point,
        size: style.size * pixels_per_point,
        ..style
    }
}

impl App {
    /// Starts reading a vector file, to add it as a layer.
    pub(super) fn open_vector(
        &mut self,
        file: PathBuf,
        look: Option<(VectorStyle, Option<Crs>)>,
        context: &egui::Context,
    ) {
        let progress = Progress::default();
        let (path, map, watched) = (file.clone(), self.map.crs().cloned(), progress.clone());
        let written_in = (self.written_in.iter())
            .find(|(written, _)| look.is_none() && *written == file)
            .map(|(_, crs)| crs.clone());
        let assumed = match &look {
            Some(look) => look.1.clone(),
            None => written_in.clone(),
        };
        let job = Job::start(context, move || {
            open(&path, assumed.as_ref(), map.as_ref(), &watched)
        });
        self.opening_vector = Some(Opening {
            file,
            progress,
            job,
            look,
            written_in,
        });
    }

    /// Takes in a vector file that has been read, as [`App::receive`] does with a raster.
    pub(super) fn receive_opened_vector(&mut self, context: &egui::Context) {
        let Some(opening) = self.opening_vector.take() else {
            return;
        };
        let failed = match opening.job.result() {
            None => return self.opening_vector = Some(opening),
            Some(Some(Ok(opened))) => {
                let added = self.add_vector(opened, opening.look, opening.written_in, context);
                match self.opening_layer.take() {
                    Some(queued) => self.opened_queued(queued, Some(added)),
                    None => self.opened(&opening.file),
                }
                return;
            }
            Some(Some(Err(message))) => message,
            Some(None) => format!("Opening {} stopped unexpectedly", opening.file.display()),
        };
        match self.opening_layer.take() {
            // A layer of a project keeps its place.
            Some(queued) => self.not_opened(queued, failed),
            None => {
                self.forget(&opening.file);
                self.messages.push(failed);
            }
        }
    }

    /// Gives up the vector file that is being read. Says whether there was one.
    pub(super) fn give_up_vector(&mut self) -> bool {
        match self.opening_vector.take() {
            Some(opening) => {
                opening.progress.stop();
                true
            }
            None => false,
        }
    }

    /// Adds a vector file that has been read as a layer.
    fn add_vector(
        &mut self,
        opened: OpenedVector,
        look: Option<(VectorStyle, Option<Crs>)>,
        written_in: Option<Crs>,
        context: &egui::Context,
    ) -> LayerId {
        let info = opened.features.info().clone();
        let name = info.path.file_stem().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        // As with a raster: what was seen of a map that held only basemaps has no meaning in the system this layer sets.
        if self.map.crs().is_none() && basemaps::is_bare(&self.map) && self.opening_layer.is_none()
        {
            self.start_over();
        }
        let is_vector = |layer: &&geotiffy_core::Layer| matches!(layer.data, LayerData::Vector(_));
        let others = self.map.layers().iter().filter(is_vector).count();
        // A file that names its coordinate system needs no other.
        let written_in = written_in.filter(|_| info.crs.is_none());
        let (style, assumed) = look.unwrap_or((VectorStyle::nth(others), written_in));
        let data = LayerData::Vector(Box::new(VectorLayer {
            info,
            style,
            assumed,
        }));
        let layer = self.map.add(name, data);
        let shown = VectorShown {
            features: opened.features.clone(),
            placed: Err(PLACING.into()),
            version: Version { file: 0, style: 0 },
            problem: None,
        };
        self.vectors.insert(layer, shown);
        self.refresh_vector(layer, opened, true, context);
        layer
    }

    /// Shows a vector layer as its file has just been read, or as it has just been placed.
    /// `is_read` says that the file was read, and not only placed again: then what was wrong with it is over.
    fn refresh_vector(
        &mut self,
        layer: LayerId,
        opened: OpenedVector,
        is_read: bool,
        context: &egui::Context,
    ) {
        let Some(LayerData::Vector(vector)) = self.map.layer_mut(layer).map(|it| &mut it.data)
        else {
            return;
        };
        vector.info = opened.features.info().clone();
        let own = vector.crs().cloned();
        // A file that names a coordinate system only now gives it to a map that has none, as a first layer does.
        self.map.follow(layer);
        let map = self.map.crs().cloned();
        // A layer that set the system of the map was placed before the map had one, at its own numbers, which are those of
        // the map now.
        let is_placed_here = opened.map == map || (opened.map.is_none() && own == map);
        let Some(shown) = self.vectors.get_mut(&layer) else {
            return;
        };
        shown.features = opened.features;
        if is_read {
            shown.problem = None;
        }
        shown.placed = match is_placed_here {
            true => opened.placed.map(Arc::new),
            // The map has got another system while the file was being read.
            false => Err(PLACING.into()),
        };
        self.last_number += 1;
        shown.version.file = self.last_number;
        if !is_placed_here {
            self.place_vector_again(layer, context);
        }
        self.draw_vector_anew(layer);
        context.request_repaint();
    }

    /// Has the reader draw a vector layer again, as it looks and lies now.
    pub(super) fn draw_vector_anew(&mut self, layer: LayerId) {
        let Some(LayerData::Vector(vector)) = self.map.layer(layer).map(|it| &it.data) else {
            return;
        };
        let style = vector.style;
        let Some(shown) = self.vectors.get_mut(&layer) else {
            return;
        };
        self.last_number += 1;
        shown.version.style = self.last_number;
        let style = for_tiles(style, self.pixels_per_point);
        let source = shown.placed.as_ref().ok().map(|features| Source {
            version: shown.version,
            what: What::Vector {
                features: features.clone(),
                style,
            },
        });
        self.reader.set_source(layer, source);
    }

    fn assumed(&self, layer: LayerId) -> Option<Crs> {
        match &self.map.layer(layer)?.data {
            LayerData::Vector(vector) => vector.assumed.clone(),
            _ => None,
        }
    }

    /// Places a vector layer on the map as it is now, from the features that are in memory.
    fn place_vector_again(&mut self, layer: LayerId, context: &egui::Context) {
        // A file that is being read again is read once more, and placed on the map as it is now: placing alone would end
        // the reading without a word.
        let is_reloading = |job: &VectorJob| job.layer == layer && job.is_reload;
        if self.vector_jobs.iter().any(is_reloading) {
            return self.reload_vector(layer, context);
        }
        let Some(shown) = self.vectors.get(&layer) else {
            return;
        };
        let (features, assumed) = (shown.features.clone(), self.assumed(layer));
        let map = self.map.crs().cloned();
        let job = Job::start(context, move || {
            Ok(place(features, assumed.as_ref(), map.as_ref()))
        });
        self.vector_jobs.retain(|other| other.layer != layer);
        self.vector_jobs.push(VectorJob {
            layer,
            is_reload: false,
            job,
        });
    }

    /// Places every vector layer again, after the map has got another coordinate system. Until then they are not shown.
    pub(super) fn place_vectors_again(&mut self, context: &egui::Context) {
        let layers: Vec<LayerId> = self.vectors.keys().copied().collect();
        for layer in layers {
            if let Some(shown) = self.vectors.get_mut(&layer) {
                shown.placed = Err(PLACING.into());
                self.last_number += 1;
                shown.version.file = self.last_number;
            }
            self.draw_vector_anew(layer);
            self.place_vector_again(layer, context);
        }
    }

    /// Reads the file of a vector layer again.
    pub(super) fn reload_vector(&mut self, layer: LayerId, context: &egui::Context) {
        let Some(shown) = self.vectors.get(&layer) else {
            return;
        };
        let file = shown.features.info().path.clone();
        let (assumed, map) = (self.assumed(layer), self.map.crs().cloned());
        let job = Job::start(context, move || {
            open(&file, assumed.as_ref(), map.as_ref(), &Progress::default())
        });
        self.vector_jobs.retain(|other| other.layer != layer);
        self.vector_jobs.push(VectorJob {
            layer,
            is_reload: true,
            job,
        });
    }

    pub(super) fn receive_vector_jobs(&mut self, context: &egui::Context) {
        let mut finished = Vec::new();
        self.vector_jobs.retain(|job| match job.job.result() {
            None => true,
            Some(result) => {
                finished.push((job.layer, job.is_reload, result));
                false
            }
        });
        for (layer, is_reload, result) in finished {
            match result.unwrap_or_else(|| Err("Reading it stopped unexpectedly".into())) {
                Ok(opened) => self.refresh_vector(layer, opened, is_reload, context),
                Err(message) => {
                    let Some(shown) = self.vectors.get_mut(&layer) else {
                        continue;
                    };
                    shown.problem = Some(message);
                    // The reading took the place of a job that was placing the layer. What is in memory still has to
                    // get its place.
                    if is_reload && shown.placed.is_err() {
                        self.place_vector_again(layer, context);
                    }
                }
            }
        }
    }

    /// Forgets a vector layer, with all its features.
    pub(super) fn forget_vector(&mut self, layer: LayerId) {
        self.vectors.remove(&layer);
        self.vector_jobs.retain(|other| other.layer != layer);
    }

    /// Where the features of a vector layer lie on the map. `None` when it has no place there, or holds nothing to show.
    pub(super) fn vector_extent(&self, layer: LayerId) -> Option<Area> {
        let placed = self.vectors.get(&layer)?.placed.as_ref().ok()?;
        placed.extent().map(Area::with_a_size)
    }

    /// The part of the map that holds every vector layer.
    pub(super) fn everything_of_vectors(&self) -> Option<Area> {
        (self.vectors.keys())
            .filter_map(|layer| self.vector_extent(*layer))
            .reduce(|all, extent| all.with(&extent))
    }

    /// The files of the vector layers, with the names of their layers.
    pub(super) fn vector_files(&self) -> impl Iterator<Item = (String, PathBuf)> {
        self.map
            .layers()
            .iter()
            .filter_map(|layer| match &layer.data {
                LayerData::Vector(vector) => Some((layer.name.clone(), vector.info.path.clone())),
                _ => None,
            })
    }
}

impl App {
    /// Has every tile laid out and drawn anew. The tiles of vector layers alone begin where their features do; once a
    /// raster has a place they begin where it does, so that its pixels are shown as they are.
    pub(super) fn lay_tiles_anew(&mut self) {
        self.tiles.clear();
        self.division = None;
        // What is asked for names tiles of the old layout, and what is drawn of it must not be taken in.
        self.reader.want(Vec::new());
        let layers: Vec<LayerId> = self.vectors.keys().copied().collect();
        for layer in layers {
            if let Some(shown) = self.vectors.get_mut(&layer) {
                self.last_number += 1;
                shown.version.file = self.last_number;
            }
            self.draw_vector_anew(layer);
        }
    }

    /// Draws the vector layers anew when the screen has got more or fewer pixels to a point.
    pub(super) fn follow_pixels(&mut self, pixels_per_point: f32) {
        if self.pixels_per_point == pixels_per_point {
            return;
        }
        self.pixels_per_point = pixels_per_point;
        let layers: Vec<LayerId> = self.vectors.keys().copied().collect();
        for layer in layers {
            self.draw_vector_anew(layer);
        }
    }
}
