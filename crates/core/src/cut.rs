//! What to keep of a raster: a rectangle, or polygons.

use std::fs;
use std::path::Path;

use gdal::vector::{Geometry, LayerAccess, OGRwkbGeometryType, geometry_type_flatten};
use gdal::{Dataset, DatasetOptions, GdalOpenFlags};

use crate::crs::{Conversion, Crs};
use crate::engine;
use crate::error::{Error, Result};
use crate::placed::Area;
use crate::raster::Window;

/// The largest file with polygons, and the most corners in it. Both are read into memory whole.
const MOST_BYTES: u64 = 256 * 1024 * 1024;
const MOST_CORNERS: usize = 2_000_000;

/// The part of a raster to keep.
#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    pub shape: Shape,
    /// That of the shape. Without one, the shape has the coordinates of the raster.
    pub crs: Option<Crs>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Area(Area),
    /// Pixels whose middle lies in any of them are kept.
    Polygons(Vec<Polygon>),
}

/// An outline and the holes in it. Each ends where it begins, whether the first corner is repeated or not.
pub type Polygon = Vec<Vec<(f64, f64)>>;

/// Outlines that are looked at one by one.
#[derive(Debug, Clone, PartialEq)]
pub struct Outlines {
    pub list: Vec<Outline>,
    /// Without one, they have the coordinates of the raster.
    pub crs: Option<Crs>,
    /// What the file says about each, by the names of its columns.
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub name: String,
    /// More than one when it has several parts.
    pub polygons: Vec<Polygon>,
}

impl Outlines {
    /// A single one, called 1.
    pub fn one(polygon: Polygon, crs: Option<Crs>) -> Self {
        let outline = Outline {
            name: "1".into(),
            polygons: vec![polygon],
        };
        Outlines {
            list: vec![outline],
            crs,
            fields: Vec::new(),
        }
    }

    /// Reads the polygons of a GeoJSON file or a Shapefile. They are called what `field` says, or else by their numbers.
    pub fn load(file: &Path, field: Option<&str>) -> Result<Self> {
        load(file, field).map_err(|error| {
            error.context(format_args!(
                "cannot use the polygons in {}",
                file.display()
            ))
        })
    }
}

impl From<Outlines> for Cut {
    fn from(outlines: Outlines) -> Self {
        let polygons = outlines.list.into_iter().flat_map(|it| it.polygons);
        Cut {
            shape: Shape::Polygons(polygons.collect()),
            crs: outlines.crs,
        }
    }
}

impl Cut {
    /// Reads the polygons of a GeoJSON file or a Shapefile.
    pub fn load(file: &Path) -> Result<Self> {
        Outlines::load(file, None).map(Cut::from)
    }

    /// The shape in another coordinate system, with corners added where that bends its sides by more than `exactness`.
    pub(crate) fn outlines(&self, to: Option<&Crs>, exactness: f64) -> Result<Vec<Polygon>> {
        let conversion = match (&self.crs, to) {
            (Some(from), Some(to)) => Conversion::between(from, to)?,
            _ => None,
        };
        if let Shape::Area(area) = &self.shape
            && !(area.width() > 0.0 && area.height() > 0.0)
        {
            return Err(Error::new(
                "the area is empty: its east must lie beyond its west, and its north beyond its south",
            ));
        }
        let polygons = match &self.shape {
            Shape::Polygons(polygons) => polygons.clone(),
            Shape::Area(area) => vec![vec![vec![
                (area.west, area.north),
                (area.east, area.north),
                (area.east, area.south),
                (area.west, area.south),
            ]]],
        };
        let is_real = |outline: &Vec<(f64, f64)>| {
            (outline.iter()).all(|corner| corner.0.is_finite() && corner.1.is_finite())
        };
        if !polygons.iter().flatten().all(is_real) {
            return Err(Error::new("the area has corners that are not numbers"));
        }
        let Some(conversion) = conversion else {
            return Ok(polygons);
        };
        let polygons: Vec<Polygon> = polygons
            .into_iter()
            .map(|outlines| {
                let bent = outlines.into_iter();
                bent.map(|outline| bend(outline, &conversion, exactness))
                    .collect()
            })
            .collect();
        match polygons.iter().flatten().all(is_real) {
            true => Ok(polygons),
            false => Err(Error::new(
                "the area cannot be shown in the coordinate system of the result",
            )),
        }
    }
}

