//! Saving what the map shows as a picture.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use geotiffy_core::{
    Area, Basemap, Crs, Drawn, LineFile, PROJECT_ENDING, Picture, PlacedFeatures, PlacedRaster,
    STYLE_SUFFIX, Service, Style, Tiles, VectorStyle, draw_map,
};

use super::downloads::SharedWeb;
use super::files::{InUse, LayerFile};
use super::view::View;

/// What to draw: the map as it was when the user asked.
pub struct Order {
    /// From the bottom up.
    pub layers: Vec<Part>,
    pub web: SharedWeb,
    pub map: Option<Crs>,
    pub area: Area,
    pub width: usize,
    pub height: usize,
    /// An upright or level line between two layers that are compared, as its ends on the map.
    pub line: Option<[(f64, f64); 2]>,
    /// Pixels per point, for the width of the line.
    pub scale: f32,
}

pub struct Part {
    pub content: Content,
    pub opacity: f32,
    /// What is seen of it, when that is not all.
    pub within: Option<Area>,
}

pub enum Content {
    Raster(LayerFile, Box<Style>),
    /// With the level of the tiles that the window shows.
    Basemap(Service, u8),
    /// Features as the window has placed them on the map.
    Vector(Arc<PlacedFeatures>, VectorStyle),
}

/// A layer that is ready to be drawn.
enum Ready<'a> {
    Raster {
        raster: Box<PlacedRaster>,
        style: &'a Style,
        _in_use: InUse,
    },
    Basemap(Basemap, u8, Tiles),
    Vector(&'a PlacedFeatures, &'a VectorStyle),
}

/// The size of a picture with the pixels of the screen, and the part of the map in it. `size` is in points.
pub fn frame(view: View, size: eframe::egui::Vec2, pixels_per_point: f32) -> (Area, usize, usize) {
    let pixels = |points: f32| (points * pixels_per_point).round().max(1.0) as usize;
    let (width, height) = (pixels(size.x), pixels(size.y));
    let pixel = view.scale / f64::from(pixels_per_point);
    let (x, y) = view.centre;
    let (across, down) = (width as f64 * pixel / 2.0, height as f64 * pixel / 2.0);
    let area = Area {
        west: x - across,
        south: y - down,
        east: x + across,
        north: y + down,
    };
    (area, width, height)
}

/// The name to save under, and whether it may replace a file. The dialog has asked about the name the user chose, but not
/// about one that only came about by adding `.png`.
pub fn png_name(chosen: PathBuf) -> (PathBuf, bool) {
    with_ending(chosen, &["png"], ".png")
}

/// The same for a GeoTIFF file.
pub fn tif_name(chosen: PathBuf) -> (PathBuf, bool) {
    with_ending(chosen, &["tif", "tiff"], ".tif")
}

/// The same for a file with lines. One of another kind than `kind` is made when its ending says so.
pub fn lines_name(chosen: PathBuf, kind: LineFile) -> (PathBuf, bool) {
    let known: Vec<&str> = (LineFile::ALL.iter())
        .flat_map(|it| it.endings())
        .copied()
        .collect();
    with_ending(chosen, &known, &format!(".{}", kind.endings()[0]))
}

/// The same for a table.
pub fn csv_name(chosen: PathBuf) -> (PathBuf, bool) {
    with_ending(chosen, &["csv"], ".csv")
}

/// A name for a file, without the characters that Windows does not allow in one.
pub fn possible_name(name: &str) -> String {
    let is_possible = |it: char| !it.is_control() && !r#"<>:"/\|?*"#.contains(it);
    name.chars()
        .map(|it| if is_possible(it) { it } else { '-' })
        .collect()
}

/// The same for a project.
pub fn project_name(chosen: PathBuf) -> (PathBuf, bool) {
    with_ending(chosen, &[PROJECT_ENDING], &format!(".{PROJECT_ENDING}"))
}

/// The same for a style.
pub fn style_name(chosen: PathBuf) -> (PathBuf, bool) {
    with_ending(chosen, &["json"], STYLE_SUFFIX)
}

fn with_ending(chosen: PathBuf, extensions: &[&str], ending: &str) -> (PathBuf, bool) {
    let has_it = chosen.extension().is_some_and(|found| {
        let mut known = extensions.iter();
        known.any(|known| found.eq_ignore_ascii_case(known))
    });
    if has_it {
        return (chosen, true);
    }
    let mut name = chosen.into_os_string();
    name.push(ending);
    (name.into(), false)
}

/// Draws an upright or level line as the window does: white, with a dark rim. `scale` is how many pixels a point has.
fn draw_line(picture: &mut Picture, area: &Area, line: [(f64, f64); 2], scale: f32) {
    let (width, height) = (picture.width, picture.height);
    let [(column, row), (_, last_row)] = line.map(|(x, y)| {
        let column = (x - area.west) / area.width() * width as f64;
        let row = (area.north - y) / area.height() * height as f64;
        (column.round() as i64, row.round() as i64)
    });
    let is_level = row == last_row;
    let (place, across, along) = match is_level {
        true => (row, height, width),
        false => (column, width, height),
    };
    let white = (scale.round() as i64).max(1);
    let rim = ((2.0 * scale).round() as i64).max(white + 1);
    for beside in -rim..rim {
        let is_white = (-white..white).contains(&beside);
        let grey = if is_white { 255 } else { 0 };
        let at = usize::try_from(place + beside).ok();
        let Some(at) = at.filter(|at| *at < across) else {
            continue;
        };
        for step in 0..along {
            let (column, row) = if is_level { (step, at) } else { (at, step) };
            let start = (row * width + column) * 4;
            picture.rgba[start..start + 4].copy_from_slice(&[grey, grey, grey, 255]);
        }
    }
}

