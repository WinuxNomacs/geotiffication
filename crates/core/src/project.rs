//! Projects: the layers of a map with their order and styles, its coordinate system and its view, as one file.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::ops::ControlFlow;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::basemap::{Basemap, Service, Tiles};
use crate::crs::Crs;
use crate::error::{Error, Result, printable};
use crate::features::{Features, MOST_MEMORY};
use crate::job::OnProgress;
use crate::map_picture::{Drawn, draw_map};
use crate::new_file::NewFile;
use crate::placed::{Area, Drawing, PlacedRaster};
use crate::placed_features::{PlacedFeatures, VectorStyle};
use crate::raster::Raster;
use crate::style::Style;
use crate::style_file::Document;
use crate::web::Web;

/// The ending of a project's name, without the dot.
pub const PROJECT_ENDING: &str = "geotiffy";

/// The most layers in a project.
pub const MOST_LAYERS: usize = 1000;

/// Raised when an older program could not read the file any more. A project is written as the lowest version that can
/// hold it, which the programs before the later ones read: 1 without basemaps, and 2 without vector layers.
const VERSION: u32 = 3;
const VERSION_WITHOUT_VECTORS: u32 = 2;
const VERSION_WITHOUT_BASEMAPS: u32 = 1;

/// Far more than the largest project that can be made: a thousand layers with large styles.
const MOST_BYTES: u64 = 64 * 1024 * 1024;

/// The most characters in the name of a layer.
const LONGEST_NAME: usize = 1000;

/// The most bytes in the name of a file.
const LONGEST_PATH: usize = 4096;

/// What a map consists of.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    /// `None` until a layer sets it.
    pub crs: Option<Crs>,
    /// The part of the map in view, in its coordinate system. `None` when nothing is shown yet.
    pub view: Option<Area>,
    /// From the top down.
    pub layers: Vec<ProjectLayer>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectLayer {
    pub name: String,
    pub is_visible: bool,
    /// From 0, which is see-through, to 1.
    pub opacity: f32,
    pub content: LayerContent,
}

/// What a layer of a project shows.
#[derive(Debug, Clone, PartialEq)]
pub enum LayerContent {
    /// A raster. The file is absolute: a project names it relative to its own folder when it can.
    File { file: PathBuf, style: Style },
    /// A basemap. Of a service that a user added, a project keeps the address without what follows `?`, which can hold
    /// a key, so such a service is not drawn from a project alone.
    Basemap(Service),
    /// Points, lines and polygons of a file, which is named as that of a raster is. `assumed` is the coordinate system its
    /// numbers are taken to be in when the file names none, and `None` stands for that of the map.
    Vector {
        file: PathBuf,
        style: VectorStyle,
        assumed: Option<Crs>,
    },
}

/// How many pixels a picture of a map has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureSize {
    /// The longer side has at most this many, and they are no finer than those of the finest raster.
    Longest(usize),
    /// Width and height.
    Exactly(usize, usize),
}

impl From<usize> for PictureSize {
    fn from(longest_side: usize) -> Self {
        PictureSize::Longest(longest_side)
    }
}

/// A picture of a map, with the credits of the services it shows, and what was left out of it.
#[derive(Debug)]
pub struct MapPicture {
    pub drawing: Drawing,
    pub credits: Vec<String>,
    pub notes: Vec<String>,
}

impl ProjectLayer {
    /// The file it shows, if it shows one.
    pub fn file(&self) -> Option<&Path> {
        match &self.content {
            LayerContent::File { file, .. } | LayerContent::Vector { file, .. } => Some(file),
            LayerContent::Basemap(_) => None,
        }
    }

    /// The style of its raster, if it shows one.
    pub fn style(&self) -> Option<&Style> {
        match &self.content {
            LayerContent::File { style, .. } => Some(style),
            LayerContent::Basemap(_) | LayerContent::Vector { .. } => None,
        }
    }

    /// The computer other than this one that its file lies on, if it does.
    pub fn computer(&self) -> Option<String> {
        computer(self.file()?)
    }
}

impl Project {
    /// Whether a file is a project, as the ending of its name says.
    pub fn is_project(file: &Path) -> bool {
        (file.extension()).is_some_and(|ending| ending.eq_ignore_ascii_case(PROJECT_ENDING))
    }