/// Converts an outline. A straight side can become a curve, which takes more corners.
fn bend(outline: Vec<(f64, f64)>, conversion: &Conversion, exactness: f64) -> Vec<(f64, f64)> {
    let mut plain = outline;
    if plain.len() > 1 && plain.first() == plain.last() {
        plain.pop();
    }
    let mut converted = plain.clone();
    conversion.convert(&mut converted);
    // Each round halves the sides that are still bent.
    for _ in 0..12 {
        if plain.len() > MOST_CORNERS {
            break;
        }
        let next = |index: usize| (index + 1) % plain.len();
        let middle =
            |one: (f64, f64), other: (f64, f64)| ((one.0 + other.0) / 2.0, (one.1 + other.1) / 2.0);
        let middles: Vec<_> = (0..plain.len())
            .map(|index| middle(plain[index], plain[next(index)]))
            .collect();
        let mut exact = middles.clone();
        conversion.convert(&mut exact);
        let is_bent = |index: usize| {
            let straight = middle(converted[index], converted[next(index)]);
            let off = (exact[index].0 - straight.0).hypot(exact[index].1 - straight.1);
            off > exactness
        };
        let bent: Vec<bool> = (0..plain.len()).map(is_bent).collect();
        if !bent.contains(&true) {
            break;
        }
        let with_middles = |corners: &[(f64, f64)], middles: &[(f64, f64)]| {
            let mut all = Vec::with_capacity(corners.len() * 2);
            for (index, &corner) in corners.iter().enumerate() {
                all.push(corner);
                if bent[index] {
                    all.push(middles[index]);
                }
            }
            all
        };
        converted = with_middles(&converted, &exact);
        plain = with_middles(&plain, &middles);
    }
    converted
}

/// Polygons on a grid of pixels.
pub(crate) struct Fill {
    sides: Vec<Side>,
}

/// From its upper to its lower end, in columns and rows.
struct Side {
    polygon: usize,
    from: (f64, f64),
    to: (f64, f64),
}

impl Fill {
    /// `to_pixel` takes a corner to its column and row.
    pub(crate) fn new(polygons: &[Polygon], to_pixel: impl Fn((f64, f64)) -> (f64, f64)) -> Self {
        let mut sides = Vec::new();
        for (polygon, outlines) in polygons.iter().enumerate() {
            for outline in outlines {
                let next = outline.iter().cycle().skip(1);
                for (&one, &other) in outline.iter().zip(next) {
                    let (one, other) = (to_pixel(one), to_pixel(other));
                    let (from, to) = match one.1 <= other.1 {
                        true => (one, other),
                        false => (other, one),
                    };
                    if from.1 < to.1 {
                        sides.push(Side { polygon, from, to });
                    }
                }
            }
        }
        Fill { sides }
    }

    /// Which pixels of the window have their middle in a polygon. Where an outline crosses itself, what lies inside it an
    /// odd number of times counts, as for holes. Polygons that overlap do not take anything from each other.
    pub(crate) fn inside(&self, window: Window) -> Vec<bool> {
        let mut crossings: Vec<Vec<(usize, f64)>> = vec![Vec::new(); window.height];
        let within = |row: f64| {
            let row = (row - 0.5).ceil() - window.y as f64;
            row.clamp(0.0, window.height as f64) as usize
        };
        for side in &self.sides {
            let slope = (side.to.0 - side.from.0) / (side.to.1 - side.from.1);
            let (first, end) = (within(side.from.1), within(side.to.1));
            for (row, crossings) in (first..).zip(&mut crossings[first..end]) {
                let middle = (window.y + row) as f64 + 0.5;
                let x = side.from.0 + (middle - side.from.1) * slope;
                crossings.push((side.polygon, x));
            }
        }
        let mut inside = vec![false; window.width * window.height];
        let column = |x: f64| {
            let column = (x - 0.5).ceil() - window.x as f64;
            column.clamp(0.0, window.width as f64) as usize
        };
        for (crossings, row) in crossings
            .iter_mut()
            .zip(inside.chunks_exact_mut(window.width))
        {
            crossings
                .sort_unstable_by(|one, other| one.0.cmp(&other.0).then(one.1.total_cmp(&other.1)));
            // Every polygon crosses a row an even number of times.
            for pair in crossings.as_chunks::<2>().0 {
                let (from, to) = (column(pair[0].1), column(pair[1].1));
                if from < to {
                    row[from..to].fill(true);
                }
            }
        }
        inside
    }
}

