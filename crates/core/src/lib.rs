//! The raster engine behind the Geotiffy app, command line and SDK.
//!
//! GDAL is an implementation detail: none of its types appear in this crate's public API.

mod accuracy;
mod areas;
mod basemap;
mod classes;
mod colouring;
mod comparing;
mod compute;
mod contours;
mod convert;
mod counting;
mod crs;
mod cut;
mod damage;
mod description;
mod edit;
mod engine;
mod error;
mod features;
mod finish;
mod formula;
mod gaps;
mod identify;
mod ink;
mod job;
mod licences;
mod lines;
mod map;
mod map_picture;
mod new_file;
mod numbers;
mod overlay;
mod overviews;
mod parts;
mod patches;
mod picture;
mod pieces;
mod pixels;
mod placed;
mod placed_features;
mod profile;
mod project;
mod ramps;
mod ranges;
mod raster;
mod reclassify;
mod relief;
mod repaint;
mod retouch;
mod ruler;
mod saving;
mod settings_place;
mod sheets;
mod shrink;
mod smooth;
mod statistics;
mod style;
mod style_file;
mod table;
mod task;
mod terrain;
mod tile_cache;
mod translate;
mod volumes;
mod web;
mod within;
mod zones;

pub use accuracy::{Accuracy, MissingGrid, accuracy};
pub use basemap::{Basemap, Corner, FINEST_LEVEL, MOST_TILES, Piece, Service, TileNumber, Tiles};
pub use classes::{Class, Classes, MOST_CLASSES, MOST_VALUES, Split, UniqueValue, UniqueValues};
pub use comparing::{BandComparison, Comparison, Differences, LargestDifference};
pub use contours::{Contours, Levels, MOST_LEVELS, preview_contours, write_contours};
pub use convert::{
    Compression, ConvertOptions, Fit, Layout, Outlook, Resampling, convert, join, preview,
    preview_joined,
};
pub use counting::{Counted, Histogram, MOST_COUNTED, MOST_STEPS, ValueCount};
pub use crs::{Crs, convert_points, transform_point};
pub use cut::{Cut, Outline, Outlines, Polygon, Shape};
pub use damage::{Check, Damage};
pub use description::{BandDescription, Description};
pub use edit::{Change, Edit, Edited, Editing, NewMarking, Spot};
pub use engine::{engine_version, proj_version};
pub use error::{Error, Result};
pub use features::{Column, Entry, FeatureShape, Features, Holds, ShapeKind, VectorInfo};
pub use finish::{Finish, MOST_HIDDEN, Smoothing};
pub use formula::{Formula, Mistake, Named};
pub use gaps::{FARTHEST, FillGaps, USUAL_REACH};
pub use identify::{BandValue, Number, Pixel};
pub use job::OnProgress;
pub use licences::LICENCES;
pub use lines::LineFile;
pub use map::{
    BasemapLayer, Layer, LayerData, LayerId, Map, MissingLayer, MissingLook, RasterLayer,
    VectorLayer,
};
pub use map_picture::{Drawn, draw_map};
pub use numbers::Numbers;
pub use overlay::EditedView;
pub use overviews::{NewOverviews, TemporaryOverviews};
pub use patches::Patches;
pub use picture::Picture;
pub use pixels::{Blank, NewRaster, Stored};
pub use placed::{Area, Drawing, PlacedRaster};
pub use placed_features::{PlacedFeatures, VectorStyle};
pub use profile::{Profile, ProfilePoint, ProfileValues};
pub use project::{
    LayerContent, MOST_LAYERS, MapPicture, PROJECT_ENDING, PictureSize, Project, ProjectLayer,
};
pub use ramps::{Purpose, Ramp};
pub use raster::{BandInfo, MAX_PIXELS_PER_READ, Placement, Raster, RasterInfo, Window};
pub use reclassify::{MOST_ROWS, Reclassification, Row};
pub use relief::Light;
pub use ruler::{Measure, Ruler, crosses_itself};
pub use saving::{SavedCopy, Saving};
pub use settings_place::settings_file;
pub use sheets::Joining;
pub use smooth::SMOOTHEST;
pub use statistics::{Statistics, Values};
pub use style::{Channel, Colours, Range, Rule, Style, Within};
pub use style_file::STYLE_SUFFIX;
pub use table::Table;
pub use task::{Task, compute, preview_computed};
pub use terrain::Terrain;
pub use volumes::{Base, Rim, Volume, Volumes};
pub use web::Web;
pub use zones::{Zone, ZoneName, Zoned, Zones};

#[cfg(test)]
mod tests {
    use super::*;

    /// Reference values from pyproj 3 with PROJ 9.8.1, `always_xy=True`.
    const REFERENCE: (f64, f64) = (500_000.000_000_000_7, 4_982_950.400_226_552);
    const MILLIMETRE: f64 = 0.001;

    #[test]
    fn converts_longitude_latitude_to_utm_like_proj_does() {
        let (x, y) = transform_point(4326, 32631, 3.0, 45.0).unwrap();
        assert!((x - REFERENCE.0).abs() < MILLIMETRE, "easting {x}");
        assert!((y - REFERENCE.1).abs() < MILLIMETRE, "northing {y}");
    }

    #[test]
    fn an_unknown_epsg_code_is_an_error() {
        assert!(transform_point(4326, 999_999, 3.0, 45.0).is_err());
    }

    #[test]
    fn the_engine_is_the_release_this_repository_builds() {
        assert_eq!(engine_version(), "3.13.4");
    }

    #[test]
    fn text_from_a_file_cannot_drive_the_terminal() {
        assert_eq!(error::printable("\u{1b}[2Jname\r\n"), "[2Jname");
    }
}