    /// Writes the project as a file. A failure leaves an existing one as it was, and the files of its layers are never
    /// replaced.
    pub fn save(&self, file: &Path, overwrite: bool) -> Result<()> {
        let save = || {
            if !Project::is_project(file) {
                let text = format!("its name must end in .{PROJECT_ENDING}");
                return Err(Error::new(text));
            }
            let file = std::path::absolute(file).map_err(|error| Error::new(error.to_string()))?;
            let folder = file.parent().unwrap_or(Path::new(""));
            let text = serde_json::to_string_pretty(&self.document(folder)?)
                .map_err(|error| Error::new(error.to_string()))?;
            let new = NewFile::create(&file, &self.near_files(&file), overwrite)?;
            File::create_new(new.path())
                .and_then(|mut file| {
                    file.write_all(text.as_bytes())?;
                    file.write_all(b"\n")
                })
                .map_err(|error| Error::new(error.to_string()))?;
            new.finish()
        };
        save().map_err(|error: Error| {
            error.context(format_args!("cannot save the project {}", file.display()))
        })
    }

    /// The files of the layers that the project could replace. To look at one on another computer would connect to that
    /// computer, which the user may just have refused.
    fn near_files(&self, project: &Path) -> Vec<&Path> {
        let name = |file: &Path| computer(file).map(|name| name.to_lowercase());
        let own = name(project);
        (self.layers.iter().filter_map(ProjectLayer::file))
            .filter(|file| name(file).is_none_or(|name| Some(name) == own))
            .collect()
    }

    /// Reads a project. Its layers' files are not looked at: one that is missing is for the caller to show.
    pub fn load(file: &Path) -> Result<Project> {
        read(file).map_err(|error| {
            error.context(format_args!("cannot open the project {}", file.display()))
        })
    }

    /// The computers other than this one that the files of the layers lie on, and that opening them would connect to.
    /// Windows offers them the user's login when it does. Files beside the project lie where it does, and are not
    /// counted.
    pub fn other_computers(&self, project: &Path) -> Vec<String> {
        let own = computer(project).map(|name| name.to_lowercase());
        let mut names: Vec<String> = (self.layers.iter())
            .filter_map(ProjectLayer::computer)
            .filter(|name| Some(name.to_lowercase()) != own)
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup_by_key(|name| name.to_lowercase());
        names
    }