fn load(file: &Path, field: Option<&str>) -> Result<Outlines> {
    engine::start();
    let cannot = |error: std::io::Error| Error::new(error.to_string());
    let about = fs::metadata(file).map_err(cannot)?;
    if !about.is_file() {
        return Err(Error::new("not a file"));
    }
    if about.len() > MOST_BYTES {
        return Err(Error::new("the file is too large"));
    }
    // An absolute path to a file that exists is never taken for anything else by GDAL.
    let path = std::path::absolute(file).map_err(cannot)?;
    engine::forget_error();
    let dataset = Dataset::open_ex(
        &path,
        DatasetOptions {
            open_flags: GdalOpenFlags::GDAL_OF_READONLY | GdalOpenFlags::GDAL_OF_VECTOR,
            allowed_drivers: Some(&["GeoJSON", "ESRI Shapefile"]),
            ..Default::default()
        },
    )
    .map_err(|_| match engine::failure() {
        Some(error) => error,
        None => Error::new("it is neither GeoJSON nor a Shapefile"),
    })?;

    let mut list = Vec::new();
    let mut crs: Option<Crs> = None;
    let mut corners = 0;
    let mut number = 0;
    let mut fields: Vec<String> = Vec::new();
    let mut is_known = field.is_none();
    for mut layer in dataset.layers() {
        let own = layer.spatial_ref().as_ref().map(Crs::of);
        let names: Vec<String> = layer.defn().fields().map(|field| field.name()).collect();
        let column = field.and_then(|field| names.iter().position(|name| name == field));
        is_known |= column.is_some();
        for name in names {
            if !fields.contains(&name) {
                fields.push(name);
            }
        }
        for feature in layer.features() {
            number += 1;
            let Some(geometry) = feature.geometry() else {
                continue;
            };
            let mut polygons = Vec::new();
            collect(geometry, &mut polygons, &mut corners)?;
            if polygons.is_empty() {
                continue;
            }
            let name = match column {
                Some(column) => feature.field_as_string(column)?.unwrap_or_default(),
                None => number.to_string(),
            };
            list.push(Outline { name, polygons });
        }
        if let (Some(one), Some(other)) = (&crs, &own)
            && one != other
        {
            return Err(Error::new("it has more than one coordinate system"));
        }
        crs = crs.or(own);
    }
    if let Some(error) = engine::failure() {
        return Err(error);
    }
    if list.is_empty() {
        return Err(Error::new("it holds no polygons"));
    }
    if let Some(field) = field.filter(|_| !is_known) {
        return Err(Error::new(match fields.is_empty() {
            true => format!("it has no column {field}, and no others"),
            false => format!("it has no column {field}, only {}", fields.join(", ")),
        }));
    }
    if crs.is_none() {
        return Err(Error::new("it does not say which coordinate system it has"));
    }
    Ok(Outlines { list, crs, fields })
}

