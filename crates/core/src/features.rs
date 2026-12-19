//! Points, lines and polygons, read from a file into memory whole.

use std::collections::HashSet;
use std::ffi::{CStr, c_int};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gdal::vector::{
    Geometry, LayerAccess, OGRFieldType, OGRwkbGeometryType, geometry_type_flatten,
    geometry_type_has_z,
};
use gdal::{Dataset, DatasetOptions, GdalOpenFlags};

use crate::crs::Crs;
use crate::engine;
use crate::error::{Error, Result, printable};
use crate::job::{OnProgress, report};
use crate::new_file::SHAPEFILE;
use crate::placed::Area;

/// The kinds of file that can be opened: GDAL's name for each, ours, and what their names end in.
const FORMATS: [(&str, &str, &[&str]); 4] = [
    ("GeoJSON", "GeoJSON", &["geojson", "json"]),
    (
        "GeoJSONSeq",
        "GeoJSON lines",
        &["geojsonl", "geojsons", "ndjson"],
    ),
    ("ESRI Shapefile", "Shapefile", &["shp"]),
    ("DXF", "DXF", &["dxf"]),
];

/// The largest file, with those that belong to it. GDAL holds some kinds in memory whole while it reads them.
const MOST_BYTES: u64 = 1024 * 1024 * 1024;

/// How much memory the features of a file may take.
pub(crate) const MOST_MEMORY: usize = 1024 * 1024 * 1024;

/// A table with more is a mistake, or meant to do harm.
const MOST_COLUMNS: usize = 4096;

/// Of so many different texts in a column, each is kept once. A column with more has hardly any twice.
const MOST_SHARED: usize = 10_000;

/// After so many features the caller hears of the progress, and can stop.
const FEATURES_AT_ONCE: usize = 1024;

/// What a file with points, lines or polygons says about itself.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorInfo {
    pub path: PathBuf,
    /// The kind of file, such as `GeoJSON` or `Shapefile`.
    pub format: &'static str,
    /// With the files that belong to it.
    pub file_size: u64,
    pub crs: Option<Crs>,
    /// Where the features lie. `None` when there are none.
    pub extent: Option<Area>,
    pub features: usize,
    /// How many features have points, how many lines, and how many polygons. One can have several of them.
    pub points: usize,
    pub lines: usize,
    pub polygons: usize,
    /// How many have no place on a map.
    pub without_place: usize,
    /// All points, and all corners of lines and polygons.
    pub corners: usize,
    /// The lowest and the highest, when there are any.
    pub heights: Option<(f64, f64)>,
    pub columns: Vec<Column>,
}

/// What a file knows about each of its features, beside its shape.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub name: String,
    pub holds: Holds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    Text,
    Whole,
    Number,
}

