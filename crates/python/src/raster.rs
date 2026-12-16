use std::path::{Path, PathBuf};

use geotiffy_core::{
    Area, BandInfo, Crs, Drawing, EditedView, Number, PlacedRaster, Style, Window, draw_map,
};
use pyo3::prelude::*;
use pyo3::types::{PyByteArray, PyBytes, PyDict};

use crate::crs::{Described, describe, read};
use crate::{Error, Open, failed};

/// What can be opened as a raster.
#[derive(Clone)]
pub enum Source {
    File(PathBuf),
    /// A file with edits that are not saved. Its own files go with the last of these.
    Edited(EditedView),
}

impl Source {
    /// The raster has to go before this.
    pub fn open(&self) -> geotiffy_core::Result<geotiffy_core::Raster> {
        match self {
            Source::File(path) => geotiffy_core::Raster::open(path),
            Source::Edited(view) => geotiffy_core::Raster::open_edited(view),
        }
    }
}

/// How the Python code names a raster that a tool needs beside the first one.
#[derive(FromPyObject)]
pub enum Named {
    Edited(Py<Raster>),
    File(PathBuf),
}

impl Named {
    /// The tool opens it again, so that no thread waits for another that has it.
    pub fn source(&self, py: Python) -> PyResult<Source> {
        Ok(match self {
            Named::File(path) => Source::File(path.clone()),
            Named::Edited(raster) => match &raster.get().view {
                Some(view) => Source::Edited(view.with(py, |view| view.clone())?),
                None => return Err(Error::new_err("only edited rasters have no name")),
            },
        })
    }
}

/// A raster and what has been found out about it. In the order in which they are closed.
pub struct Opened {
    pub raster: geotiffy_core::Raster,
    /// The same on a map with the coordinate system that was asked for last.
    placed: Option<(Option<Crs>, PlacedRaster)>,
    source: Source,
}

impl Opened {
    pub fn open(source: Source) -> geotiffy_core::Result<Self> {
        let raster = source.open()?;
        Ok(Opened {
            placed: None,
            source: match source {
                // Whole, for a script that goes to another folder.
                Source::File(_) => Source::File(raster.info().path.clone()),
                edited => edited,
            },
            raster,
        })
    }

    /// Without `crs`, in the coordinates of the file.
    pub fn on_map(&mut self, crs: Option<Crs>) -> geotiffy_core::Result<&PlacedRaster> {
        let placed = match self.placed.take() {
            Some(placed) if placed.0 == crs => placed,
            _ => {
                let raster = self.source.open()?;
                let placed = PlacedRaster::new(raster, crs.as_ref())?;
                (crs, placed)
            }
        };
        Ok(&self.placed.insert(placed).1)
    }
}

#[pyclass(frozen, module = "geotiffy._engine")]
pub struct Raster {
    pub open: Open<Opened>,
    /// Of a raster that shows edits, the same as in `open`: no one has to wait for their turn with it.
    view: Option<Open<EditedView>>,
}

/// What to draw.
#[derive(FromPyObject)]
enum Size {
    LongestSide(usize),
    Exactly(usize, usize),
}

/// West, south, east and north.
pub type Corners = (f64, f64, f64, f64);
/// Six numbers in GDAL's order.
type Position = (f64, f64, f64, f64, f64, f64);

#[pymethods]
impl Raster {
    #[new]
    fn open(py: Python, path: PathBuf) -> PyResult<Self> {
        let opened = py.detach(|| Opened::open(Source::File(path)));
        Ok(Raster {
            open: Open::new(opened.map_err(failed)?),
            view: None,
        })
    }

    fn close(&self, py: Python) -> PyResult<()> {
        self.open.close(py)?;
        self.view.as_ref().map_or(Ok(()), |view| view.close(py))
    }

