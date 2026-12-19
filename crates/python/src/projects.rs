//! Projects. The Python code in `_projects.py` gives them their shape.

use std::path::{Path, PathBuf};

use geotiffy_core::{Features, LayerContent, MapPicture, Project, ProjectLayer, VectorStyle};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::crs::{Described, describe, read};
use crate::looks::{Look, Service, Shown, web};
use crate::raster::{Corners, Size, area_of};
use crate::{Error, failed, job};

/// A map, as Python gives it.
#[derive(FromPyObject)]
#[pyo3(from_item_all)]
pub struct Given {
    crs: Option<String>,
    view: Option<Corners>,
    layers: Vec<GivenLayer>,
}

#[derive(FromPyObject)]
#[pyo3(from_item_all)]
struct GivenLayer {
    name: String,
    visible: bool,
    opacity: f32,
    /// Without one, it is a basemap.
    file: Option<PathBuf>,
    style: Look,
    basemap: Option<Service>,
    /// How points, lines and polygons look. Without it, in the next of the usual colours.
    vector: Option<Looks>,
    /// What the numbers of a vector file that names no coordinate system are in.
    assumed: Option<String>,
}

/// The colour as `#rrggbb`, the width of lines, the size of points, and how much a fill hides.
type Looks = (String, f32, f32, f32);

fn vector_style((colour, width, size, fill): Looks) -> PyResult<VectorStyle> {
    let colour = VectorStyle::colour_from(&colour).ok_or_else(|| {
        Error::new_err(format!("a colour is written as #rrggbb, and not {colour}"))
    })?;
    let style = VectorStyle {
        colour,
        width,
        size,
        fill,
    };
    match style.is_possible() {
        true => Ok(style),
        false => Err(Error::new_err(format!(
            "lines and points are from 0 to {} pixels wide, and a fill hides from 0 to 1",
            VectorStyle::WIDEST
        ))),
    }
}

/// A map, as a file holds it.
#[derive(IntoPyObject)]
pub struct Loaded {
    crs: Option<Described>,
    view: Option<Corners>,
    layers: Vec<LoadedLayer>,
}

#[derive(IntoPyObject)]
struct LoadedLayer {
    name: String,
    visible: bool,
    opacity: f32,
    file: Option<PathBuf>,
    /// As the text of a style file.
    style: Option<String>,
    basemap: Option<Service>,
    /// The colour, and the numbers as a project file writes them.
    vector: Option<(String, f64, f64, f64)>,
    assumed: Option<Described>,
}

impl Given {
    /// The project, and the services that tiles may be downloaded from.
    fn project(self) -> PyResult<(Project, Vec<geotiffy_core::Service>)> {
        let mut known = Vec::new();
        let mut layers = Vec::new();
        let mut vectors = 0;
        for layer in self.layers {
            let content = match (layer.file, layer.basemap) {
                (Some(file), None) if Features::is_named_so(&file) => {
                    if layer.style.is_given() {
                        return Err(Error::new_err(format!(
                            "{} holds points, lines and polygons, which a VectorStyle gives a look, and not the style \
                             of a raster",
                            file.display()
                        )));
                    }
                    let style = match layer.vector {
                        Some(looks) => vector_style(looks)?,
                        None => VectorStyle::nth(vectors),
                    };
                    vectors += 1;
                    LayerContent::Vector {
                        file,
                        style,
                        assumed: read(layer.assumed)?,
                    }
                }
                (Some(file), None) if layer.vector.is_some() || layer.assumed.is_some() => {
                    return Err(Error::new_err(format!(
                        "a VectorStyle and a coordinate system are for a file of points, lines and polygons, and {} is \
                         not named as one",
                        file.display()
                    )));
                }
                (Some(file), None) => LayerContent::File {
                    style: layer.style.style_of(&file)?,
                    file,
                },
                (None, Some(basemap)) => {
                    let is_known = basemap.is_known();
                    let service = basemap.service()?;
                    if is_known {
                        known.push(service.clone());
                    }
                    LayerContent::Basemap(service)
                }
                _ => return Err(Error::new_err("a layer is either a file or a basemap")),
            };
            layers.push(ProjectLayer {
                name: layer.name,
                is_visible: layer.visible,
                opacity: layer.opacity,
                content,
            });
        }
        let project = Project {
            crs: read(self.crs)?,
            view: self.view.map(area_of),
            layers,
        };
        Ok((project, known))
    }

    fn draw(self, size: Size) -> PyResult<(Project, MapPicture)> {
        let (project, known) = self.project()?;
        let drawn = job::run(None, |on_progress| {
            project.draw(size, &web(), &known, on_progress)
        })?;
        Ok((project, drawn))
    }
}