/// What a feature has in a column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Entry<'a> {
    Text(&'a str),
    Whole(i64),
    Number(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKind {
    Points,
    Line,
    /// An outline and the holes in it. Each ends where it begins.
    Polygon,
}

/// A part of a feature.
#[derive(Debug, Clone, Copy)]
pub struct FeatureShape<'a> {
    pub kind: ShapeKind,
    features: &'a Features,
    /// Its rings, from the first up to the second.
    rings: (usize, usize),
}

/// The features of a file. They keep the coordinates of the file.
#[derive(Debug)]
pub struct Features {
    info: VectorInfo,
    pub(crate) corners: Vec<(f64, f64)>,
    /// One for each corner, or none at all. NaN for a corner without a height.
    heights: Vec<f64>,
    /// Where each run of corners ends.
    pub(crate) rings: Vec<u32>,
    /// What each shape is, and where its rings end.
    pub(crate) shapes: Vec<(ShapeKind, u32)>,
    /// Where the shapes of each feature end.
    pub(crate) ends: Vec<u32>,
    /// In the order of the columns.
    entries: Vec<Entries>,
    /// What all of it takes, in bytes, as it was counted while reading.
    memory: usize,
}

#[derive(Debug)]
enum Entries {
    Text(Vec<Option<Arc<str>>>),
    Whole(Vec<Option<i64>>),
    Number(Vec<Option<f64>>),
}

impl Features {
    /// Reads a GeoJSON, Shapefile or DXF file.
    pub fn open(path: impl AsRef<Path>, on_progress: OnProgress) -> Result<Self> {
        let path = path.as_ref();
        open(path, on_progress)
            .map_err(|error| error.context(format_args!("cannot open {}", path.display())))
    }

    /// Whether the name of a file ends as those do that [`Features::open`] reads.
    pub fn is_named_so(path: &Path) -> bool {
        let ending = path.extension().unwrap_or_default().to_ascii_lowercase();
        Features::endings().any(|known| ending == *known)
    }

    /// What the names of such files end in, in small letters and without the dot.
    pub fn endings() -> impl Iterator<Item = &'static str> {
        FORMATS.iter().flat_map(|(_, _, endings)| *endings).copied()
    }

    pub fn info(&self) -> &VectorInfo {
        &self.info
    }

    /// What the features take in memory, in bytes.
    pub(crate) fn memory(&self) -> usize {
        self.memory
    }

    /// The parts of a feature, which is counted from 0.
    pub fn shapes(&self, feature: usize) -> impl Iterator<Item = FeatureShape<'_>> {
        let (first, end) = between(&self.ends, feature, |&end| end);
        (first..end).map(|shape| FeatureShape {
            kind: self.shapes[shape].0,
            features: self,
            rings: between(&self.shapes, shape, |shape| shape.1),
        })
    }

    /// What a feature has in a column, both counted from 0. `None` when the file does not say.
    pub fn entry(&self, feature: usize, column: usize) -> Option<Entry<'_>> {
        match &self.entries[column] {
            Entries::Text(all) => all[feature].as_deref().map(Entry::Text),
            Entries::Whole(all) => all[feature].map(Entry::Whole),
            Entries::Number(all) => all[feature].map(Entry::Number),
        }
    }
}

/// From where to where the parts of one of them go, when each only says where its own end.
pub(crate) fn between<T>(all: &[T], index: usize, end: impl Fn(&T) -> u32) -> (usize, usize) {
    let first = index.checked_sub(1).map_or(0, |before| end(&all[before]));
    (first as usize, end(&all[index]) as usize)
}

impl<'a> FeatureShape<'a> {
    /// Its points, its line, or its outline and then its holes, each with the height of every corner. The heights are empty when
    /// the file has none, and NaN where one is missing.
    pub fn rings(&self) -> impl Iterator<Item = (&'a [(f64, f64)], &'a [f64])> + use<'a> {
        let all = self.features;
        (self.rings.0..self.rings.1).map(move |ring| {
            let (first, end) = between(&all.rings, ring, |&end| end);
            let heights = match all.heights.is_empty() {
                true => &[][..],
                false => &all.heights[first..end],
            };
            (&all.corners[first..end], heights)
        })
    }
}

/// Opens a file with GDAL, with these of its drivers and no others.
pub(crate) fn open_vectors(file: &Path, drivers: &[&str], otherwise: &str) -> Result<Dataset> {
    engine::start();
    let cannot = |error: std::io::Error| Error::new(error.to_string());
    if !fs::metadata(file).map_err(cannot)?.is_file() {
        return Err(Error::new("not a file"));
    }
    // GDAL does not say when the system refuses.
    fs::File::open(file).map_err(cannot)?;
    // An absolute path to a file that exists is never taken for anything else by GDAL.
    let path = std::path::absolute(file).map_err(cannot)?;
    engine::forget_error();
    Dataset::open_ex(
        &path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_READONLY | GdalOpenFlags::GDAL_OF_VECTOR,
            allowed_drivers: Some(drivers),
            ..Default::default()
        },
    )
    .map_err(|_| engine::failure().unwrap_or_else(|| Error::new(otherwise)))
}

/// With the files beside it that GDAL reads together with it.
fn size_with_others(file: &Path) -> u64 {
    let size = |file: &Path| fs::metadata(file).map_or(0, |about| about.len());
    let is_shapefile = (file.extension()).is_some_and(|it| it.eq_ignore_ascii_case("shp"));
    let others = SHAPEFILE.iter().filter(|_| is_shapefile).map(|ending| {
        let beside = file.with_extension(ending);
        match beside.exists() {
            true => size(&beside),
            // Where small and capital letters are not the same, GDAL looks for both.
            false => size(&file.with_extension(ending.to_ascii_uppercase())),
        }
    });
    size(file) + others.sum::<u64>()
}

