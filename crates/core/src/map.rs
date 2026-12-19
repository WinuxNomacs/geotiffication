use std::path::PathBuf;

use crate::basemap::Service;
use crate::crs::Crs;
use crate::features::VectorInfo;
use crate::placed_features::VectorStyle;
use crate::raster::RasterInfo;
use crate::style::Style;

/// Layers drawn over each other, in one coordinate system.
#[derive(Debug, Clone, Default)]
pub struct Map {
    /// The coordinate system. The first layer that has one sets it. `None` until then: every layer lies at its own
    /// coordinates. What a vector layer set, the first raster that has one replaces, unless it was set with
    /// [`Map::set_crs`] since: files of points, lines and polygons are nearly always in degrees, which is seldom what a
    /// map is wanted in.
    crs: Option<Crs>,
    /// A vector layer set it, and nothing else has since.
    is_from_vector: bool,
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
    /// Points, lines and polygons of a file.
    Vector(Box<VectorLayer>),
}

#[derive(Debug, Clone)]
pub struct VectorLayer {
    pub info: VectorInfo,
    pub style: VectorStyle,
    /// The coordinate system its numbers are taken to be in, when the file names none. `None` for that of the map.
    pub assumed: Option<Crs>,
}

impl VectorLayer {
    /// The coordinate system of its numbers: what the file says, or else what was assumed.
    pub fn crs(&self) -> Option<&Crs> {
        self.info.crs.as_ref().or(self.assumed.as_ref())
    }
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
    pub look: MissingLook,
    /// Why it cannot be opened.
    pub reason: String,
}

/// How a layer whose file cannot be opened would be shown, by the kind of file it is.
#[derive(Debug, Clone)]
pub enum MissingLook {
    Raster(Style),
    /// With the coordinate system its numbers are taken to be in, as [`VectorLayer::assumed`].
    Vector {
        style: VectorStyle,
        assumed: Option<Crs>,
    },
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
            LayerData::Vector(vector) => vector.crs(),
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
        let is_vector = matches!(data, LayerData::Vector(_));
        let is_replaced = self.will_follow_a_raster() && matches!(data, LayerData::Raster(_));
        if let Some(crs) = data.crs()
            && (self.crs.is_none() || is_replaced)
        {
            self.crs = Some(crs.clone());
            self.is_from_vector = is_vector;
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

    /// A map that is empty, or shows only basemaps, starts over: its next layer sets the coordinate system.
    pub fn remove(&mut self, id: LayerId) {
        self.layers.retain(|layer| layer.id != id);
        let is_bare = (self.layers.iter()).all(|layer| matches!(layer.data, LayerData::Basemap(_)));
        if is_bare {
            self.crs = None;
            self.is_from_vector = false;
        }
    }

    pub fn crs(&self) -> Option<&Crs> {
        self.crs.as_ref()
    }

    /// Gives the map a coordinate system, as when the user chooses one or a project brings its own. No raster replaces it,
    /// also when it is the one that the map has already.
    pub fn set_crs(&mut self, crs: Option<Crs>) {
        self.crs = crs;
        self.is_from_vector = false;
    }

    /// Gives a map that has no coordinate system that of a layer, as when the layer is added: for a layer whose file
    /// names one only since it was read again.
    pub fn follow(&mut self, id: LayerId) {
        let layer = self.layers.iter().find(|layer| layer.id == id);
        if let (None, Some(layer)) = (&self.crs, layer)
            && let Some(crs) = layer.data.crs()
        {
            self.crs = Some(crs.clone());
            self.is_from_vector = matches!(layer.data, LayerData::Vector(_));
        }
    }

    /// Whether the first raster with a coordinate system will replace that of the map, which a vector layer set.
    pub fn will_follow_a_raster(&self) -> bool {
        self.crs.is_some() && self.is_from_vector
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
        assert_eq!(map.crs(), None);
        let photo = map.add("photo", data(Some(32631)));
        map.add("heights", data(Some(4326)));
        assert_eq!(map.crs().unwrap().epsg, Some(32631));
        for id in [scan, photo, map.layers()[0].id()] {
            map.remove(id);
        }
        assert!(map.layers().is_empty() && map.crs().is_none());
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
        assert_eq!(map.crs(), None);
        let photo = map.add("photo", data(Some(32631)));
        map.add("streets again", basemap());
        assert_eq!(map.crs().unwrap().epsg, Some(32631));
        map.remove(photo);
        assert_eq!(map.crs(), None, "only basemaps are left");
        assert_eq!(names(&map), "streets againstreets");
    }

    fn vector(epsg: Option<u32>) -> LayerData {
        let features = crate::features::Features::from_shapes(
            epsg.map(|code| Crs::from_epsg(code).unwrap()),
            &[],
        );
        LayerData::Vector(Box::new(VectorLayer {
            info: features.info().clone(),
            style: VectorStyle::nth(0),
            assumed: None,
        }))
    }

    #[test]
    fn a_layer_whose_file_got_a_coordinate_system_gives_it_to_a_map_without_one() {
        let epsg = |map: &Map| map.crs().and_then(|crs| crs.epsg);
        let mut map = Map::default();
        let roads = map.add("roads", vector(None));
        let scan = map.add("scan", data(None));
        map.follow(roads);
        assert_eq!(epsg(&map), None, "it still names none");
        // Read again, the file names one.
        map.layer_mut(roads).unwrap().data = vector(Some(4326));
        map.follow(scan);
        assert_eq!(epsg(&map), None, "the other layer has none");
        map.follow(roads);
        assert_eq!(epsg(&map), Some(4326));
        // As when it was added so: a raster replaces what a vector layer set.
        assert!(map.will_follow_a_raster());
        map.layer_mut(scan).unwrap().data = data(Some(32631));
        map.follow(scan);
        assert_eq!(epsg(&map), Some(4326), "the map has one already");
    }

    #[test]
    fn what_a_vector_layer_set_the_first_raster_replaces_unless_it_is_kept() {
        let epsg = |map: &Map| map.crs().and_then(|crs| crs.epsg);
        let mut map = Map::default();
        map.add("roads", vector(Some(4326)));
        assert_eq!(epsg(&map), Some(4326));
        map.add("more roads", vector(Some(3857)));
        map.add("scan", data(None));
        assert_eq!(
            epsg(&map),
            Some(4326),
            "neither has anything to replace it with"
        );
        assert!(map.will_follow_a_raster());
        map.add("photo", data(Some(32631)));
        assert_eq!(epsg(&map), Some(32631));
        map.add("heights", data(Some(32632)));
        assert_eq!(epsg(&map), Some(32631), "a raster set it");

        let mut map = Map::default();
        map.add("roads", vector(Some(4326)));
        // The very one it has, which the user confirms so.
        map.set_crs(map.crs().cloned());
        assert!(!map.will_follow_a_raster());
        map.add("photo", data(Some(32631)));
        assert_eq!(epsg(&map), Some(4326), "the user chose it");

        // A basemap or a missing layer has nothing to replace it with, and what is left when all but basemaps are gone
        // starts over.
        let mut map = Map::default();
        let roads = map.add("roads", vector(Some(4326)));
        map.remove(roads);
        assert!(!map.will_follow_a_raster() && map.crs().is_none());

        // One that names no system leaves the map as it is, and lies at its own numbers.
        let mut map = Map::default();
        map.add("points", vector(None));
        assert_eq!(epsg(&map), None);
        map.add("photo", data(Some(32631)));
        map.add("roads", vector(Some(4326)));
        assert_eq!(epsg(&map), Some(32631));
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
