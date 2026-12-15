//! Projects: the layers of a map with their order and styles, its coordinate system and its view, as one file.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf, Prefix};

use serde::{Deserialize, Serialize};

use crate::basemap::{Basemap, Service, Tiles};
use crate::crs::Crs;
use crate::error::{Error, Result, printable};
use crate::map_picture::{Drawn, draw_map};
use crate::new_file::NewFile;
use crate::placed::{Area, Drawing, PlacedRaster};
use crate::raster::Raster;
use crate::style::Style;
use crate::style_file::Document;
use crate::web::Web;

/// The ending of a project's name, without the dot.
pub const PROJECT_ENDING: &str = "geotiffy";

/// The most layers in a project.
pub const MOST_LAYERS: usize = 1000;

/// Raised when an older program could not read the file any more. A project without basemaps is still written as version
/// 1, which the versions before them read.
const VERSION: u32 = 2;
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
}

/// A picture of a map, with the credits of the services it shows, and what was left out of it.
#[derive(Debug)]
pub struct MapPicture {
    pub drawing: Drawing,
    pub credits: Vec<String>,
    pub notes: Vec<String>,
}

impl ProjectLayer {
    /// The raster file it shows, if it shows one.
    pub fn file(&self) -> Option<&Path> {
        match &self.content {
            LayerContent::File { file, .. } => Some(file),
            LayerContent::Basemap(_) => None,
        }
    }