/// Draws the map again from the files and saves it. Returns what to tell the user.
pub fn save(order: &Order, file: &Path, overwrite: bool) -> Result<String, String> {
    let mut credits: Vec<String> = Vec::new();
    let mut missing = String::new();
    let mut ready = Vec::new();
    let mut withins = Vec::new();
    for part in &order.layers {
        let placed = match &part.content {
            Content::Raster(file, style) => {
                let (in_use, raster) = file.open()?;
                let raster = PlacedRaster::new(raster, order.map.as_ref());
                let raster = raster.map_err(|error| error.to_string())?;
                Ready::Raster {
                    raster: Box::new(raster),
                    style,
                    _in_use: in_use,
                }
            }
            Content::Basemap(service, level) => {
                let Some(map) = &order.map else {
                    continue;
                };
                let basemap = Basemap::new(service.clone(), map);
                let basemap = basemap.map_err(|error| error.to_string())?;
                let needed = basemap.needed(order.area, order.width, order.height, *level);
                let found =
                    (order.web.get()).tiles(service, &needed, &mut |_| ControlFlow::Continue(()));
                let (tiles, errors) = found.map_err(|error| error.to_string())?;
                if let Some(first) = errors.first() {
                    let (lost, all, name) = (errors.len(), needed.len(), &service.name);
                    missing +=
                        &format!(" {lost} of the {all} tiles of {name} are missing: {first}.");
                }
                let is_new = !service.credit.is_empty() && !credits.contains(&service.credit);
                if is_new && !tiles.is_empty() {
                    credits.push(service.credit.clone());
                }
                Ready::Basemap(basemap, *level, tiles)
            }
            Content::Vector(features, style) => Ready::Vector(features, style),
        };
        ready.push((placed, part.opacity));
        withins.push(part.within);
    }
    let whole: Vec<Drawn> = (ready.iter())
        .map(|(placed, opacity)| match placed {
            Ready::Raster { raster, style, .. } => Drawn::Raster {
                raster,
                style,
                opacity: *opacity,
            },
            Ready::Basemap(basemap, level, tiles) => Drawn::Basemap {
                basemap,
                level: *level,
                tiles,
                opacity: *opacity,
            },
            Ready::Vector(features, style) => Drawn::Vector {
                features,
                style,
                opacity: *opacity,
            },
        })
        .collect();
    let layers: Vec<Drawn> = (whole.iter().zip(withins))
        .map(|(of, within)| within.map_or(*of, |within| Drawn::Part { of, within }))
        .collect();
    let mut drawing = draw_map(&layers, order.area, order.width, order.height)
        .map_err(|error| error.to_string())?;
    if let Some(line) = order.line {
        draw_line(&mut drawing.picture, &order.area, line, order.scale);
    }
    let files = order.layers.iter().filter_map(|part| match &part.content {
        Content::Raster(file, _) => Some(file.path()),
        Content::Vector(features, _) => Some(features.features().info().path.as_path()),
        Content::Basemap(..) => None,
    });
    let sources: Vec<&Path> = files.collect();
    drawing
        .picture
        .save_png_credited(file, &sources, overwrite, &credits)
        .map_err(|error| error.to_string())?;
    let rough = match drawing.is_rough {
        true => " It is rough, since a layer has no overviews yet.",
        false => "",
    };
    let credit = match credits.is_empty() {
        true => String::new(),
        false => format!(
            " It shows map tiles: credit \"{}\" wherever it is shown.",
            credits.join("; ")
        ),
    };
    Ok(format!(
        "Saved {}, {} x {} pixels.{rough}{missing}{credit}",
        file.display(),
        order.width,
        order.height
    ))
}

#[cfg(test)]
mod tests {
    use eframe::egui::vec2;

    use super::*;

    #[test]
    fn only_a_name_that_the_dialog_asked_about_may_replace_a_file() {
        let name = |chosen: &str| {
            let (file, overwrite) = png_name(chosen.into());
            (file.to_str().unwrap().to_owned(), overwrite)
        };
        assert_eq!(name("a/map.png"), ("a/map.png".into(), true));
        assert_eq!(name("a/map.PNG"), ("a/map.PNG".into(), true));
        assert_eq!(name("a/map"), ("a/map.png".into(), false));
        assert_eq!(name("a/map.tif"), ("a/map.tif.png".into(), false));
        let (file, overwrite) = style_name("a/hills".into());
        assert_eq!((file, overwrite), ("a/hills.style.json".into(), false));
        assert!(style_name("a/hills.style.json".into()).1);
        assert_eq!(
            tif_name("a/hills.v2".into()),
            ("a/hills.v2.tif".into(), false)
        );
        assert!(tif_name("a/hills.TIFF".into()).1);
        assert_eq!(
            lines_name("a/hills.v2".into(), LineFile::Dxf),
            ("a/hills.v2.dxf".into(), false)
        );
        assert!(lines_name("a/hills.SHP".into(), LineFile::Dxf).1);
        assert_eq!(possible_name("a/b: 1\n.csv"), "a-b- 1-.csv");
    }

    #[test]
    fn a_pixel_of_the_picture_is_one_of_the_screen() {
        let view = View {
            centre: (1000.0, 2000.0),
            scale: 1.5,
        };
        let (area, width, height) = frame(view, vec2(700.3, 400.0), 1.5);
        assert_eq!((width, height), (1050, 600));
        assert!((area.width() / width as f64 - 1.0).abs() < 1e-12);
        assert_eq!(area.centre(), view.centre);
    }
}