    /// Everything that the file says about itself.
    fn info<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let (info, position, metadata) = (self.open.with(py, |open| {
            let metadata = open.raster.description()?.metadata;
            Ok((open.raster.info().clone(), open.raster.position(), metadata))
        })?)
        .map_err(failed)?;
        let about = PyDict::new(py);
        about.set_item("path", &info.path)?;
        about.set_item("format", info.format)?;
        about.set_item("file_size", info.file_size)?;
        about.set_item("width", info.width)?;
        about.set_item("height", info.height)?;
        let crs: Option<Described> = info.crs.as_ref().map(describe);
        about.set_item("crs", crs)?;
        let bounds: Option<Corners> =
            (info.placement).map(|it| (it.west, it.south, it.east, it.north));
        about.set_item("bounds", bounds)?;
        let pixel_size = info.placement.map(|it| (it.pixel_width, it.pixel_height));
        about.set_item("pixel_size", pixel_size)?;
        about.set_item(
            "geotransform",
            position.map(<(f64, f64, f64, f64, f64, f64)>::from),
        )?;
        about.set_item("compression", &info.compression)?;
        about.set_item("opacity_band", info.opacity_band)?;
        about.set_item("has_mask", info.has_mask)?;
        let bands: Vec<_> = (info.bands.iter())
            .map(|band| describe_band(py, band))
            .collect::<PyResult<_>>()?;
        about.set_item("bands", bands)?;
        let entries = PyDict::new(py);
        for (key, value) in metadata {
            entries.set_item(key, value)?;
        }
        about.set_item("metadata", entries)?;
        Ok(about)
    }

    /// The bytes of pixels as the file stores them.
    fn read_stored<'py>(
        &self,
        py: Python<'py>,
        band: usize,
        window: (usize, usize, usize, usize),
        size: (usize, usize),
    ) -> PyResult<Bound<'py, PyByteArray>> {
        let stored = (self.open.with(py, |open| {
            (open.raster).read_stored(&[band], part(window), size.0, size.1)
        })?)
        .map_err(failed)?;
        Ok(PyByteArray::new(py, &stored.bytes))
    }

    /// What pixels mean, as the bytes of fractions of 32 or 64 bits.
    fn read_data<'py>(
        &self,
        py: Python<'py>,
        band: usize,
        window: (usize, usize, usize, usize),
        size: (usize, usize),
        is_double: bool,
    ) -> PyResult<Bound<'py, PyByteArray>> {
        let data = (self.open.with(py, |open| {
            (open.raster).read_data(&[band], part(window), size.0, size.1)
        })?)
        .map_err(failed)?;
        let bytes = if is_double {
            size_of::<f64>()
        } else {
            size_of::<f32>()
        };
        PyByteArray::new_with(py, data.len() * bytes, |bytes| {
            if is_double {
                for (bytes, value) in bytes.as_chunks_mut().0.iter_mut().zip(&data) {
                    *bytes = value.to_ne_bytes();
                }
            } else {
                for (bytes, value) in bytes.as_chunks_mut().0.iter_mut().zip(&data) {
                    *bytes = (*value as f32).to_ne_bytes();
                }
            }
            Ok(())
        })
    }

    /// The position of a file that holds only this part.
    fn position_of(
        &self,
        py: Python,
        window: (usize, usize, usize, usize),
    ) -> PyResult<Option<Position>> {
        (self.open).with(py, |open| {
            open.raster.position_of(part(window)).map(Into::into)
        })
    }

    /// The pixel at a place: its column and row, and for each band what it stores and what that means.
    #[allow(clippy::type_complexity)]
    fn at<'py>(
        &self,
        py: Python<'py>,
        place: (f64, f64),
        crs: Option<String>,
    ) -> PyResult<Option<(usize, usize, Vec<Bound<'py, PyAny>>, Vec<Option<f64>>)>> {
        let crs = read(crs)?;
        let found = (self
            .open
            .with(py, |open| open.on_map(crs)?.identify(place))?)
        .map_err(failed)?;
        let Some(pixel) = found else {
            return Ok(None);
        };
        let stored = (pixel.bands.iter())
            .map(|band| match band.value {
                Number::Integer(value) => Ok(value.into_pyobject(py)?.into_any()),
                Number::Real(value) => Ok(value.into_pyobject(py)?.into_any()),
                Number::Complex(real, imaginary) => {
                    Ok(pyo3::types::PyComplex::from_doubles(py, real, imaginary).into_any())
                }
            })
            .collect::<PyResult<_>>()?;
        let meant = (pixel.bands.iter())
            .map(|band| match band.value {
                _ if band.is_missing || pixel.is_hidden => None,
                Number::Integer(value) => Some(band.converted.unwrap_or(value as f64)),
                Number::Real(value) => Some(band.converted.unwrap_or(value)),
                Number::Complex(..) => None,
            })
            .collect();
        Ok(Some((pixel.column, pixel.row, stored, meant)))
    }

    /// Draws a part of a map: its width and height, red, green, blue and opacity of each pixel, and whether it is rough.
    fn draw<'py>(
        &self,
        py: Python<'py>,
        size: Size,
        area: Option<Corners>,
        crs: Option<String>,
        style: Option<PathBuf>,
    ) -> PyResult<(usize, usize, Bound<'py, PyBytes>, bool)> {
        let drawing = self.drawing(py, &size, area, crs, style.as_deref())?;
        let picture = &drawing.picture;
        Ok((
            picture.width,
            picture.height,
            PyBytes::new(py, &picture.rgba),
            drawing.is_rough,
        ))
    }

    /// The same as a PNG file. Returns whether it is rough.
    #[allow(clippy::too_many_arguments)]
    fn save_picture(
        &self,
        py: Python,
        result: PathBuf,
        size: Size,
        area: Option<Corners>,
        crs: Option<String>,
        style: Option<PathBuf>,
        overwrite: bool,
    ) -> PyResult<bool> {
        let drawing = self.drawing(py, &size, area, crs, style.as_deref())?;
        let file = self.open.with(py, |open| open.raster.info().path.clone())?;
        let mut sources = vec![file.as_path()];
        sources.extend(style.as_deref());
        py.detach(|| drawing.picture.save_png(&result, &sources, overwrite))
            .map_err(failed)?;
        Ok(drawing.is_rough)
    }
}

