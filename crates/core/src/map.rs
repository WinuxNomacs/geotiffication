use std::path::PathBuf;

use crate::basemap::Service;
use crate::crs::Crs;
use crate::raster::RasterInfo;
use crate::style::Style;

/// Layers drawn over each other, in one coordinate system.
#[derive(Debug, Clone, Default)]
pub struct Map {
    /// The first layer that has one sets it. `None` until then: every layer lies at its own coordinates.
    pub crs: Option<Crs>,
    /// From the top down.
    layers: Vec<Layer>,
    last_id: u64,
}

/// Names a layer for as long as its map exists. Never used again for another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerId(u64);

#[derive(Debug, Clone)]
pub struct Layer {
    id: LayerId,
    pub name: String,
    pub is_visible: bool,
    /// From 0, which is see-through, to 1.
    pub opacity: f32,
    pub data: LayerData,
}

/// What a layer shows.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum LayerData {
    Raster(Box<RasterLayer>),
    /// A layer of a project whose file cannot be opened. It keeps its place and style until the file is found.
    Missing(Box<MissingLayer>),
    /// Tiles of a web service, drawn in the coordinate system of the map. It does not set that system.
    Basemap(Box<BasemapLayer>),
}

#[derive(Debug, Clone)]
pub struct BasemapLayer {
    pub service: Service,
}

#[derive(Debug, Clone)]
pub struct RasterLayer {
    pub info: RasterInfo,
    pub style: Style,
}

#[derive(Debug, Clone)]
pub struct MissingLayer {
    pub file: PathBuf,
    pub style: Style,
    /// Why it cannot be opened.
    pub reason: String,
}

impl Layer {
    pub fn id(&self) -> LayerId {
        self.id
    }
}

impl LayerData {
    pub fn crs(&self) -> Option<&Crs> {
        match self {
            LayerData::Raster(raster) => raster.info.crs.as_ref(),
            LayerData::Missing(_) | LayerData::Basemap(_) => None,
        }
    }
}

impl Map {
    /// From the top down.
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    pub fn layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|layer| layer.id == id)
    }

    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.id == id)
    }

    /// Adds a layer on top of the others.
    pub fn add(&mut self, name: impl Into<String>, data: LayerData) -> LayerId {
        if self.crs.is_none() {
            self.crs = data.crs().cloned();
        }
        self.last_id += 1;
        let id = LayerId(self.last_id);
        let layer = Layer {
            id,
            name: name.into(),
            is_visible: true,
            opacity: 1.0,
            data,
        };
        self.layers.insert(0, layer);
        id
    }

    /// A map that is empty, or shows only basemaps, starts over: its next raster sets the coordinate system.
    pub fn remove(&mut self, id: LayerId) {
        self.layers.retain(|layer| layer.id != id);
        let is_bare = (self.layers.iter()).all(|layer| matches!(layer.data, LayerData::Basemap(_)));
        if is_bare {
            self.crs = None;
        }
    }

    /// Moves a layer to a place counted from the top, as it will be when the layer is there.
    pub fn move_to(&mut self, id: LayerId, place: usize) {
        if let Some(from) = self.layers.iter().position(|layer| layer.id == id) {
            let layer = self.layers.remove(from);
            self.layers.insert(place.min(self.layers.len()), layer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{Channel, Rule};

    fn data(epsg: Option<u32>) -> LayerData {
        let info = RasterInfo {
            path: "map.tif".into(),
            format: "GeoTIFF",
            file_size: 0,
            width: 1,
            height: 1,
            bands: Vec::new(),
            opacity_band: None,
            has_mask: false,
            compression: None,
            crs: epsg.map(|code| Crs::from_epsg(code).unwrap()),
            placement: None,
        };
        let style = Style::grey(Channel::new(1, Rule::USUAL));
        LayerData::Raster(Box::new(RasterLayer { info, style }))
    }

    fn names(map: &Map) -> String {
        map.layers().iter().map(|layer| &layer.name[..]).collect()
    }

    #[test]
    fn the_first_layer_with_a_coordinate_system_sets_that_of_the_map() {
        let mut map = Map::default();
        let scan = map.add("scan", data(None));
        assert_eq!(map.crs, None);
        let photo = map.add("photo", data(Some(32631)));
        map.add("heights", data(Some(4326)));
        assert_eq!(map.crs.as_ref().unwrap().epsg, Some(32631));
        for id in [scan, photo, map.layers()[0].id()] {
            map.remove(id);
        }
        assert!(map.layers().is_empty() && map.crs.is_none());
    }

    #[test]
    fn a_basemap_never_sets_the_coordinate_system_of_the_map() {
        let mut map = Map::default();
        let osm = Service::find("openstreetmap").unwrap();
        let basemap = || {
            LayerData::Basemap(Box::new(BasemapLayer {
                service: osm.clone(),
            }))
        };
        map.add("streets", basemap());
        assert_eq!(map.crs, None);
        let photo = map.add("photo", data(Some(32631)));
        map.add("streets again", basemap());
        assert_eq!(map.crs.as_ref().unwrap().epsg, Some(32631));
        map.remove(photo);
        assert_eq!(map.crs, None, "only basemaps are left");
        assert_eq!(names(&map), "streets againstreets");
    }

    #[test]
    fn layers_can_be_moved_to_any_place() {
        let mut map = Map::default();
        let c = map.add("c", data(None));
        map.add("b", data(None));
        let a = map.add("a", data(None));
        assert_eq!(names(&map), "abc");
        map.move_to(a, 1);
        assert_eq!(names(&map), "bac");
        map.move_to(a, 99);
        assert_eq!(names(&map), "bca");
        map.move_to(c, 0);
        assert_eq!(names(&map), "cba");
    }
}
