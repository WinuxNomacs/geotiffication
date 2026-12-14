//! The layers that the panels can use, with their files.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use geotiffy_core::{Colours, LayerData, LayerId, Map, RasterInfo, Style, TemporaryOverviews};

use super::Shown;

/// The file of a layer, as it is now.
#[derive(Clone)]
pub struct Source {
    pub layer: LayerId,
    pub file: PathBuf,
    pub overviews: Option<Arc<TemporaryOverviews>>,
    /// Changes when the file is read again.
    pub version: u64,
}

impl PartialEq for Source {
    fn eq(&self, other: &Self) -> bool {
        (self.layer, self.version) == (other.layer, other.version)
    }
}

/// A layer whose values can be used.
pub struct Candidate<'a> {
    pub source: Source,
    pub name: &'a str,
    pub is_visible: bool,
    /// Whether it has a place on the map.
    pub is_placed: bool,
    pub info: &'a RasterInfo,
    pub style: &'a Style,
}

impl Candidate<'_> {
    pub fn layer(&self) -> LayerId {
        self.source.layer
    }

    /// The first band that the map shows of it.
    pub fn band(&self) -> usize {
        self.style.bands().first().copied().unwrap_or(1)
    }

    /// Whether the map shows one band of it whose values can be compared, and not a photo or classes.
    pub fn shows_heights(&self) -> bool {
        let colours = &self.style.colours;
        matches!(
            colours,
            Colours::Ramp { .. } | Colours::Classes(_) | Colours::Relief { .. }
        )
    }
}

/// The layers with a raster, from the top down.
pub fn candidates<'a>(map: &'a Map, shown: &HashMap<LayerId, Shown>) -> Vec<Candidate<'a>> {
    let layers = map.layers().iter().filter_map(|layer| {
        let (LayerData::Raster(raster), Some(shown)) = (&layer.data, shown.get(&layer.id())) else {
            return None;
        };
        Some(Candidate {
            source: Source {
                layer: layer.id(),
                file: shown.file.clone(),
                overviews: shown.temporary.clone(),
                version: shown.version.file,
            },
            name: &layer.name,
            is_visible: layer.is_visible,
            is_placed: shown.position.is_ok(),
            info: &raster.info,
            style: &raster.style,
        })
    });
    layers.collect()
}