    /// Draws the shown layers over each other, with their styles, over the view or else everything. Basemaps are downloaded
    /// through `web`; tiles that cannot be are left out, and said so in the notes. A service that a user added is drawn only
    /// when it is among `own`, the services this computer knows by the same name and address: a project alone never makes
    /// the program connect to an address it names. Without a coordinate system, the map has that of its lowest raster that
    /// has one, or else of its lowest vector layer. The progress is that of the tiles: for each basemap it goes from 0 to 1.
    /// Vector files are read whole before, which stops when the progress says so.
    pub fn draw(
        &self,
        size: impl Into<PictureSize>,
        web: &Web,
        own: &[Service],
        on_progress: OnProgress,
    ) -> Result<MapPicture> {
        enum Shown {
            Raster(Style, f32, Box<PlacedRaster>),
            Basemap(Basemap, f32),
            Vector(VectorStyle, f32, Arc<PlacedFeatures>),
        }
        let mut notes = Vec::new();
        let layers = self.layers.iter().rev();
        let layers: Vec<&ProjectLayer> = layers
            .filter(|layer| layer.is_visible && layer.opacity > 0.0)
            .collect();
        let cannot = |file: &Path, error: Error| {
            error.context(format_args!("cannot draw {}", file.display()))
        };
        let mut rasters = Vec::new();
        let mut vectors = Vec::new();
        // Each file is read once, however many layers show it, and all of them together may hold as much as one alone:
        // a project is a small file that only has to name large ones.
        let mut read: HashMap<&Path, Arc<Features>> = HashMap::new();
        let too_much = || {
            Error::new(format!(
                "the layers of points, lines and polygons hold too much together: more than {} MB of memory",
                MOST_MEMORY / (1024 * 1024)
            ))
        };
        let mut memory = 0;
        for layer in &layers {
            match &layer.content {
                LayerContent::File { file, style } => {
                    let raster = Raster::open(file).and_then(|raster| {
                        style.check(raster.info())?;
                        Ok(raster)
                    });
                    rasters.push(raster.map_err(|error| cannot(file, error))?);
                }
                LayerContent::Vector {
                    file,
                    assumed,
                    style,
                } => {
                    if !style.is_possible() {
                        return Err(Error::new(format!(
                            "cannot draw {}: its lines, points or fill have a size that makes no sense",
                            file.display()
                        )));
                    }
                    // Only whether to stop is passed on: the progress is that of the tiles.
                    let mut stop = |_| match on_progress(0.0) {
                        ControlFlow::Continue(()) => ControlFlow::Continue(()),
                        ControlFlow::Break(()) => ControlFlow::Break(()),
                    };
                    let features = match read.get(file.as_path()) {
                        Some(features) => features.clone(),
                        None => {
                            let features = Arc::new(Features::open(file, &mut stop)?);
                            memory += features.memory();
                            if memory > MOST_MEMORY {
                                return Err(too_much());
                            }
                            read.insert(file, features.clone());
                            features
                        }
                    };
                    // A file that names its coordinate system has no use for an assumed one.
                    let assumed = match features.info().crs {
                        Some(_) => None,
                        None => assumed.as_ref(),
                    };
                    vectors.push((features, assumed));
                }
                LayerContent::Basemap(_) => {}
            }
        }
        let of_vector = |(features, assumed): &(Arc<Features>, Option<&Crs>)| {
            features.info().crs.as_ref().or(*assumed).cloned()
        };
        let crs = (self.crs.clone())
            .or_else(|| rasters.iter().find_map(|raster| raster.info().crs.clone()))
            .or_else(|| vectors.iter().find_map(of_vector));
        let mut rasters = rasters.into_iter();
        let mut vectors = vectors.into_iter();
        // Placed once too, when layers show the same file in the same way.
        let mut placed_before: Vec<(Arc<Features>, Option<&Crs>, Arc<PlacedFeatures>)> = Vec::new();
        let mut shown = Vec::new();
        let mut empty = None;
        for layer in layers {
            match &layer.content {
                LayerContent::File { file, style } => {
                    let raster = rasters.next().expect("each has been opened above");
                    let placed = PlacedRaster::new(raster, crs.as_ref())
                        .map_err(|error| cannot(file, error))?;
                    shown.push(Shown::Raster(style.clone(), layer.opacity, placed.into()));
                }
                LayerContent::Vector { file, style, .. } => {
                    let (features, assumed) = vectors.next().expect("each has been opened above");
                    let before = placed_before.iter().find(|(other, other_assumed, _)| {
                        Arc::ptr_eq(other, &features) && *other_assumed == assumed
                    });
                    let placed = match before {
                        Some((.., placed)) => placed.clone(),
                        None => {
                            // Each further placement of a file holds its corners once more.
                            if placed_before
                                .iter()
                                .any(|(other, ..)| Arc::ptr_eq(other, &features))
                            {
                                memory += features.memory();
                            }
                            if memory > MOST_MEMORY {
                                return Err(too_much());
                            }
                            let placed =
                                PlacedFeatures::new(features.clone(), assumed, crs.as_ref())
                                    .map_err(|error| cannot(file, error))?;
                            let placed = Arc::new(placed);
                            placed_before.push((features, assumed, placed.clone()));
                            placed
                        }
                    };
                    if placed.extent().is_none() {
                        empty.get_or_insert((file, placed.missing()));
                    }
                    if placed.missing() > 0 {
                        notes.push(format!(
                            "{} features of {} are left out: the coordinate system of the map cannot show them",
                            placed.missing(),
                            file.display()
                        ));
                    }
                    shown.push(Shown::Vector(*style, layer.opacity, placed));
                }
                LayerContent::Basemap(kept) => {
                    let known = own.iter().find(|known| known.is_same(kept));
                    let service = match (&kept.key, known) {
                        (Some(_), _) => kept,
                        (None, Some(known)) => known,
                        (None, None) => {
                            notes.push(format!(
                                "the basemap {} is left out: it is a service that a user added, and this computer \
                                 does not know it",
                                kept.name
                            ));
                            continue;
                        }
                    };
                    let crs = crs.as_ref().ok_or_else(|| {
                        Error::new(format!(
                            "cannot draw the basemap {}: the map has no coordinate system",
                            service.name
                        ))
                    })?;
                    shown.push(Shown::Basemap(
                        Basemap::new(service.clone(), crs)?,
                        layer.opacity,
                    ));
                }
            }
        }
        let placed: Vec<Placed> = (shown.iter())
            .map(|shown| match shown {
                Shown::Raster(style, opacity, raster) => Placed::Raster(raster, style, *opacity),
                Shown::Basemap(basemap, opacity) => Placed::Basemap(basemap, *opacity),
                Shown::Vector(style, opacity, features) => {
                    Placed::Vector(features, style, *opacity)
                }
            })
            .collect();
        // Without a view, the picture shows all that the layers cover: say which file covers nothing.
        let covers = |placed: &Placed| match placed {
            Placed::Raster(..) => true,
            Placed::Vector(features, ..) => features.extent().is_some(),
            Placed::Basemap(..) => false,
        };
        if let (None, Some((file, missing))) = (self.view, empty)
            && !placed.iter().any(covers)
        {
            return Err(cannot(
                file,
                Error::new(match missing {
                    0 => "it holds no points, lines or polygons",
                    _ => "the coordinate system of the map can show none of its features",
                }),
            ));
        }
        let mut drawn = draw_placed(&placed, self.view, size.into(), web, on_progress)?;
        notes.append(&mut drawn.notes);
        Ok(MapPicture { notes, ..drawn })
    }

