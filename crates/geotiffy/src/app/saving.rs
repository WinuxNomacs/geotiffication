//! Saving what the map shows as a picture.

use std::path::{Path, PathBuf};

use geotiffy_core::{
    Area, Crs, Drawn, LineFile, PROJECT_ENDING, PlacedRaster, STYLE_SUFFIX, Style, draw_map,
};

use super::files::{InUse, LayerFile};
use super::view::View;

/// What to draw: the map as it was when the user asked.
pub struct Order {
    /// From the bottom up.
    pub layers: Vec<Part>,
    pub map: Option<Crs>,
    pub area: Area,
    pub width: usize,
    pub height: usize,
}

pub struct Part {
    pub file: LayerFile,
    pub style: Style,
    pub opacity: f32,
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

/// Draws the map again from the files and saves it. Returns what to tell the user.
pub fn save(order: &Order, file: &Path, overwrite: bool) -> Result<String, String> {
    let rasters = order
        .layers
        .iter()
        .map(|part| {
            let (in_use, raster) = part.file.open()?;
            let raster = PlacedRaster::new(raster, order.map.as_ref());
            Ok((raster.map_err(|error| error.to_string())?, in_use))
        })
        .collect::<Result<Vec<(PlacedRaster, InUse)>, String>>()?;
    let layers: Vec<Drawn> = order
        .layers
        .iter()
        .zip(&rasters)
        .map(|(part, (raster, _))| Drawn::Raster {
            raster,
            style: &part.style,
            opacity: part.opacity,
        })
        .collect();
    let drawing = draw_map(&layers, order.area, order.width, order.height)
        .map_err(|error| error.to_string())?;
    let sources: Vec<&Path> = order.layers.iter().map(|part| part.file.path()).collect();
    drawing
        .picture
        .save_png(file, &sources, overwrite)
        .map_err(|error| error.to_string())?;
    let rough = match drawing.is_rough {
        true => " It is rough, since a layer has no overviews yet.",
        false => "",
    };
    Ok(format!(
        "Saved {}, {} x {} pixels.{rough}",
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