/// Farther from the middle than any coordinate system reaches: numbers of this size no longer tell places a metre apart.
const FARTHEST: f64 = 1e15;

/// Whether a corner can be drawn. One that is endless, or so far away that the size of all corners together has no end,
/// cannot.
pub(crate) fn is_a_place((x, y): (f64, f64)) -> bool {
    x.abs() <= FARTHEST && y.abs() <= FARTHEST
}

fn open(path: &Path, on_progress: OnProgress) -> Result<Features> {
    // As a raster does: what is drawn later is this file, wherever the program is then.
    let whole = std::path::absolute(path).map_err(|error| Error::new(error.to_string()))?;
    let path = whole.as_path();
    let file_size = size_with_others(path);
    if file_size > MOST_BYTES {
        return Err(Error::new(format!(
            "it is too large: {file_size} bytes, and {MOST_BYTES} is the most"
        )));
    }
    report(on_progress, 0, 1)?;
    let dataset = open_vectors(
        path,
        &FORMATS.map(|format| format.0),
        "it is neither GeoJSON, a Shapefile nor DXF",
    )?;
    let driver = dataset.driver().short_name();
    let format = FORMATS.iter().find(|format| format.0 == driver);
    let format = format.map_or("unknown", |format| format.1);
    let mut layer = dataset.layer(0)?;

    let definitions: Vec<_> = layer.defn().fields().collect();
    if definitions.len() > MOST_COLUMNS {
        return Err(Error::new(format!(
            "it has {} columns, and {MOST_COLUMNS} is the most",
            definitions.len()
        )));
    }
    let columns: Vec<Column> = (definitions.iter())
        .map(|field| Column {
            name: printable(&field.name()),
            holds: match field.field_type() {
                OGRFieldType::OFTInteger | OGRFieldType::OFTInteger64 => Holds::Whole,
                OGRFieldType::OFTReal => Holds::Number,
                _ => Holds::Text,
            },
        })
        .collect();
    let mut reading = Reading {
        shared: vec![HashSet::new(); columns.len()],
        memory: 0,
        kinds: [0; 3],
        without_place: 0,
        found: Features {
            entries: columns.iter().map(|it| Entries::new(it.holds)).collect(),
            info: VectorInfo {
                path: path.to_owned(),
                format,
                file_size,
                crs: layer.spatial_ref().as_ref().map(Crs::of),
                extent: None,
                features: 0,
                points: 0,
                lines: 0,
                polygons: 0,
                without_place: 0,
                corners: 0,
                heights: None,
                columns,
            },
            corners: Vec::new(),
            heights: Vec::new(),
            rings: Vec::new(),
            shapes: Vec::new(),
            ends: Vec::new(),
            memory: 0,
        },
    };
    let expected = layer.try_feature_count().unwrap_or(0) as usize;
    for (index, feature) in layer.features().enumerate() {
        if index % FEATURES_AT_ONCE == 0 {
            report(on_progress, index.min(expected), expected)?;
        }
        reading.add(&feature)?;
    }
    if let Some(error) = engine::failure() {
        return Err(error);
    }
    report(on_progress, 1, 1)?;
    Ok(reading.finish())
}

/// The shapes of one feature made in memory: the kind of each, and its rings.
#[cfg(test)]
pub(crate) type Shapes = Vec<(ShapeKind, Vec<Vec<(f64, f64)>>)>;

#[cfg(test)]
impl Features {
    /// Features made in memory: for each one its shapes, and for each shape its rings.
    pub(crate) fn from_shapes(crs: Option<Crs>, features: &[Shapes]) -> Features {
        let mut reading = Reading {
            found: Features {
                info: VectorInfo {
                    path: PathBuf::new(),
                    format: "memory",
                    file_size: 0,
                    crs,
                    extent: None,
                    features: 0,
                    points: 0,
                    lines: 0,
                    polygons: 0,
                    without_place: 0,
                    corners: 0,
                    heights: None,
                    columns: Vec::new(),
                },
                corners: Vec::new(),
                heights: Vec::new(),
                rings: Vec::new(),
                shapes: Vec::new(),
                ends: Vec::new(),
                entries: Vec::new(),
                memory: 0,
            },
            shared: Vec::new(),
            memory: 0,
            kinds: [0; 3],
            without_place: 0,
        };
        for shapes in features {
            for (kind, rings) in shapes {
                for ring in rings {
                    let found = &mut reading.found;
                    found.corners.extend(ring);
                    // As the reader of files closes outlines.
                    if *kind == ShapeKind::Polygon && ring.first() != ring.last() {
                        found.corners.push(ring[0]);
                    }
                    found.rings.push(found.corners.len() as u32);
                }
                reading.end_shape(*kind).unwrap();
                reading.kinds[*kind as usize] += 1;
            }
            reading.without_place += usize::from(shapes.is_empty());
            reading.found.ends.push(reading.found.shapes.len() as u32);
        }
        reading.finish()
    }
}