/// Adds the polygons of a shape, which can be several in one.
fn collect(geometry: &Geometry, polygons: &mut Vec<Polygon>, corners: &mut usize) -> Result<()> {
    let parts = 0..geometry.geometry_count();
    match geometry_type_flatten(geometry.geometry_type()) {
        OGRwkbGeometryType::wkbPolygon => {
            let mut outlines = Polygon::new();
            for part in parts {
                let outline = geometry.get_geometry(part);
                *corners += outline.point_count();
                if *corners > MOST_CORNERS {
                    return Err(Error::new(format!(
                        "its polygons have more than {MOST_CORNERS} corners"
                    )));
                }
                let mut points = Vec::new();
                outline.get_points(&mut points);
                outlines.push(points.into_iter().map(|(x, y, _)| (x, y)).collect());
            }
            if !outlines.is_empty() {
                polygons.push(outlines);
            }
            Ok(())
        }
        OGRwkbGeometryType::wkbMultiPolygon | OGRwkbGeometryType::wkbGeometryCollection => {
            for part in parts {
                collect(&geometry.get_geometry(part), polygons, corners)?;
            }
            Ok(())
        }
        _ => Err(Error::new(
            "it holds points or lines, and only polygons have an inside",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rectangle(west: f64, north: f64, east: f64, south: f64) -> Vec<(f64, f64)> {
        vec![(west, north), (east, north), (east, south), (west, south)]
    }

    fn picture(polygons: &[Polygon], window: Window) -> Vec<String> {
        let inside = Fill::new(polygons, |corner| corner).inside(window);
        let rows = inside.chunks(window.width);
        rows.map(|row| row.iter().map(|&it| if it { '#' } else { '.' }).collect())
            .collect()
    }

    const ALL: Window = Window {
        x: 0,
        y: 0,
        width: 6,
        height: 4,
    };

    #[test]
    fn a_hole_is_left_out_and_an_overlap_is_not() {
        let with_hole = vec![rectangle(0.0, 0.0, 5.0, 4.0), rectangle(1.0, 1.0, 3.0, 3.0)];
        assert_eq!(
            picture(std::slice::from_ref(&with_hole), ALL),
            ["#####.", "#..##.", "#..##.", "#####."]
        );
        let other = vec![rectangle(2.0, 2.0, 6.0, 3.0)];
        assert_eq!(
            picture(&[with_hole, other], ALL),
            ["#####.", "#..##.", "#.####", "#####."]
        );
    }

    #[test]
    fn a_pixel_counts_when_its_middle_is_inside() {
        let edge = vec![rectangle(0.6, 0.4, 2.6, 1.6)];
        assert_eq!(
            picture(&[edge], ALL),
            [".##...", ".##...", "......", "......"]
        );
        let crossed = vec![vec![(0.0, 0.0), (6.0, 0.0), (0.0, 4.0), (6.0, 4.0)]];
        assert_eq!(
            picture(&[crossed], ALL),
            [".####.", "..##..", "..##..", ".####."]
        );
    }

    #[test]
    fn a_part_of_the_grid_shows_the_same_pixels() {
        let polygon = vec![vec![(0.2, 0.1), (5.7, 1.3), (3.1, 3.9)]];
        let whole = picture(std::slice::from_ref(&polygon), ALL);
        let part = Window {
            x: 2,
            y: 1,
            width: 3,
            height: 2,
        };
        let expected: Vec<_> = whole[1..3].iter().map(|row| row[2..5].to_owned()).collect();
        assert_eq!(picture(&[polygon], part), expected);
    }

    #[test]
    fn a_straight_side_gets_corners_where_it_becomes_a_curve() {
        let cut = Cut {
            shape: Shape::Area(Area {
                west: 0.0,
                south: 40.0,
                east: 6.0,
                north: 45.0,
            }),
            crs: Some(Crs::from_epsg(4326).unwrap()),
        };
        let utm = Crs::from_epsg(32631).unwrap();
        let outlines = cut.outlines(Some(&utm), 1.0).unwrap();
        let corners = &outlines[0][0];
        assert!(corners.len() > 20, "{}", corners.len());
        // In the middle of the zone the 45th parallel lies further south than between its ends.
        let on_top =
            (corners.iter()).find(|corner| corner.1 > 4.9e6 && (corner.0 - 5e5).abs() < 1.0);
        let north = on_top.expect("the middle of the side is a corner").1;
        assert!((north - 4_982_950.4).abs() < 0.1, "{north}");
        assert_eq!(cut.outlines(None, 1.0).unwrap()[0][0].len(), 4);
    }
}
