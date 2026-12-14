//! A raster with changed pieces laid over it, as files that GDAL opens like any other raster.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fs, io};

use gdal::DriverManager;
use tempfile::TempDir;

use crate::description::{Description, forget_statistics};
use crate::error::{Error, Result};
use crate::pieces::{Changed, Layer, Piece, PieceFile, Pieces};
use crate::raster::Raster;
use crate::translate::name_of;

/// How a raster looks with its unsaved edits: [`Raster::open_edited`] opens it. It stays as it is when more edits follow.
///
/// Its files are deleted when this is dropped, which needs every [`Raster`] that uses them to be closed.
#[derive(Debug, Clone)]
pub struct EditedView {
    pub(crate) path: PathBuf,
    pub(crate) tie: PathBuf,
    /// In the order in which they are dropped: the folder of the view lies in that of the edits.
    _folder: Arc<TempDir>,
    _pieces: Arc<Vec<Arc<PieceFile>>>,
    _edits: Arc<TempDir>,
}

/// What the view shows.
pub(crate) struct Shown<'a> {
    pub(crate) file: &'a Raster,
    /// What GDAL opens: the file, or one that ties temporary overviews to it.
    pub(crate) source: &'a Path,
    pub(crate) pieces: &'a Pieces,
    /// What lies over the file.
    pub(crate) changed: &'a Changed,
    pub(crate) now: &'a Description,
    pub(crate) own: &'a Description,
    pub(crate) has_mask: bool,
    /// Whether the overviews have masks of their own.
    pub(crate) masks_overviews: bool,
}

const BAND_END: &str = "</VRTRasterBand>";

/// A file with one pixel that hides nothing. It stands for the mask of a file that has none.
const OPAQUE: &str = "opaque.tif";