/// Reads a project, and which other computers its files lie on.
#[pyfunction]
pub fn load_project(py: Python, file: PathBuf) -> PyResult<(Loaded, Vec<String>)> {
    let project = py.detach(|| Project::load(&file)).map_err(failed)?;
    let computers = project.other_computers(&std::path::absolute(&file)?);
    let layers = project.layers.into_iter().map(|layer| {
        let (mut vector, mut assumed) = (None, None);
        let (file, style, basemap) = match layer.content {
            LayerContent::File { file, style } => {
                (Some(file), Some(style.to_json().map_err(failed)?), None)
            }
            LayerContent::Basemap(service) => (None, None, Some(Service::of(service, true))),
            LayerContent::Vector {
                file,
                style,
                assumed: crs,
            } => {
                // As the project file writes them: 1.1 comes back as 1.1, and not as the nearest number of 32 bits.
                let short = |number: f32| number.to_string().parse().unwrap_or(f64::from(number));
                vector = Some((
                    style.colour_text(),
                    short(style.width),
                    short(style.size),
                    short(style.fill),
                ));
                assumed = crs.as_ref().map(describe);
                (Some(file), None, None)
            }
        };
        Ok(LoadedLayer {
            name: layer.name,
            visible: layer.is_visible,
            opacity: layer.opacity,
            file,
            style,
            basemap,
            vector,
            assumed,
        })
    });
    let loaded = Loaded {
        crs: project.crs.as_ref().map(describe),
        view: (project.view).map(|it| (it.west, it.south, it.east, it.north)),
        layers: layers.collect::<PyResult<_>>()?,
    };
    Ok((loaded, computers))
}

#[pyfunction]
pub fn save_project(py: Python, project: Given, file: PathBuf, overwrite: bool) -> PyResult<()> {
    py.detach(|| {
        let (project, _) = project.project()?;
        project.save(&file, overwrite).map_err(failed)
    })
}

#[pyfunction]
pub fn draw_project<'py>(py: Python<'py>, project: Given, size: Size) -> PyResult<Shown<'py>> {
    let (_, drawn) = py.detach(|| project.draw(size))?;
    Ok(Shown::of(py, &drawn))
}

/// Returns whether the picture is rough, and what it lacks.
#[pyfunction]
pub fn save_project_picture(
    py: Python,
    project: Given,
    file: PathBuf,
    size: Size,
    overwrite: bool,
) -> PyResult<(bool, Vec<String>)> {
    py.detach(|| {
        let styles: Vec<PathBuf> = (project.layers.iter())
            .filter_map(|layer| layer.style.file().map(Path::to_owned))
            .collect();
        let (project, drawn) = project.draw(size)?;
        let files = project.layers.iter().filter_map(ProjectLayer::file);
        let sources: Vec<&Path> = files.chain(styles.iter().map(PathBuf::as_path)).collect();
        let picture = &drawn.drawing.picture;
        (picture.save_png_credited(&file, &sources, overwrite, &drawn.credits)).map_err(failed)?;
        Ok((drawn.drawing.is_rough, drawn.notes))
    })
}

/// A service that a script names, checked.
#[pyfunction]
pub fn basemap(name: &str, url: &str, finest_level: u8, credit: &str) -> PyResult<Service> {
    let service = geotiffy_core::Service::own(name, url, finest_level, credit).map_err(failed)?;
    Ok(Service::of(service, false))
}

/// Those that Geotiffy knows.
#[pyfunction]
pub fn basemaps() -> Vec<Service> {
    let listed = geotiffy_core::Service::listed().into_iter();
    listed.map(|service| Service::of(service, false)).collect()
}

/// What a file of points, lines and polygons holds. It is read whole, and then let go.
#[pyfunction]
pub fn describe_vector<'py>(py: Python<'py>, file: PathBuf) -> PyResult<Bound<'py, PyDict>> {
    // Known by its name, as a layer of a project is: what opens here can be drawn too.
    if !Features::is_named_so(&file) {
        return Err(Error::new_err(format!(
            "cannot open {}: a file of points, lines and polygons is known by its name, which ends in {}",
            file.display(),
            Features::endings()
                .map(|ending| format!(".{ending}"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    let features =
        py.detach(|| job::run(None, |on_progress| Features::open(&file, on_progress)))?;
    let info = features.info();
    let about = PyDict::new(py);
    about.set_item("path", &info.path)?;
    about.set_item("format", info.format)?;
    about.set_item("file_size", info.file_size)?;
    about.set_item("crs", info.crs.as_ref().map(describe))?;
    let bounds: Option<Corners> = (info.extent).map(|it| (it.west, it.south, it.east, it.north));
    about.set_item("bounds", bounds)?;
    about.set_item("features", info.features)?;
    about.set_item("points", info.points)?;
    about.set_item("lines", info.lines)?;
    about.set_item("polygons", info.polygons)?;
    about.set_item("without_place", info.without_place)?;
    about.set_item("corners", info.corners)?;
    about.set_item("heights", info.heights)?;
    let columns: Vec<(&str, &str)> = (info.columns.iter())
        .map(|column| {
            let holds = match column.holds {
                geotiffy_core::Holds::Text => "text",
                geotiffy_core::Holds::Whole => "whole number",
                geotiffy_core::Holds::Number => "number",
            };
            (column.name.as_str(), holds)
        })
        .collect();
    about.set_item("columns", columns)?;
    Ok(about)
}