    fn document(&self, folder: &Path) -> Result<ProjectFile> {
        // What could not be opened again.
        if self.layers.len() > MOST_LAYERS {
            return Err(Error::new(format!("it has more than {MOST_LAYERS} layers")));
        }
        if let Some(view) = self.view
            && !([view.west, view.south, view.east, view.north].iter()).all(|it| it.is_finite())
        {
            return Err(Error::new("its view has no end"));
        }
        let is_impossible = |layer: &ProjectLayer| {
            let is_look_possible = match &layer.content {
                LayerContent::Vector { style, .. } => style.is_possible(),
                _ => true,
            };
            !((0.0..=1.0).contains(&layer.opacity) && is_look_possible)
        };
        if let Some(place) = self.layers.iter().position(is_impossible) {
            return Err(Error::new(format!(
                "layer {} has an opacity, a width or a size that makes no sense",
                place + 1
            )));
        }
        let is_too_long = |layer: &ProjectLayer| layer.name.chars().count() > LONGEST_NAME;
        if let Some(place) = self.layers.iter().position(is_too_long) {
            return Err(Error::new(format!(
                "layer {} has too long a name",
                place + 1
            )));
        }
        let layers = self.layers.iter().map(|layer| {
            let mut entry = LayerEntry {
                file: None,
                name: layer.name.clone(),
                shown: layer.is_visible,
                opacity: layer.opacity,
                style: None,
                basemap: None,
                vector: None,
            };
            let name = |file: &Path| match relative(file, folder) {
                Some(name) => Ok(name),
                None => (file.to_str())
                    .map(str::to_owned)
                    .ok_or_else(|| Error::new(format!("the name {} is not text", file.display()))),
            };
            match &layer.content {
                LayerContent::File { file, style } => {
                    entry.file = Some(name(file)?);
                    entry.style = Some(Document::of(style));
                }
                LayerContent::Vector {
                    file,
                    style,
                    assumed,
                } => {
                    entry.file = Some(name(file)?);
                    entry.vector = Some(VectorEntry {
                        colour: style.colour_text(),
                        line_width: style.width,
                        point_size: style.size,
                        fill: style.fill,
                        // One that cannot be written down whole is left out, as that of the map is.
                        crs: assumed.as_ref().and_then(System::of),
                    });
                }
                LayerContent::Basemap(service) => entry.basemap = Some(BasemapEntry::of(service)),
            }
            Ok(entry)
        });
        let has = |is_one: fn(&LayerContent) -> bool| {
            self.layers.iter().any(|layer| is_one(&layer.content))
        };
        Ok(ProjectFile {
            geotiffy_project: if has(|content| matches!(content, LayerContent::Vector { .. })) {
                VERSION
            } else if has(|content| matches!(content, LayerContent::Basemap(_))) {
                VERSION_WITHOUT_VECTORS
            } else {
                VERSION_WITHOUT_BASEMAPS
            },
            // A system that cannot be written down whole is left out: the first layer sets it again.
            crs: self.crs.as_ref().and_then(System::of),
            view: self.view.map(|area| View {
                west: area.west,
                south: area.south,
                east: area.east,
                north: area.north,
            }),
            layers: layers.collect::<Result<_>>()?,
        })
    }
}

impl PlacedRaster {
    /// Draws a part of a map with a basemap under this raster, whose tiles are downloaded as by [`Project::draw`]. `map` is
    /// what the raster was placed on.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_over(
        &self,
        service: &Service,
        map: Option<&Crs>,
        style: &Style,
        area: Area,
        (width, height): (usize, usize),
        web: &Web,
        on_progress: OnProgress,
    ) -> Result<MapPicture> {
        let info = self.raster().info();
        let own = info.crs.as_ref().ok_or_else(|| {
            Error::new(format!(
                "cannot draw a basemap under {}: it has no coordinate system",
                info.path.display()
            ))
        })?;
        let basemap = Basemap::new(service.clone(), map.unwrap_or(own))?;
        let layers = [
            Placed::Basemap(&basemap, 1.0),
            Placed::Raster(self, style, 1.0),
        ];
        draw_placed(
            &layers,
            Some(area),
            PictureSize::Exactly(width, height),
            web,
            on_progress,
        )
    }
}