impl Raster {
    pub fn of_edits(view: EditedView) -> geotiffy_core::Result<Self> {
        Ok(Raster {
            open: Open::new(Opened::open(Source::Edited(view.clone()))?),
            view: Some(Open::new(view)),
        })
    }

    fn drawing(
        &self,
        py: Python,
        size: &Size,
        area: Option<Corners>,
        crs: Option<String>,
        style: Option<&Path>,
    ) -> PyResult<Drawing> {
        let crs = read(crs)?;
        let area = area.map(area_of);
        if area.is_some_and(|area| !(area.width() > 0.0 && area.height() > 0.0)) {
            return Err(Error::new_err("the area to draw is empty"));
        }
        (self.open.with(py, |open| {
            let style = open.raster.style(style)?;
            let placed = open.on_map(crs)?;
            let (width, height) = match (size, area) {
                (&Size::LongestSide(longest), None) => return placed.draw_whole(&style, longest),
                (&Size::LongestSide(longest), Some(area)) => sides(area, longest),
                (&Size::Exactly(width, height), _) => (width, height),
            };
            let drawn = raster_layer(placed, &style);
            draw_map(
                &[drawn],
                area.unwrap_or_else(|| placed.extent()),
                width,
                height,
            )
        })?)
        .map_err(failed)
    }
}

fn raster_layer<'a>(raster: &'a PlacedRaster, style: &'a Style) -> geotiffy_core::Drawn<'a> {
    geotiffy_core::Drawn::Raster {
        raster,
        style,
        opacity: 1.0,
    }
}

/// The width and height of a picture whose longer side has this many pixels, which are squares.
fn sides(area: Area, longest: usize) -> (usize, usize) {
    let scale = longest as f64 / area.width().max(area.height());
    let side = |length: f64| ((length * scale).round() as usize).clamp(1, longest.max(1));
    (side(area.width()), side(area.height()))
}

pub fn area_of((west, south, east, north): Corners) -> Area {
    Area {
        west,
        south,
        east,
        north,
    }
}

pub fn part((x, y, width, height): (usize, usize, usize, usize)) -> Window {
    Window {
        x,
        y,
        width,
        height,
    }
}

fn describe_band<'py>(py: Python<'py>, band: &BandInfo) -> PyResult<Bound<'py, PyDict>> {
    let about = PyDict::new(py);
    about.set_item("kind", &band.data_type)?;
    about.set_item("name", &band.name)?;
    about.set_item("role", &band.role)?;
    about.set_item("unit", &band.unit)?;
    about.set_item("nodata", band.nodata)?;
    about.set_item("scale", band.conversion.0)?;
    about.set_item("offset", band.conversion.1)?;
    about.set_item("block_size", band.block_size)?;
    about.set_item("overviews", band.overviews)?;
    let palette = (band.palette.as_ref()).map(|palette| {
        palette
            .iter()
            .map(|&colour| <(u8, u8, u8, u8)>::from(colour))
            .collect::<Vec<_>>()
    });
    about.set_item("palette", palette)?;
    Ok(about)
}