/// Features as they come from the file.
struct Reading {
    found: Features,
    /// The texts of each column that were met already.
    shared: Vec<HashSet<Arc<str>>>,
    /// What all of it takes, in bytes.
    memory: usize,
    /// As [`ShapeKind`] has them.
    kinds: [usize; 3],
    without_place: usize,
}

impl Entries {
    fn new(holds: Holds) -> Self {
        match holds {
            Holds::Text => Entries::Text(Vec::new()),
            Holds::Whole => Entries::Whole(Vec::new()),
            Holds::Number => Entries::Number(Vec::new()),
        }
    }
}

impl Reading {
    fn add(&mut self, feature: &gdal::vector::Feature) -> Result<()> {
        let first = self.found.shapes.len();
        // Not `Feature::geometry`, which panics for one that has none.
        if let Ok(geometry) = feature.geometry_by_index(0)
            && geometry.has_gdal_ptr()
        {
            self.add_shape(geometry)?;
        }
        let added = &self.found.shapes[first..];
        self.without_place += usize::from(added.is_empty());
        for kind in [ShapeKind::Points, ShapeKind::Line, ShapeKind::Polygon] {
            self.kinds[kind as usize] += usize::from(added.iter().any(|shape| shape.0 == kind));
        }
        self.found.ends.push(self.found.shapes.len() as u32);
        self.use_memory(size_of::<u32>())?;

        for column in 0..self.found.entries.len() {
            let mut text_size = 0;
            // SAFETY: the feature outlives the calls, and it has as many columns as its layer, whose number fits.
            unsafe {
                let (feature, field) = (feature.c_feature(), column as c_int);
                let is_there = gdal_sys::OGR_F_IsFieldSetAndNotNull(feature, field) != 0;
                match &mut self.found.entries[column] {
                    Entries::Whole(all) => all.push(
                        is_there.then(|| gdal_sys::OGR_F_GetFieldAsInteger64(feature, field)),
                    ),
                    Entries::Number(all) => {
                        all.push(is_there.then(|| gdal_sys::OGR_F_GetFieldAsDouble(feature, field)))
                    }
                    Entries::Text(all) => all.push(is_there.then(|| {
                        let text = CStr::from_ptr(gdal_sys::OGR_F_GetFieldAsString(feature, field));
                        let text = text.to_string_lossy();
                        let shared = &mut self.shared[column];
                        if let Some(known) = shared.get(&*text) {
                            return known.clone();
                        }
                        let text: Arc<str> = text.into();
                        // With the two counters in front of the letters.
                        text_size = text.len() + 2 * size_of::<usize>();
                        if shared.len() < MOST_SHARED {
                            shared.insert(text.clone());
                        }
                        text
                    })),
                }
            }
            self.use_memory(size_of::<Option<i64>>() + text_size)?;
        }
        Ok(())
    }

    fn use_memory(&mut self, bytes: usize) -> Result<()> {
        self.memory += bytes;
        match self.memory > MOST_MEMORY {
            true => Err(Error::new(format!(
                "it holds too much: its features would take more than {} MB of memory",
                MOST_MEMORY / (1024 * 1024)
            ))),
            false => Ok(()),
        }
    }