/// A layer of a picture, with its opacity.
enum Placed<'a> {
    Raster(&'a PlacedRaster, &'a Style, f32),
    Basemap(&'a Basemap, f32),
    Vector(&'a PlacedFeatures, &'a VectorStyle, f32),
}

/// Draws layers over each other, the first one at the bottom, over an area or else all that the rasters and features cover.
fn draw_placed(
    layers: &[Placed],
    area: Option<Area>,
    size: PictureSize,
    web: &Web,
    on_progress: OnProgress,
) -> Result<MapPicture> {
    let rasters = || {
        layers.iter().filter_map(|layer| match layer {
            Placed::Raster(raster, ..) => Some(*raster),
            Placed::Basemap(..) | Placed::Vector(..) => None,
        })
    };
    let of_features = || {
        layers.iter().filter_map(|layer| match layer {
            Placed::Vector(features, ..) => features.extent(),
            _ => None,
        })
    };
    let everything = rasters()
        .map(|raster| raster.extent())
        .chain(of_features())
        .reduce(|all, extent| all.with(&extent))
        .map(Area::with_a_size);
    // Lines and points reach beyond their corners by half their width: a picture of everything has room for them, and
    // for their soft edge. A look without lines and points needs none.
    let reach = layers.iter().filter_map(|layer| match layer {
        Placed::Vector(features, style, _) if features.extent().is_some() => {
            let widest = f64::from(style.width.max(style.size));
            Some(if widest > 0.0 {
                widest / 2.0 + 1.0
            } else {
                0.0
            })
        }
        _ => None,
    });
    let reach = reach.reduce(f64::max).unwrap_or(0.0);
    let sides = match size {
        PictureSize::Exactly(width, height) => width.min(height),
        PictureSize::Longest(longest_side) => longest_side,
    } as f64;
    let everything = everything.map(|all| {
        let inside = sides - 2.0 * reach;
        let Some(features) = of_features().reduce(|all, extent| all.with(&extent)) else {
            return all;
        };
        if reach == 0.0 || inside < sides / 2.0 {
            return all;
        }
        // Only where the features are: rasters that reach farther keep the picture as it is.
        let margin = all.width().max(all.height()) / inside * reach;
        all.with(&Area {
            west: features.west - margin,
            south: features.south - margin,
            east: features.east + margin,
            north: features.north + margin,
        })
    });
    let Some(area) = area.or(everything) else {
        return Err(Error::new("the project shows nothing to draw"));
    };
    let (width, height) = match size {
        PictureSize::Exactly(width, height) => (width, height),
        PictureSize::Longest(longest_side) => {
            // Without a raster, nothing is too fine.
            let finest = rasters()
                .map(PlacedRaster::pixel_size)
                .reduce(f64::min)
                .unwrap_or(0.0);
            let longest = area.width().max(area.height());
            let pixel = (longest / longest_side.max(1) as f64).max(finest);
            let side =
                |length: f64| ((length / pixel).round() as usize).clamp(1, longest_side.max(1));
            (side(area.width()), side(area.height()))
        }
    };

    let (mut credits, mut notes): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let found = layers
        .iter()
        .map(|layer| match layer {
            Placed::Raster(raster, style, _) => Ok((Some(raster.find_ranges(style, area)?), None)),
            Placed::Vector(..) => Ok((None, None)),
            Placed::Basemap(basemap, _) => {
                let service = basemap.service();
                let Some(level) = basemap.level(area, width, height) else {
                    return Ok((None, None));
                };
                let needed = basemap.needed(area, width, height, level);
                let (tiles, errors) = web.tiles(service, &needed, on_progress)?;
                let is_new = !service.credit.is_empty() && !credits.contains(&service.credit);
                if is_new && !tiles.is_empty() {
                    credits.push(service.credit.clone());
                }
                if let Some(first) = errors.first() {
                    notes.push(format!(
                        "{} of the {} tiles of {} are missing: {first}",
                        errors.len(),
                        needed.len(),
                        service.name
                    ));
                }
                Ok((None, Some((level, tiles))))
            }
        })
        .collect::<Result<Vec<(Option<Style>, Option<(u8, Tiles)>)>>>()?;
    let drawn: Vec<Drawn> = (layers.iter().zip(&found))
        .filter_map(|(layer, (style, tiles))| match (layer, style, tiles) {
            (&Placed::Raster(raster, _, opacity), Some(style), _) => Some(Drawn::Raster {
                raster,
                style,
                opacity,
            }),
            (&Placed::Basemap(basemap, opacity), _, Some((level, tiles))) => Some(Drawn::Basemap {
                basemap,
                level: *level,
                tiles,
                opacity,
            }),
            (&Placed::Vector(features, style, opacity), ..) => Some(Drawn::Vector {
                features,
                style,
                opacity,
            }),
            _ => None,
        })
        .collect();
    Ok(MapPicture {
        drawing: draw_map(&drawn, area, width, height)?,
        credits,
        notes,
    })
}