impl Shown<'_> {
    pub(crate) fn write(&self, edits: &Arc<TempDir>) -> Result<EditedView> {
        let cannot =
            |error: io::Error| Error::new(format!("cannot write temporary files: {error}"));
        let folder = tempfile::Builder::new()
            .prefix("view-")
            .tempdir_in(edits.path())
            .map_err(cannot)?;
        let tie = folder.path().join("raster.vrt");
        let overviews: Vec<PathBuf> = (1..self.pieces.levels.len())
            .map(|level| folder.path().join(format!("overview-{level}.vrt")))
            .collect();

        // GDAL copies all that the file says about itself. What lies over it is added to the text.
        let driver = DriverManager::get_driver_by_name("VRT")?;
        let mut copy = self
            .file
            .dataset()
            .create_copy(&driver, &tie, &Default::default())?;
        self.now.write(&mut copy, self.own)?;
        if !self.changed.is_empty() {
            forget_statistics(&copy)?;
        }
        copy.close()?;
        if self.has_mask && !self.file.info().has_mask {
            let driver = DriverManager::get_driver_by_name("GTiff")?;
            let file = folder.path().join(OPAQUE);
            let pixel = driver.create_with_band_type::<u8, _>(file, 1, 1, 1)?;
            pixel.rasterband(1)?.fill(255.0, None)?;
            pixel.close()?;
        }
        let plain = fs::read_to_string(&tie).map_err(cannot)?;
        let text = self.lay_over(&plain, &overviews)?;
        fs::write(&tie, text).map_err(cannot)?;
        for (index, path) in overviews.iter().enumerate() {
            fs::write(path, self.overview(index + 1)?).map_err(cannot)?;
        }

        let mut known = HashSet::new();
        let files = (self.changed.values())
            .filter(|piece| known.insert(Arc::as_ptr(&piece.file)))
            .map(|piece| piece.file.clone())
            .collect();
        Ok(EditedView {
            path: self.file.info().path.clone(),
            tie,
            _folder: Arc::new(folder),
            _pieces: Arc::new(files),
            _edits: edits.clone(),
        })
    }

    fn layers(&self) -> impl Iterator<Item = Layer> {
        let mask = self.has_mask.then_some(Layer::Mask);
        (1..=self.pieces.numbers.len()).map(Layer::Band).chain(mask)
    }

    /// Adds the pieces and the overviews to the text that stands for the file.
    fn lay_over(&self, plain: &str, overviews: &[PathBuf]) -> Result<String> {
        let unexpected = || Error::new("GDAL wrote an unexpected description of the raster");
        let bands = self.pieces.numbers.len();
        let mut rest = plain;
        let mut text = String::new();
        for band in 1..=bands {
            let (own, others) = rest.split_once(BAND_END).ok_or_else(unexpected)?;
            text.push_str(own);
            self.add_pieces(&mut text, Layer::Band(band), 0)?;
            add_overviews(&mut text, overviews, band)?;
            text.push_str(BAND_END);
            rest = others;
        }
        let mask = rest.split_once("<MaskBand>").and_then(|(before, rest)| {
            let (own, after) = rest.split_once("</MaskBand>")?;
            Some((before, own, after))
        });
        let (before, own, after) = match mask {
            Some((before, own, after)) => (before, Some(own), after),
            None => {
                let end = rest.rfind("</VRTDataset>").ok_or_else(unexpected)?;
                (&rest[..end], None, &rest[end..])
            }
        };
        if rest.contains(BAND_END) != own.is_some() || own.is_some() != self.file.info().has_mask {
            return Err(unexpected());
        }
        text.push_str(before);
        if self.has_mask {
            text.push_str("<MaskBand>");
            match own {
                Some(own) => text.push_str(own.split(BAND_END).next().unwrap_or_default()),
                None => {
                    text.push_str("<VRTRasterBand dataType=\"Byte\">");
                    self.add_file(&mut text, Layer::Mask, 0)?;
                }
            }
            self.add_pieces(&mut text, Layer::Mask, 0)?;
            if self.masks_overviews {
                // In each overview the mask is the last band.
                add_overviews(&mut text, overviews, bands + 1)?;
            }
            text.push_str(BAND_END);
            text.push_str("</MaskBand>");
        }
        text.push_str(after);
        Ok(text)
    }

    /// One overview, as a raster of its own.
    fn overview(&self, level: usize) -> Result<String> {
        let (width, height) = self.pieces.levels[level];
        let mut text = format!("<VRTDataset rasterXSize=\"{width}\" rasterYSize=\"{height}\">\n");
        let mut mask = String::new();
        for layer in self.layers() {
            let (data_type, about) = match layer {
                Layer::Band(band) => {
                    let info = &self.file.info().bands[band - 1];
                    let mut about = String::new();
                    if let Some(nodata) = self.now.nodata {
                        add(
                            &mut about,
                            format_args!("<NoDataValue>{nodata}</NoDataValue>"),
                        );
                    }
                    if self.file.info().opacity_band == Some(band) {
                        about.push_str("<ColorInterp>Alpha</ColorInterp>");
                    }
                    (info.data_type.as_str(), about)
                }
                Layer::Mask if !self.masks_overviews => continue,
                Layer::Mask => ("Byte", String::new()),
            };
            let mut sources = String::new();
            self.add_file(&mut sources, layer, level)?;
            self.add_pieces(&mut sources, layer, level)?;
            let number = match layer {
                Layer::Band(band) => band,
                Layer::Mask => self.pieces.numbers.len() + 1,
            };
            add(
                &mut text,
                format_args!(
                    "<VRTRasterBand dataType=\"{data_type}\" band=\"{number}\">{about}{sources}{BAND_END}\n"
                ),
            );
            if layer == Layer::Mask {
                add(
                    &mut mask,
                    format_args!(
                        "<MaskBand><VRTRasterBand dataType=\"Byte\">{sources}{BAND_END}</MaskBand>\n"
                    ),
                );
            }
        }
        text.push_str(&mask);
        text.push_str("</VRTDataset>\n");
        Ok(text)
    }

    /// Adds the file itself, or one of its overviews.
    fn add_file(&self, text: &mut String, layer: Layer, level: usize) -> Result<()> {
        let band = match layer {
            Layer::Band(band) => band.to_string(),
            Layer::Mask => "mask,1".into(),
        };
        let (width, height) = self.pieces.levels[level];
        if layer == Layer::Mask && !self.file.info().has_mask {
            add(
                text,
                format_args!(
                    "<SimpleSource><SourceFilename relativeToVRT=\"1\">{OPAQUE}</SourceFilename><SourceBand>1</SourceBand>\
                     <SrcRect xOff=\"0\" yOff=\"0\" xSize=\"1\" ySize=\"1\"/>\
                     <DstRect xOff=\"0\" yOff=\"0\" xSize=\"{width}\" ySize=\"{height}\"/></SimpleSource>"
                ),
            );
            return Ok(());
        }
        let options = match level {
            0 => String::new(),
            _ => format!(
                "<OpenOptions><OOI key=\"OVERVIEW_LEVEL\">{}only</OOI></OpenOptions>",
                level - 1
            ),
        };
        add(
            text,
            format_args!(
                "<SimpleSource><SourceFilename relativeToVRT=\"0\">{}</SourceFilename>{options}<SourceBand>{band}</SourceBand>\
                 <SrcRect xOff=\"0\" yOff=\"0\" xSize=\"{width}\" ySize=\"{height}\"/>\
                 <DstRect xOff=\"0\" yOff=\"0\" xSize=\"{width}\" ySize=\"{height}\"/></SimpleSource>",
                escaped(self.source)?
            ),
        );
        Ok(())
    }

    fn add_pieces(&self, text: &mut String, layer: Layer, level: usize) -> Result<()> {
        let mut own: Vec<(usize, usize, &Piece)> = (self.changed.iter())
            .filter(|(place, _)| (place.layer, place.level) == (layer, level))
            .map(|(place, piece)| (place.row, place.column, piece))
            .collect();
        own.sort_unstable_by_key(|&(row, column, _)| (row, column));
        for (row, column, piece) in own {
            let to = self.pieces.window(level, (column, row));
            let (width, height) = piece.file.size;
            add(
                text,
                format_args!(
                    "<SimpleSource><SourceFilename relativeToVRT=\"0\">{}</SourceFilename><SourceBand>{}</SourceBand>\
                     <SourceProperties RasterXSize=\"{width}\" RasterYSize=\"{height}\" DataType=\"{}\" BlockXSize=\"256\" BlockYSize=\"256\"/>\
                     <SrcRect xOff=\"0\" yOff=\"{}\" xSize=\"{w}\" ySize=\"{h}\"/>\
                     <DstRect xOff=\"{}\" yOff=\"{}\" xSize=\"{w}\" ySize=\"{h}\"/></SimpleSource>\n",
                    escaped(&piece.file.path)?,
                    piece.band,
                    piece.file.numbers.name(),
                    piece.slot * self.pieces.size.1,
                    to.x,
                    to.y,
                    w = to.width,
                    h = to.height,
                ),
            );
        }
        Ok(())
    }
}

fn add_overviews(text: &mut String, overviews: &[PathBuf], band: usize) -> Result<()> {
    for overview in overviews {
        add(
            text,
            format_args!(
                "<Overview><SourceFilename relativeToVRT=\"0\">{}</SourceFilename><SourceBand>{band}</SourceBand></Overview>\n",
                escaped(overview)?
            ),
        );
    }
    Ok(())
}

fn add(text: &mut String, more: std::fmt::Arguments) {
    text.write_fmt(more).expect("writing to memory succeeds");
}

/// A path as text inside XML.
fn escaped(path: &Path) -> Result<String> {
    let name = name_of(path)?
        .into_string()
        .map_err(|_| Error::new("its name cannot be written as text"))?;
    Ok(name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;"))
}