    /// Adds a shape, which can be several in one.
    fn add_shape(&mut self, geometry: &Geometry) -> Result<()> {
        let kind = match geometry_type_flatten(geometry.geometry_type()) {
            OGRwkbGeometryType::wkbPoint => ShapeKind::Points,
            OGRwkbGeometryType::wkbLineString | OGRwkbGeometryType::wkbLinearRing => {
                ShapeKind::Line
            }
            OGRwkbGeometryType::wkbPolygon | OGRwkbGeometryType::wkbTriangle => ShapeKind::Polygon,
            OGRwkbGeometryType::wkbMultiPoint => {
                for part in 0..geometry.geometry_count() {
                    self.add_ring(&geometry.get_geometry(part), false)?;
                }
                return self.end_shape(ShapeKind::Points);
            }
            // Those that hold others.
            _ => {
                for part in 0..geometry.geometry_count() {
                    self.add_shape(&geometry.get_geometry(part))?;
                }
                return Ok(());
            }
        };
        match kind {
            ShapeKind::Polygon => {
                for part in 0..geometry.geometry_count() {
                    let is_outline = part == 0;
                    let is_added = self.add_ring(&geometry.get_geometry(part), true)?;
                    // The holes of nothing are not a shape.
                    if is_outline && !is_added {
                        return Ok(());
                    }
                }
            }
            _ => {
                self.add_ring(geometry, false)?;
            }
        }
        self.end_shape(kind)
    }

    /// What rings were added since the last shape become one.
    fn end_shape(&mut self, kind: ShapeKind) -> Result<()> {
        let begun = self.found.shapes.last().map_or(0, |shape| shape.1);
        let end = self.found.rings.len() as u32;
        if end > begun {
            self.found.shapes.push((kind, end));
            self.use_memory(size_of::<(ShapeKind, u32)>())?;
        }
        Ok(())
    }

    /// Adds a run of corners, unless it is empty or has some that are not numbers. Says whether it did. An outline that does
    /// not end where it begins, which GDAL lets pass with a warning, gets its first corner again when `closes`: what fills
    /// it counts on that.
    fn add_ring(&mut self, geometry: &Geometry, closes: bool) -> Result<bool> {
        // With the corner that may be added.
        let count = geometry.point_count() + usize::from(closes);
        let has_heights = geometry_type_has_z(geometry.geometry_type());
        let found = &mut self.found;
        let widens = has_heights && found.heights.is_empty();
        let mut bytes = size_of::<u32>() + count * size_of::<(f64, f64)>();
        if widens {
            bytes += found.corners.len() * size_of::<f64>();
        }
        if has_heights || !found.heights.is_empty() {
            bytes += count * size_of::<f64>();
        }
        // Before any of it is copied.
        self.use_memory(bytes)?;
        let mut points = Vec::with_capacity(count);
        geometry.get_points(&mut points);
        if closes
            && let (Some(&first), Some(&last)) = (points.first(), points.last())
            && (first.0, first.1) != (last.0, last.1)
        {
            points.push(first);
        }
        let is_whole = points.iter().all(|point| is_a_place((point.0, point.1)));
        if points.is_empty() || !is_whole {
            return Ok(false);
        }
        let found = &mut self.found;
        if widens {
            found.heights.resize(found.corners.len(), f64::NAN);
        }
        found.corners.extend(points.iter().map(|it| (it.0, it.1)));
        if has_heights {
            let heights = points.iter().map(|it| it.2);
            found.heights.extend(heights);
        } else if !found.heights.is_empty() {
            found.heights.resize(found.corners.len(), f64::NAN);
        }
        found.rings.push(found.corners.len() as u32);
        Ok(true)
    }

    fn finish(self) -> Features {
        let mut found = self.found;
        found.memory = self.memory;
        let heights = found.heights.iter().copied().filter(|it| it.is_finite());
        let info = &mut found.info;
        info.heights = heights.fold(None, |all: Option<(f64, f64)>, height| {
            let (lowest, highest) = all.unwrap_or((height, height));
            Some((lowest.min(height), highest.max(height)))
        });
        info.extent = Area::around(found.corners.iter().copied());
        info.features = found.ends.len();
        info.corners = found.corners.len();
        [info.points, info.lines, info.polygons] = self.kinds;
        info.without_place = self.without_place;
        found
    }
}

#[cfg(test)]
mod tests {
    use crate::engine;

    unsafe extern "C" {
        fn CPLHTTPEnabled() -> std::ffi::c_int;
    }

    /// A GeoJSON file can name an address on the web as its coordinate system, and GDAL would ask there.
    #[test]
    fn gdal_cannot_use_the_network() {
        engine::start();
        // SAFETY: takes nothing and only answers.
        assert_eq!(unsafe { CPLHTTPEnabled() }, 0);
    }
}
