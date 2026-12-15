//! Projects: the layers of a map with their order and styles, its coordinate system and its view, as one file.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf, Prefix};

use serde::{Deserialize, Serialize};

use crate::crs::Crs;
use crate::error::{Error, Result, printable};
use crate::map_picture::{Drawn, draw_map};
use crate::new_file::NewFile;
use crate::placed::{Area, Drawing, PlacedRaster};
use crate::raster::Raster;
use crate::style::Style;
use crate::style_file::Document;

/// The ending of a project's name, without the dot.
pub const PROJECT_ENDING: &str = "geotiffy";

/// The most layers in a project.
pub const MOST_LAYERS: usize = 1000;

/// Raised when an older program could not read the file any more.
const VERSION: u32 = 1;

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
    /// Absolute. A project names it relative to its own folder when it can.
    pub file: PathBuf,
    pub name: String,
    pub is_visible: bool,
    /// From 0, which is see-through, to 1.
    pub opacity: f32,
    pub style: Style,
}

impl ProjectLayer {
    /// The computer other than this one that its file lies on, if it does.
    pub fn computer(&self) -> Option<String> {
        computer(&self.file)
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
            let sources: Vec<&Path> = self
                .layers
                .iter()
                .map(|layer| layer.file.as_path())
                .collect();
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
            .filter_map(|layer| computer(&layer.file))
            .filter(|name| Some(name.to_lowercase()) != own)
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup_by_key(|name| name.to_lowercase());
        names
    }

    /// Draws the shown layers over each other, with their styles, over the view or else everything. The longer side of
    /// the picture has at most `longest_side` pixels, and they are no finer than those of the finest layer.
    pub fn draw(&self, longest_side: usize) -> Result<Drawing> {
        let shown = self.layers.iter().rev();
        let shown = shown.filter(|layer| layer.is_visible && layer.opacity > 0.0);
        let placed = shown
            .map(|layer| {
                let open = || {
                    let raster = Raster::open(&layer.file)?;
                    layer.style.check(raster.info())?;
                    Ok((layer, PlacedRaster::new(raster, self.crs.as_ref())?))
                };
                open().map_err(|error: Error| {
                    error.context(format_args!("cannot draw {}", layer.file.display()))
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let everything = (placed.iter().map(|(_, raster)| raster.extent()))
            .reduce(|all, extent| all.with(&extent));
        let Some(area) = self.view.or(everything) else {
            return Err(Error::new("the project shows nothing to draw"));
        };
        let styles = (placed.iter())
            .map(|(layer, raster)| raster.find_ranges(&layer.style, area))
            .collect::<Result<Vec<_>>>()?;
        let finest =
            (placed.iter().map(|(_, raster)| raster.pixel_size())).fold(f64::INFINITY, f64::min);
        let longest = area.width().max(area.height());
        let pixel = (longest / longest_side.max(1) as f64).max(finest);
        let side = |length: f64| ((length / pixel).round() as usize).clamp(1, longest_side.max(1));
        let drawn: Vec<Drawn> = (placed.iter().zip(&styles))
            .map(|((layer, raster), style)| Drawn {
                raster,
                style,
                opacity: layer.opacity,
            })
            .collect();
        draw_map(&drawn, area, side(area.width()), side(area.height()))
    }

    fn document(&self, folder: &Path) -> Result<ProjectFile> {
        let layers = self.layers.iter().map(|layer| {
            let file = match relative(&layer.file, folder) {
                Some(file) => file,
                None => (layer.file.to_str())
                    .ok_or_else(|| {
                        Error::new(format!("the name {} is not text", layer.file.display()))
                    })?
                    .to_owned(),
            };
            Ok(LayerEntry {
                file,
                name: layer.name.clone(),
                shown: layer.is_visible,
                opacity: layer.opacity,
                style: Document::of(&layer.style),
            })
        });
        Ok(ProjectFile {
            geotiffy_project: VERSION,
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
            if !entry.style.is_known() {
                return Err(wrong("has a style made by a later version of geotiffy"));
            }
            let style =
                (entry.style.style()).ok_or_else(|| wrong("has a style that is damaged"))?;
            Ok(ProjectLayer {
                file: resolve(&entry.file, folder)
                    .ok_or_else(|| wrong("names its file in a way that is not allowed"))?,
                name: printable(&entry.name),
                is_visible: entry.shown,
                opacity: entry.opacity,
                style,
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

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LayerEntry {
    /// Relative to the project, with forward slashes, or absolute.
    file: String,
    name: String,
    shown: bool,
    opacity: f32,
    /// As in a style file.
    style: Document,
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
            file: file.into(),
            name: String::new(),
            is_visible: true,
            opacity: 1.0,
            style: Style::grey(crate::style::Channel::new(1, crate::style::Rule::AsStored)),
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