    pub fn style(&self) -> Option<&Style> {
        match &self.content {
            LayerContent::File { style, .. } => Some(style),
            LayerContent::Basemap(_) => None,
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
            let file = std::path::absolute(file).map_err(|error| Error::new(error.to_string()))?;
            let folder = file.parent().unwrap_or(Path::new(""));
            let text = serde_json::to_string_pretty(&self.document(folder)?)
                .map_err(|error| Error::new(error.to_string()))?;
            let sources: Vec<&Path> = self.layers.iter().filter_map(ProjectLayer::file).collect();
            let new = NewFile::create(&file, &sources, overwrite)?;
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

    /// Draws the shown layers over each other, with their styles, over the view or else everything. The longer side of
    /// the picture has at most `longest_side` pixels, and they are no finer than those of the finest raster. Basemaps are
    /// downloaded through `web`; tiles that cannot be are left out, and said so in the notes. A service that a user added
    /// is drawn only when it is among `own`, the services this computer knows by the same name and address: a project
    /// alone never makes the program connect to an address it names.
    pub fn draw(&self, longest_side: usize, web: &Web, own: &[Service]) -> Result<MapPicture> {
        enum Placed<'a> {
            Raster(&'a ProjectLayer, &'a Style, Box<PlacedRaster>),
            Basemap(&'a ProjectLayer, Basemap),
        }
        let mut notes = Vec::new();
        let shown = self.layers.iter().rev();
        let shown = shown.filter(|layer| layer.is_visible && layer.opacity > 0.0);
        let mut placed = Vec::new();
        for layer in shown {
            match &layer.content {
                LayerContent::File { file, style } => {
                    let open = || {
                        let raster = Raster::open(file)?;
                        style.check(raster.info())?;
                        PlacedRaster::new(raster, self.crs.as_ref())
                    };
                    let raster = open().map_err(|error: Error| {
                        error.context(format_args!("cannot draw {}", file.display()))
                    })?;
                    placed.push(Placed::Raster(layer, style, Box::new(raster)));
                }
                LayerContent::Basemap(kept) => {
                    let known = own
                        .iter()
                        .find(|known| known.name == kept.name && known.address() == kept.address());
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
                    let crs = self.crs.as_ref().ok_or_else(|| {
                        Error::new(format!(
                            "cannot draw the basemap {}: the map has no coordinate system",
                            service.name
                        ))
                    })?;
                    placed.push(Placed::Basemap(layer, Basemap::new(service.clone(), crs)?));
                }
            }
        }
        let rasters = || {
            placed.iter().filter_map(|placed| match placed {
                Placed::Raster(_, _, raster) => Some(&**raster),
                Placed::Basemap(..) => None,
            })
        };
        let everything = rasters()
            .map(PlacedRaster::extent)
            .reduce(|all, extent| all.with(&extent));
        let Some(area) = self.view.or(everything) else {
            return Err(Error::new("the project shows nothing to draw"));
        };
        let finest = rasters()
            .map(PlacedRaster::pixel_size)
            .fold(f64::INFINITY, f64::min);
        let longest = area.width().max(area.height());
        let pixel = (longest / longest_side.max(1) as f64).max(finest);
        let side = |length: f64| ((length / pixel).round() as usize).clamp(1, longest_side.max(1));
        let (width, height) = (side(area.width()), side(area.height()));

        let mut credits: Vec<String> = Vec::new();
        let found = placed
            .iter()
            .map(|placed| match placed {
                Placed::Raster(_, style, raster) => {
                    Ok((Some(raster.find_ranges(style, area)?), None))
                }
                Placed::Basemap(_, basemap) => {
                    let service = basemap.service();
                    let Some(level) = basemap.level(area, width, height) else {
                        return Ok((None, None));
                    };
                    let needed = basemap.needed(area, width, height, level);
                    let (tiles, errors) = web.tiles(service, &needed);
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
        let drawn: Vec<Drawn> = (placed.iter().zip(&found))
            .filter_map(|(placed, (style, tiles))| match (placed, style, tiles) {
                (Placed::Raster(layer, _, raster), Some(style), _) => Some(Drawn::Raster {
                    raster,
                    style,
                    opacity: layer.opacity,
                }),
                (Placed::Basemap(layer, basemap), _, Some((level, tiles))) => {
                    Some(Drawn::Basemap {
                        basemap,
                        level: *level,
                        tiles,
                        opacity: layer.opacity,
                    })
                }
                _ => None,
            })
            .collect();
        Ok(MapPicture {
            drawing: draw_map(&drawn, area, width, height)?,
            credits,
            notes,
        })
    }

    fn document(&self, folder: &Path) -> Result<ProjectFile> {
        let layers = self.layers.iter().map(|layer| {
            let mut entry = LayerEntry {
                file: None,
                name: layer.name.clone(),
                shown: layer.is_visible,
                opacity: layer.opacity,
                style: None,
                basemap: None,
            };
            match &layer.content {
                LayerContent::File { file, style } => {
                    let name = match relative(file, folder) {
                        Some(name) => name,
                        None => (file.to_str())
                            .ok_or_else(|| {
                                Error::new(format!("the name {} is not text", file.display()))
                            })?
                            .to_owned(),
                    };
                    entry.file = Some(name);
                    entry.style = Some(Document::of(style));
                }
                LayerContent::Basemap(service) => entry.basemap = Some(BasemapEntry::of(service)),
            }
            Ok(entry)
        });
        let has_basemaps = (self.layers.iter()).any(|layer| layer.file().is_none());
        Ok(ProjectFile {
            geotiffy_project: if has_basemaps {
                VERSION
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
        None => return Err(Error::new("it is not a project made by geotiffy")),
        Some(version) if version > VERSION => {
            return Err(Error::new("it was made by a later version of geotiffy"));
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
            let content = match (entry.file, entry.style, entry.basemap) {
                (Some(file), Some(style), None) => {
                    if !style.is_known() {
                        return Err(wrong("has a style made by a later version of geotiffy"));
                    }
                    LayerContent::File {
                        style: style
                            .style()
                            .ok_or_else(|| wrong("has a style that is damaged"))?,
                        file: resolve(&file, folder)
                            .ok_or_else(|| wrong("names its file in a way that is not allowed"))?,
                    }
                }
                (None, None, Some(basemap)) => {
                    LayerContent::Basemap(basemap.service().map_err(|error| {
                        wrong(&format!("shows a basemap that cannot be used: {error}"))
                    })?)
                }
                _ => return Err(wrong("is neither a file with its style nor a basemap")),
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

/// A file with its style, or a basemap.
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
                .ok_or_else(|| Error::new("this version of geotiffy does not know its service")),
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