fn read(file: &Path) -> Result<Project> {
    let cannot = |error: std::io::Error| Error::new(error.to_string());
    let about = fs::metadata(file).map_err(cannot)?;
    if !about.is_file() {
        return Err(Error::new("it is not a file"));
    }
    let mut text = Vec::new();
    // One byte more than allowed, since the file can grow after it has been looked at.
    let reader = File::open(file).map_err(cannot)?;
    (reader.take(MOST_BYTES + 1).read_to_end(&mut text)).map_err(cannot)?;
    if text.len() as u64 > MOST_BYTES {
        return Err(Error::new("it is too large for a project"));
    }
    let file = std::path::absolute(file).map_err(cannot)?;
    parse(&text, file.parent().unwrap_or(Path::new("")))
}

fn parse(text: &[u8], folder: &Path) -> Result<Project> {
    let damaged = |error: serde_json::Error| {
        Error::new(format!("it is damaged: {}", printable(&error.to_string())))
    };
    let header: Header = serde_json::from_slice(text).map_err(damaged)?;
    match header.geotiffy_project {
        None => return Err(Error::new("it is not a project made by Geotiffy")),
        Some(version) if version > VERSION => {
            return Err(Error::new("it was made by a later version of Geotiffy"));
        }
        Some(_) => {}
    }
    let document: ProjectFile = serde_json::from_slice(text).map_err(damaged)?;
    let nonsense = || Error::new("it is damaged: some of its numbers make no sense");
    if document.layers.len() > MOST_LAYERS {
        return Err(Error::new(format!("it has more than {MOST_LAYERS} layers")));
    }
    let crs = document.crs.map(System::crs).transpose()?;
    let view = match document.view {
        Some(View {
            west,
            south,
            east,
            north,
        }) => {
            let is_real = [west, south, east, north].iter().all(|it| it.is_finite());
            if !is_real || west >= east || south >= north {
                return Err(nonsense());
            }
            Some(Area {
                west,
                south,
                east,
                north,
            })
        }
        None => None,
    };
    let layers = document
        .layers
        .into_iter()
        .enumerate()
        .map(|(place, entry)| {
            let wrong = |what: &str| Error::new(format!("layer {} {what}", place + 1));
            if !(0.0..=1.0).contains(&entry.opacity) {
                return Err(nonsense());
            }
            if entry.name.chars().count() > LONGEST_NAME {
                return Err(wrong("has too long a name"));
            }
            let content = match (entry.file, entry.style, entry.basemap, entry.vector) {
                (Some(file), None, None, Some(vector)) => {
                    let colour = VectorStyle::colour_from(&vector.colour)
                        .ok_or_else(|| wrong("has a colour that is not written as #rrggbb"))?;
                    let style = VectorStyle {
                        colour,
                        width: vector.line_width,
                        size: vector.point_size,
                        fill: vector.fill,
                    };
                    if !style.is_possible() {
                        return Err(nonsense());
                    }
                    let file = resolve(&file, folder)
                        .ok_or_else(|| wrong("names its file in a way that is not allowed"))?;
                    // The window, the commands and Python know such a file by its name, and so does a project.
                    if !Features::is_named_so(&file) {
                        return Err(wrong(
                            "has the look of points, lines and polygons, but its file is not named as one of those",
                        ));
                    }
                    LayerContent::Vector {
                        file,
                        style,
                        assumed: vector.crs.map(System::crs).transpose()?,
                    }
                }
                (Some(file), Some(style), None, None) => {
                    if !style.is_known() {
                        return Err(wrong("has a style made by a later version of Geotiffy"));
                    }
                    LayerContent::File {
                        style: style
                            .style()
                            .ok_or_else(|| wrong("has a style that is damaged"))?,
                        file: resolve(&file, folder)
                            .ok_or_else(|| wrong("names its file in a way that is not allowed"))?,
                    }
                }
                (None, None, Some(basemap), None) => {
                    LayerContent::Basemap(basemap.service().map_err(|error| {
                        wrong(&format!("shows a basemap that cannot be used: {error}"))
                    })?)
                }
                _ => return Err(wrong("is neither a raster with its style, nor a vector file with its look, nor a basemap")),
            };
            Ok(ProjectLayer {
                name: printable(&entry.name),
                is_visible: entry.shown,
                opacity: entry.opacity,
                content,
            })
        });
    Ok(Project {
        crs,
        view,
        layers: layers.collect::<Result<_>>()?,
    })
}

