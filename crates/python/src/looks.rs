//! Styles and basemaps, and the pictures that are drawn with them.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use geotiffy_core::{MapPicture, Style, Web};
use pyo3::prelude::*;
use pyo3::types::PyBytes;

use crate::{Error, failed, locked};

/// A style, in a file or as the text of one. Without either, the one that a raster opens with.
#[derive(FromPyObject)]
pub struct Look(Option<PathBuf>, Option<String>);

impl Look {
    pub fn file(&self) -> Option<&Path> {
        self.0.as_deref()
    }

    /// Whether the script gave one.
    pub fn is_given(&self) -> bool {
        self.0.is_some() || self.1.is_some()
    }

    /// For this raster, with its ranges found.
    pub fn style(&self, raster: &geotiffy_core::Raster) -> PyResult<Style> {
        let Some(text) = &self.1 else {
            return raster.style(self.file()).map_err(failed);
        };
        let style = Style::from_json(text).map_err(failed)?;
        raster.find_ranges(&style).map_err(|error| {
            let file = raster.info().path.display();
            Error::new_err(format!("cannot use the style for {file}: {error}"))
        })
    }

    /// As it was given, or the one that the file opens with. A file is only looked at when it has to be.
    pub fn style_of(&self, file: &Path) -> PyResult<Style> {
        match self {
            Look(_, Some(text)) => Style::from_json(text).map_err(failed),
            Look(Some(style), None) => Style::load(style).map_err(failed),
            Look(None, None) => {
                let raster = geotiffy_core::Raster::open(file).map_err(failed)?;
                raster.style(None).map_err(failed)
            }
        }
    }
}

/// A service of map tiles.
#[derive(FromPyObject, IntoPyObject)]
#[pyo3(from_item_all)]
pub struct Service {
    key: Option<String>,
    name: String,
    url: String,
    finest_level: u8,
    credit: String,
    link: Option<String>,
    terms: Option<String>,
    /// Only a project names it, so nothing is downloaded from it.
    is_from_project: bool,
}

impl Service {
    pub fn of(service: geotiffy_core::Service, is_from_project: bool) -> Self {
        Service {
            is_from_project: is_from_project && service.key.is_none(),
            key: service.key,
            name: service.name,
            url: service.url,
            finest_level: service.finest_level,
            credit: service.credit,
            link: service.link,
            terms: service.terms,
        }
    }

    /// One that tiles may be downloaded from.
    pub fn known(self) -> PyResult<geotiffy_core::Service> {
        if self.is_from_project {
            return Err(Error::new_err(format!(
                "only a project names the basemap {}: make a Basemap with its address to use it",
                self.name
            )));
        }
        self.service()
    }

    pub fn is_known(&self) -> bool {
        !self.is_from_project
    }

    pub fn service(self) -> PyResult<geotiffy_core::Service> {
        if let Some(key) = &self.key {
            return geotiffy_core::Service::find(key)
                .ok_or_else(|| Error::new_err(format!("there is no basemap {key}")));
        }
        if self.is_from_project {
            // Its address can lack a part, and has been checked when the project was opened.
            return Ok(geotiffy_core::Service {
                key: None,
                name: self.name,
                url: self.url,
                finest_level: self.finest_level,
                credit: self.credit,
                link: None,
                terms: None,
            });
        }
        geotiffy_core::Service::own(&self.name, &self.url, self.finest_level, &self.credit)
            .map_err(failed)
    }
}

/// A picture: its width and height, red, green, blue and opacity of each pixel, whether it is rough, and what it lacks.
#[derive(IntoPyObject)]
pub struct Shown<'py>(usize, usize, Bound<'py, PyBytes>, bool, Vec<String>);

impl<'py> Shown<'py> {
    pub fn of(py: Python<'py>, drawn: &MapPicture) -> Self {
        let picture = &drawn.drawing.picture;
        Shown(
            picture.width,
            picture.height,
            PyBytes::new(py, &picture.rgba),
            drawn.drawing.is_rough,
            drawn.notes.clone(),
        )
    }
}

/// The way to the network, made when a basemap is first drawn. A forked process makes its own, since it has none of the
/// threads of the first.
pub fn web() -> Web {
    static SHARED: Mutex<Option<(u32, Web)>> = Mutex::new(None);
    let this = std::process::id();
    let mut shared = locked(&SHARED);
    if let Some((process, web)) = &*shared
        && *process == this
    {
        return web.clone();
    }
    let web = Web::new(Web::usual_cache());
    // What another process made is left alone, as in `Open`.
    std::mem::forget(shared.replace((this, web.clone())));
    web
}
