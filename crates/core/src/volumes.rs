//! How much lies above a base and how much is missing below it, as for stockpiles and pits.

use crate::cut::Outlines;
use crate::error::{Error, Result};
use crate::job::OnProgress;
use crate::raster::Raster;
use crate::relief::metres_of;
use crate::table::{Cell, Table};
use crate::within::{RimPixel, Within};

/// The least spread of the places along an outline to the side where they spread least, in squared pixels. Below it they lie
/// in a line, and no plane follows from them.
const LEAST_SPREAD: f64 = 0.1;

/// What a surface is compared with. All heights are what the values of the bands stand for.
pub enum Base<'a> {
    /// The same height everywhere, in the unit of the surface.
    Level(f64),
    /// From the heights of the surface along the outer edge of each outline.
    Rim(Rim),
    /// A band of another raster, counted from 1. It is brought onto the pixels of the surface.
    Raster { raster: &'a Raster, band: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rim {
    /// The tilted plane that comes closest to them.
    Plane,
    Lowest,
    Mean,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Volumes {
    /// One for each outline, or one for everything.
    pub volumes: Vec<Volume>,
    /// Whether they are in cubic metres, and areas in square metres. If not, a height counts as it is, and areas are in
    /// square units of the raster.
    pub in_metres: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Volume {
    /// That of the outline. `None` for everything.
    pub name: Option<String>,
    /// What lies between the base and the surface where that is higher.
    pub above: f64,
    /// The same where it is lower. Not negative.
    pub below: f64,
    /// Where both have data.
    pub area: f64,
    /// Where one of them has none, also beside the raster.
    pub area_without_data: f64,
    /// The lowest and the highest place of the base, in the unit of the surface. `None` without any data.
    pub base: Option<(f64, f64)>,
    /// How much of the outer edge the base could be found from, from 0 to 1.
    pub rim_with_data: Option<f64>,
}

impl Volume {
    pub fn net(&self) -> f64 {
        self.above - self.below
    }
}

/// A height that changes evenly: at a place, to the right and downwards.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Plane {
    column: f64,
    row: f64,
    height: f64,
    right: f64,
    down: f64,
}

impl Plane {
    fn level(height: f64) -> Self {
        Plane {
            column: 0.0,
            row: 0.0,
            height,
            right: 0.0,
            down: 0.0,
        }
    }

    fn at(&self, column: usize, row: usize) -> f64 {
        self.height
            + (column as f64 - self.column) * self.right
            + (row as f64 - self.row) * self.down
    }
}

impl Raster {
    /// What lies above and below a base in each outline, or everywhere without any. `band` is that of the surface, counted
    /// from 1.
    pub fn volumes(
        &self,
        band: usize,
        outlines: Option<&Outlines>,
        base: &Base,
        on_progress: OnProgress,
    ) -> Result<Volumes> {
        let about = self.number_band(band)?;
        let mut bands = vec![(self, band)];
        if let &Base::Raster { raster, band } = base {
            raster.number_band(band)?;
            bands.push((raster, band));
        }
        let within = Within::new(&bands, false, outlines)?;
        let own = match within.in_metres() {
            true => metres_of(about.unit.as_deref())?,
            false => 1.0,
        };
        let mut begun = 0.0;
        let mut rims = vec![None; within.count()];
        let planes: Vec<Plane> = match *base {
            Base::Level(level) if !level.is_finite() => {
                return Err(Error::new("the level must be a number"));
            }
            Base::Level(level) => vec![Plane::level(level); within.count()],
            Base::Raster { .. } => Vec::new(),
            Base::Rim(rim) => {
                let Some(outlines) = outlines else {
                    return Err(Error::new(
                        "a base from the heights along an outline takes an outline",
                    ));
                };
                // Reading for the first of two times.
                begun = 0.5;
                let (pixels, beside) = within.rims(&mut |done| on_progress(done * begun))?;
                let mut of_zone: Vec<Vec<RimPixel>> = vec![Vec::new(); within.count()];
                for pixel in pixels {
                    of_zone[pixel.zone].push(pixel);
                }
                let mut planes = Vec::with_capacity(of_zone.len());
                for (index, mut pixels) in of_zone.into_iter().enumerate() {
                    let whole: f64 = pixels.iter().map(|it| it.length).sum::<f64>() + beside[index];
                    pixels.retain(|pixel| !pixel.height.is_nan());
                    let known: f64 = pixels.iter().map(|it| it.length).sum();
                    rims[index] = Some(if whole > 0.0 { known / whole } else { 0.0 });
                    planes.push(found_along(&pixels, rim).map_err(
                        |error| match outlines.list.len() {
                            1 => error,
                            _ => error.context(&outlines.list[index].name),
                        },
                    )?);
                }
                planes
            }
        };
        let (other, share) = match *base {
            Base::Raster { raster, band } => {
                let others = &raster.info().bands[band - 1].unit;
                let ratio = match *others == about.unit {
                    true => 1.0,
                    false => {
                        let length = metres_of(others.as_deref())
                            .map_err(|error| error.context(raster.info().path.display()))?;
                        length / metres_of(about.unit.as_deref())?
                    }
                };
                (ratio, 1.0)
            }
            _ => (1.0, 1.0 - begun),
        };

        let mut volumes: Vec<Volume> = (0..within.count())
            .map(|index| Volume {
                name: outlines.map(|outlines| outlines.list[index].name.clone()),
                above: 0.0,
                below: 0.0,
                area: 0.0,
                area_without_data: 0.0,
                base: None,
                rim_with_data: rims[index],
            })
            .collect();
        within.each_row(&mut |done| on_progress(begun + done * share), &mut |row| {
            let volume = &mut volumes[row.zone];
            for (index, _) in row.inside.iter().enumerate().filter(|(_, inside)| **inside) {
                let area = row.areas[index];
                let base = match row.bands {
                    [_, others] => others[index] * other,
                    _ => planes[row.zone].at(row.column + index, row.row),
                };
                let height = row.bands[0][index] - base;
                if height.is_nan() {
                    volume.area_without_data += area;
                    continue;
                }
                volume.area += area;
                match height > 0.0 {
                    true => volume.above += height * area,
                    false => volume.below -= height * area,
                }
                let (low, high) = volume.base.unwrap_or((base, base));
                volume.base = Some((low.min(base), high.max(base)));
            }
            Ok(())
        })?;
        for (index, volume) in volumes.iter_mut().enumerate() {
            volume.above *= own;
            volume.below *= own;
            volume.area_without_data += within.beside(index);
        }
        Ok(Volumes {
            volumes,
            in_metres: within.in_metres(),
        })
    }
}

/// The base that follows from the heights along an outline.
fn found_along(pixels: &[RimPixel], rim: Rim) -> Result<Plane> {
    if pixels.is_empty() {
        return Err(Error::new("there are no heights along the outline"));
    }
    if rim == Rim::Lowest {
        let heights = pixels.iter().map(|pixel| pixel.height);
        return Ok(Plane::level(heights.fold(f64::INFINITY, f64::min)));
    }
    let whole: f64 = pixels.iter().map(|pixel| pixel.length).sum();
    let mean = |pick: &dyn Fn(&RimPixel) -> f64| {
        let parts = pixels.iter().map(|pixel| pick(pixel) * pixel.length);
        parts.sum::<f64>() / whole
    };
    let height = mean(&|pixel| pixel.height);
    if rim == Rim::Mean {
        return Ok(Plane::level(height));
    }
    let (column, row) = (
        mean(&|pixel| pixel.column as f64),
        mean(&|pixel| pixel.row as f64),
    );
    let x = |pixel: &RimPixel| pixel.column as f64 - column;
    let y = |pixel: &RimPixel| pixel.row as f64 - row;
    let z = |pixel: &RimPixel| pixel.height - height;
    let (xx, xy, yy) = (
        mean(&|it| x(it) * x(it)),
        mean(&|it| x(it) * y(it)),
        mean(&|it| y(it) * y(it)),
    );
    let least = (xx + yy) / 2.0 - ((xx - yy) / 2.0).hypot(xy);
    if least < LEAST_SPREAD {
        return Err(Error::new(
            "the places with heights along the outline lie in a line, so no plane follows from them",
        ));
    }
    let (xz, yz) = (mean(&|it| x(it) * z(it)), mean(&|it| y(it) * z(it)));
    let size = xx * yy - xy * xy;
    Ok(Plane {
        column,
        row,
        height,
        right: (xz * yy - yz * xy) / size,
        down: (yz * xx - xz * xy) / size,
    })
}

impl Volumes {
    pub fn table(&self) -> Table {
        let titles = [
            "outline",
            "above",
            "below",
            "net",
            "area",
            "area_without_data",
            "base_lowest",
            "base_highest",
        ];
        let rows = self.volumes.iter().map(|volume| {
            vec![
                match &volume.name {
                    Some(name) => Cell::Text(name.clone()),
                    None => Cell::Nothing,
                },
                Cell::Number(volume.above),
                Cell::Number(volume.below),
                Cell::Number(volume.net()),
                Cell::Number(volume.area),
                Cell::Number(volume.area_without_data),
                volume.base.map(|base| base.0).into(),
                volume.base.map(|base| base.1).into(),
            ]
        });
        Table::new(titles.map(str::to_owned).to_vec(), rows.collect())
    }
}