/// The name of a file, from the folder of the project.
fn resolve(name: &str, folder: &Path) -> Option<PathBuf> {
    if name.is_empty() || name.len() > LONGEST_PATH || name.contains('\0') {
        return None;
    }
    let given = Path::new(name);
    let file = if given.is_absolute() {
        given.to_owned()
    } else {
        // Written with forward slashes on every system. `..` is taken away here, so that the name is saved the same way
        // again.
        let mut file = folder.to_owned();
        for part in name.split('/') {
            match part {
                "" | "." => {}
                ".." => _ = file.pop(),
                part => file.push(part),
            }
        }
        file
    };
    // Windows reaches devices and other computers through names such as `\\.\` and `\\?\GLOBALROOT\`.
    let is_allowed = match file.components().next() {
        Some(Component::Prefix(prefix)) => matches!(
            prefix.kind(),
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(..) | Prefix::VerbatimUNC(..)
        ),
        _ => file.is_absolute(),
    };
    is_allowed.then_some(file)
}

/// The name of `file` from `folder`, both absolute, with forward slashes. `None` when it lies outside the folder: it is
/// named in full then, so that it is still found when the folder moves.
fn relative(file: &Path, folder: &Path) -> Option<String> {
    let file: Vec<Component> = file.components().collect();
    let folder: Vec<Component> = folder.components().collect();
    let is_same = |(one, other): (&Component, &Component)| match cfg!(windows) {
        true => one.as_os_str().eq_ignore_ascii_case(other.as_os_str()),
        false => one == other,
    };
    let common = file
        .iter()
        .zip(&folder)
        .take_while(|&pair| is_same(pair))
        .count();
    if common < folder.len() {
        return None;
    }
    let mut parts = Vec::new();
    for component in &file[common..] {
        match component {
            Component::Normal(name) => parts.push(name.to_str()?),
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

/// The computer that a file lies on, when it is not this one.
fn computer(file: &Path) -> Option<String> {
    match file.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::UNC(server, _) | Prefix::VerbatimUNC(server, _) => {
                Some(server.to_string_lossy().into_owned())
            }
            _ => None,
        },
        _ => None,
    }
}

/// Read first, since a later version may say the rest in another way.
#[derive(Deserialize)]
struct Header {
    geotiffy_project: Option<u32>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectFile {
    geotiffy_project: u32,
    crs: Option<System>,
    view: Option<View>,
    layers: Vec<LayerEntry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct System {
    /// For people who read the file.
    name: String,
    epsg: Option<i32>,
    /// PROJJSON.
    definition: Option<serde_json::Value>,
}

impl System {
    fn of(crs: &Crs) -> Option<System> {
        let definition = (crs.definition().ok()).and_then(|text| serde_json::from_str(text).ok());
        (definition.is_some() || crs.epsg.is_some()).then(|| System {
            name: crs.name.clone(),
            epsg: crs.epsg,
            definition,
        })
    }

    fn crs(self) -> Result<Crs> {
        match (self.definition, self.epsg) {
            (Some(definition @ serde_json::Value::Object(_)), _) => {
                Crs::from_projjson(&definition.to_string())
            }
            (None, Some(code)) => {
                let code = u32::try_from(code)
                    .map_err(|_| Error::new("its coordinate system is not one that can be read"))?;
                Crs::from_epsg(code)
            }
            _ => Err(Error::new(
                "its coordinate system is not one that can be read",
            )),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct View {
    west: f64,
    south: f64,
    east: f64,
    north: f64,
}

/// A raster file with its style, a vector file with how it looks, or a basemap.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LayerEntry {
    /// Relative to the project, with forward slashes, or absolute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    name: String,
    shown: bool,
    opacity: f32,
    /// As in a style file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    style: Option<Document>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    basemap: Option<BasemapEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vector: Option<VectorEntry>,
}

/// How the points, lines and polygons of a file look. Sizes are in pixels.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VectorEntry {
    /// As `#rrggbb`.
    colour: String,
    line_width: f32,
    point_size: f32,
    /// How much of what lies below a fill hides, from 0 to 1.
    fill: f32,
    /// What the numbers of a file that names no coordinate system are taken to be in. Without it, that of the map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    crs: Option<System>,
}

/// A listed service by its word, or one a user added by its address without what follows `?`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BasemapEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    service: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    finest_level: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credit: Option<String>,
}

impl BasemapEntry {
    fn of(service: &Service) -> BasemapEntry {
        match &service.key {
            Some(key) => BasemapEntry {
                service: Some(key.clone()),
                name: None,
                address: None,
                finest_level: None,
                credit: None,
            },
            None => BasemapEntry {
                service: None,
                name: Some(service.name.clone()),
                address: Some(service.address().to_owned()),
                finest_level: Some(service.finest_level),
                credit: Some(service.credit.clone()),
            },
        }
    }

    fn service(self) -> Result<Service> {
        match self {
            BasemapEntry {
                service: Some(key),
                name: None,
                address: None,
                finest_level: None,
                credit: None,
            } => Service::find(&key)
                .ok_or_else(|| Error::new("this version of Geotiffy does not know its service")),
            BasemapEntry {
                service: None,
                name: Some(name),
                address: Some(address),
                finest_level,
                credit,
            } => Service::kept(
                &name,
                &address,
                finest_level.unwrap_or(19),
                credit.as_deref().unwrap_or_default(),
            ),
            _ => Err(Error::new(
                "it names its service in a way that is not allowed",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn saving_a_project_does_not_connect_to_the_computers_of_its_layers() {
        let layer = |file: &str| ProjectLayer {
            content: LayerContent::File {
                file: file.into(),
                style: Style::grey(crate::style::Channel::new(1, crate::style::Rule::USUAL)),
            },
            name: String::new(),
            is_visible: true,
            opacity: 1.0,
        };
        let [near, server, other] = [r"C:\maps\a.tif", r"\\Server\maps\b.tif", r"\\other\c\d.tif"];
        let project = Project {
            crs: None,
            view: None,
            layers: [near, server, other].map(layer).to_vec(),
        };
        let files = |project_file: &str| project.near_files(Path::new(project_file));
        assert_eq!(files(r"C:\maps\survey.geotiffy"), [Path::new(near)]);
        let there = files(r"\\server\maps\survey.geotiffy");
        assert_eq!(there, [near, server].map(Path::new));
    }

    #[test]
    fn files_inside_the_folder_of_the_project_are_named_from_it() {
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        let path = |parts: &[&str]| {
            let mut path = PathBuf::from(root);
            path.extend(parts);
            path
        };
        let folder = path(&["maps", "survey"]);
        let name = |parts: &[&str]| relative(&path(parts), &folder);
        assert_eq!(
            name(&["maps", "survey", "hills.tif"]).as_deref(),
            Some("hills.tif")
        );
        assert_eq!(
            name(&["maps", "survey", "a", "b.tif"]).as_deref(),
            Some("a/b.tif")
        );
        assert_eq!(name(&["maps", "other", "b.tif"]), None);
        assert_eq!(name(&["b.tif"]), None);
        for written in ["hills.tif", "a/b.tif"] {
            let file = resolve(written, &folder).unwrap();
            assert_eq!(relative(&file, &folder).as_deref(), Some(written));
        }
        // As someone may write them by hand.
        assert_eq!(
            resolve("../other/./b.tif", &folder),
            Some(path(&["maps", "other", "b.tif"]))
        );
        if cfg!(windows) {
            assert_eq!(relative(Path::new("D:\\maps\\b.tif"), &folder), None);
            assert_eq!(
                relative(Path::new("c:\\MAPS\\survey\\b.tif"), &folder).as_deref(),
                Some("b.tif")
            );
            let shared = Path::new("\\\\server\\maps\\b.tif");
            assert_eq!(relative(shared, &folder), None);
            assert_eq!(resolve("\\\\.\\pipe\\x", &folder), None);
            assert_eq!(resolve("\\\\?\\GLOBALROOT\\Device\\x", &folder), None);
            assert_eq!(
                resolve("//server/maps/b.tif", &folder),
                Some(PathBuf::from("//server/maps/b.tif"))
            );
        }
        assert_eq!(resolve("", &folder), None);
        assert_eq!(resolve("a\0b", &folder), None);
    }

    #[test]
    fn other_computers_are_those_the_project_does_not_lie_on() {
        let layer = |file: &str| ProjectLayer {
            name: String::new(),
            is_visible: true,
            opacity: 1.0,
            content: LayerContent::File {
                file: file.into(),
                style: Style::grey(crate::style::Channel::new(1, crate::style::Rule::AsStored)),
            },
        };
        let project = Project {
            crs: None,
            view: None,
            layers: [
                "\\\\Far\\maps\\a.tif",
                "\\\\near\\maps\\b.tif",
                "\\\\far\\x\\c.tif",
                "C:\\d.tif",
            ]
            .into_iter()
            .map(layer)
            .collect(),
        };
        let other = project.other_computers(Path::new("\\\\NEAR\\maps\\map.geotiffy"));
        let expected: &[&str] = if cfg!(windows) { &["Far"] } else { &[] };
        assert_eq!(other, expected);
    }
}
