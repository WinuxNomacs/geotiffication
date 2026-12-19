//! Projects. The Python code in `_projects.py` gives them their shape.

use std::path::{Path, PathBuf};

use geotiffy_core::{LayerContent, MapPicture, Project, ProjectLayer};
use pyo3::prelude::*;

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
}

impl Given {
    /// The project, and the services that tiles may be downloaded from.
    fn project(self) -> PyResult<(Project, Vec<geotiffy_core::Service>)> {
        let mut known = Vec::new();
        let mut layers = Vec::new();
        for layer in self.layers {
            let content = match (layer.file, layer.basemap) {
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
        let (file, style, basemap) = match layer.content {
            LayerContent::File { file, style } => {
                (Some(file), Some(style.to_json().map_err(failed)?), None)
            }
            LayerContent::Basemap(service) => (None, None, Some(Service::of(service, true))),
            // Until this package knows them, so that saving the project again does not lose them.
            LayerContent::Vector { file, .. } => {
                return Err(Error::new_err(format!(
                    "the layer {} shows points, lines or polygons, which this package cannot hold yet",
                    file.display()
                )));
            }
        };
        Ok(LoadedLayer {
            name: layer.name,
            visible: layer.is_visible,
            opacity: layer.opacity,
            file,
            style,
            basemap,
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
