//! Files that lie on the grid of a result: one over the other, or side by side as bands.

use gdal::Dataset;

use crate::compute::read_bands;
use crate::convert::{Resampling, choose_resampling, pixel_size};
use crate::crs::{Conversion, Crs};
use crate::error::{Error, Result};
use crate::numbers::Numbers;
use crate::placed::{Affine, Area};
use crate::raster::{BandInfo, Raster, Window};
use crate::translate::{pick, warp};

/// Pixels that lie this close to those of the result, in parts of one, are taken as they are.
const ALIGNED: f64 = 0.01;

/// How several files become one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Joining {
    /// Each lies over those before it, and shows them where it holds no data.
    OnTop,
    /// Their bands follow each other.
    AsBands,
}

/// The pixels of a result, whose sides point north and east.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Grid {
    pub(crate) transform: [f64; 6],
    pub(crate) size: (usize, usize),
}

/// One file as it lies on the grid of the result.
pub(crate) struct Sheet<'a> {
    pub(crate) source: &'a Raster,
    /// Its bands that are used, without the one that holds the opacity.
    pub(crate) colours: Vec<usize>,
    /// Which of the colours of the result each of them becomes, counted from 0.
    pub(crate) slots: Vec<usize>,
    /// The band that says how opaque pixels are.
    pub(crate) opacity: Option<usize>,
    /// Between two of its values lies no meaning.
    pub(crate) has_classes: bool,
    /// The file on the new grid. `None` when the pixels of the file are those of the grid.
    pub(crate) warped: Option<Warped>,
    /// The pixels of the grid that it covers.
    pub(crate) place: Window,
}

impl<'a> Sheet<'a> {
    /// One whose pixels are those of the grid.
    pub(crate) fn new(
        source: &'a Raster,
        colours: Vec<usize>,
        slots: Vec<usize>,
        opacity: Option<usize>,
    ) -> Self {
        Sheet {
            source,
            colours,
            slots,
            opacity,
            has_classes: false,
            warped: None,
            place: Window {
                x: 0,
                y: 0,
                width: source.info().width,
                height: source.info().height,
            },
        }
    }

    pub(crate) fn has_fractions(&self) -> bool {
        self.bands()
            .any(|band| !Numbers::named(&band.data_type).is_some_and(Numbers::is_whole))
    }

    /// `crs` is that of the grid, if it differs from that of the file.
    pub(crate) fn warping<'b>(&'b self, crs: Option<&'b Crs>) -> Warping<'b> {
        Warping {
            source: self.source,
            colours: &self.colours,
            opacity: self.opacity,
            crs,
            has_fractions: self.has_fractions(),
        }
    }

    /// Reads the pixels in a window of the grid that lies inside `place`: one colour after the other, in which a pixel without
    /// data is not a number. After them comes the opacity, if a band holds it.
    pub(crate) fn read(&self, window: Window, values: &mut Vec<f64>) -> Result<()> {
        let window = Window {
            x: window.x - self.place.x,
            y: window.y - self.place.y,
            ..window
        };
        let count = window.width * window.height;
        let (dataset, bands): (_, Vec<usize>) = match &self.warped {
            // All at once, which is when GDAL uses several processors.
            Some(Warped { new, .. }) => (new, (1..=new.raster_count()).collect()),
            None => {
                let bands = self.colours.iter().chain(&self.opacity);
                (self.source.dataset(), bands.copied().collect())
            }
        };
        read_bands(dataset, &bands, window, values)?;

        let (colours, opacity) = values.split_at_mut(self.colours.len() * count);
        let mut hidden = vec![false; count];
        for (hidden, &opacity) in hidden.iter_mut().zip(opacity.iter()) {
            *hidden = opacity == 0.0;
        }
        if self.warped.is_none() && self.source.info().has_mask {
            let band = self.source.band(1)?;
            let mask = band.open_mask_band()?;
            let size = (window.width, window.height);
            let corner = (window.x as isize, window.y as isize);
            let mask = mask.read_as::<u8>(corner, size, size, None)?;
            for (hidden, &mask) in hidden.iter_mut().zip(mask.data()) {
                *hidden |= mask == 0;
            }
        }
        for (band, values) in self.bands().zip(colours.chunks_exact_mut(count)) {
            for (value, &hidden) in values.iter_mut().zip(&hidden) {
                if hidden || band.is_missing(*value) {
                    *value = f64::NAN;
                }
            }
        }
        Ok(())
    }

    /// What its file says about its colours.
    pub(crate) fn bands(&self) -> impl Iterator<Item = &BandInfo> {
        let bands = &self.source.info().bands;
        self.colours.iter().map(move |&number| &bands[number - 1])
    }
}

/// Puts the files on one grid. It has the pixels of the file with the finest ones, or those with sides of the length
/// `side`, or with `keeps_first` those of the first file. Returns that grid, and how the pixels are found that do not lie on those of their file.
pub(crate) fn arrange(
    sheets: &mut [Sheet],
    joining: Option<Joining>,
    crs: Option<&Crs>,
    side: Option<f64>,
    resampling: Option<Resampling>,
    keeps_first: bool,
) -> Result<(Grid, Option<Resampling>)> {
    // Without a position, files of the same size can only lie on each other.
    let is_placed = sheets
        .iter()
        .any(|sheet| sheet.source.transform().is_some());
    if !is_placed && joining != Some(Joining::AsBands) {
        return Err(Error::new("the files do not say where they lie"));
    }
    let owns = (sheets.iter())
        .map(|sheet| {
            own_grid(sheet, crs, is_placed)
                .map_err(|error| error.context(sheet.source.info().path.display()))
        })
        .collect::<Result<Vec<_>>>()?;
    let grids: Vec<Grid> = owns.iter().map(|own| own.grid).collect();
    if !is_placed && grids.iter().any(|grid| grid.size != grids[0].size) {
        return Err(Error::new(
            "the files do not say where they lie, so they must all have the same size",
        ));
    }

    let area = |grid: &Grid| {
        let (width, height) = pixel_size(grid.transform);
        width * height
    };
    // The first of those that are as good as the same. Those of another coordinate system only become about as large as they
    // were.
    let reference = owns[1..].iter().fold(grids[0], |finest, own| {
        let same = if own.is_exact { 0.999 } else { 0.9 };
        if !keeps_first && area(&own.grid) < area(&finest) * same {
            own.grid
        } else {
            finest
        }
    });
    let all = Grid::around(&grids, reference, side)?;
    let mut chosen = None;
    for (sheet, own) in sheets.iter_mut().zip(owns) {
        let (place, is_same) = all.place_of(&own.grid);
        if !(is_same && own.is_exact) {
            let growth = (area(&all) / area(&own.grid)).sqrt();
            let band = sheet.bands().next().expect("a sheet has a band");
            let method = choose_resampling(resampling, sheet.has_classes, band, || Ok(growth))?;
            let warped = sheet
                .warping(own.crs)
                .run(method, Target::Grid(all.part(place)))
                .map_err(|error| error.context(sheet.source.info().path.display()))?;
            sheet.warped = Some(warped);
            chosen.get_or_insert(method);
        }
        sheet.place = place;
    }
    Ok((all, chosen))
}

/// Where a file lies by itself, in the coordinate system of the result.
struct Own<'a> {
    /// With pixels of about the size they have now.
    grid: Grid,
    /// That of the result, if the file has another.
    crs: Option<&'a Crs>,
    /// Whether these are the pixels of the file.
    is_exact: bool,
}

fn own_grid<'a>(sheet: &Sheet, crs: Option<&'a Crs>, is_placed: bool) -> Result<Own<'a>> {
    let info = sheet.source.info();
    let other_crs = match (&info.crs, crs) {
        (Some(own), Some(wanted)) => Conversion::between(own, wanted)?.map(|_| wanted),
        (None, None) => None,
        (None, Some(_)) => {
            return Err(Error::new(
                "it has no coordinate system, unlike the first file",
            ));
        }
        (Some(_), None) => {
            return Err(Error::new(
                "it has a coordinate system, unlike the first file",
            ));
        }
    };
    let transform = match sheet.source.transform() {
        Some(transform) => transform,
        None if is_placed => return Err(Error::new("it does not say where it lies")),
        None => Affine::UNPLACED.0,
    };
    let is_upright =
        transform[1] > 0.0 && transform[2] == 0.0 && transform[4] == 0.0 && transform[5] < 0.0;
    let is_exact = other_crs.is_none() && is_upright;
    let grid = match is_exact {
        true => Grid {
            transform,
            size: (info.width, info.height),
        },
        false => sheet.warping(other_crs).natural()?,
    };
    Ok(Own {
        grid,
        crs: other_crs,
        is_exact,
    })
}

/// How the pixels of a file get onto another grid.
pub(crate) struct Warping<'a> {
    pub(crate) source: &'a Raster,
    pub(crate) colours: &'a [usize],
    pub(crate) opacity: Option<usize>,
    /// `None` when it stays the same.
    pub(crate) crs: Option<&'a Crs>,
    pub(crate) has_fractions: bool,
}

/// The grid to warp to.
/// A file on a new grid, with the raster it reads from.
pub(crate) struct Warped {
    /// Its colours, then a band that is 0 where a pixel is hidden, if there is one.
    pub(crate) new: Dataset,
    /// What `new` reads. Fields are dropped in the order they are declared, so it is closed after `new`, which uses it
    /// while it closes. The other way round, closing `new` reads freed memory: on macOS that crashed.
    _source: Dataset,
}

impl Warped {
    /// The grid that `new` has.
    pub(crate) fn new_grid(&self) -> Result<Grid> {
        Ok(Grid {
            transform: self.new.geo_transform()?,
            size: self.new.raster_size(),
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Target {
    /// Where the file lies, with pixels of about the same size.
    Natural,
    /// Where the file lies, with pixels that have sides of this length.
    Sized(f64),
    /// Exactly these pixels.
    Grid(Grid),
}

impl Warping<'_> {
    /// The source on the new grid.
    pub(crate) fn run(&self, method: Resampling, target: Target) -> Result<Warped> {
        let info = self.source.info();
        // What hides pixels comes last, where GDAL looks for it. It would pass over a mask beside a nodata value, but not
        // over a band of opacity.
        if self.opacity.is_some() && info.has_mask {
            return Err(Error::new(
                "it has both a mask and an opacity band, which only a copy with the same pixels keeps",
            ));
        }
        let mut arguments = vec!["-mask".to_owned(), "none".to_owned()];
        for band in self.colours.iter().chain(&self.opacity) {
            arguments.extend(["-b".to_owned(), band.to_string()]);
        }
        if info.has_mask {
            arguments.extend(["-b", "mask"].map(String::from));
            let last = self.colours.len() + 1;
            arguments.extend([format!("-colorinterp_{last}"), "alpha".to_owned()]);
        }
        if info.placement.is_none() {
            arguments.push("-a_gt".into());
            arguments.extend(Affine::UNPLACED.0.map(|number| number.to_string()));
        }
        let chosen = pick(self.source.dataset(), &arguments)?;

        let mut arguments = vec!["-r".to_owned(), method.name().to_owned()];
        // From the pixels themselves, since overviews can be made in any way.
        arguments.extend(["-ovr", "NONE", "-wo", "NUM_THREADS=ALL_CPUS"].map(String::from));
        if let Some(crs) = self.crs {
            arguments.extend(["-t_srs".to_owned(), crs.definition()?.to_owned()]);
        }
        match target {
            Target::Natural => {}
            Target::Sized(side) => {
                arguments.extend(["-tr".to_owned(), side.to_string(), side.to_string()]);
            }
            Target::Grid(grid) => {
                let area = grid.area();
                arguments.push("-te".into());
                arguments.extend(
                    [area.west, area.south, area.east, area.north].map(|it| it.to_string()),
                );
                arguments.push("-ts".into());
                arguments.extend([grid.size.0, grid.size.1].map(|it| it.to_string()));
            }
        }
        // What says which pixels of the new grid hold data.
        let has_nodata = info.bands[self.colours[0] - 1].nodata.is_some();
        let hides = self.opacity.is_some() || info.has_mask;
        if hides {
            arguments.push("-srcalpha".into());
        }
        if hides || !has_nodata && !self.has_fractions {
            arguments.push("-dstalpha".into());
        } else if !has_nodata {
            arguments.extend(["-srcnodata", "nan", "-dstnodata", "nan"].map(String::from));
        }
        let new = warp(&chosen, &arguments)?;
        Ok(Warped {
            new,
            _source: chosen,
        })
    }

    /// The grid that GDAL chooses, with pixels of about the size they have now.
    pub(crate) fn natural(&self) -> Result<Grid> {
        self.run(Resampling::Nearest, Target::Natural)?.new_grid()
    }

    /// How many times as large as before the sides of pixels become.
    pub(crate) fn growth(&self, side: Option<f64>) -> Result<f64> {
        let Some(side) = side else {
            return Ok(1.0);
        };
        // In the units of the result, GDAL's own choice is the size that pixels have now.
        let transform = match self.crs {
            Some(_) => self.natural()?.transform,
            None => (self.source.dataset().geo_transform()).unwrap_or(Affine::UNPLACED.0),
        };
        let (width, height) = pixel_size(transform);
        Ok(side / width.min(height))
    }
}

impl Grid {
    pub(crate) fn whole(&self) -> Window {
        Window {
            x: 0,
            y: 0,
            width: self.size.0,
            height: self.size.1,
        }
    }

    pub(crate) fn area(&self) -> Area {
        let (west, north) = Affine(self.transform).apply((0.0, 0.0));
        let (width, height) = self.size;
        let (east, south) = Affine(self.transform).apply((width as f64, height as f64));
        Area {
            west,
            south,
            east,
            north,
        }
    }

    /// The smallest grid that covers all of them, with the pixels of `reference` or others with sides of this length.
    pub(crate) fn around(grids: &[Grid], reference: Grid, side: Option<f64>) -> Result<Grid> {
        let Area { west, north, .. } = reference.area();
        let (width, height) = match side {
            Some(side) => (side, side),
            None => pixel_size(reference.transform),
        };
        let start = Affine([west, width, 0.0, north, 0.0, -height]);
        let to_pixels = start
            .inverse()
            .ok_or_else(|| Error::new("its pixels have no size"))?;
        let corners = grids.iter().flat_map(|grid| {
            let area = grid.area();
            [(area.west, area.north), (area.east, area.south)]
        });
        let covered = Area::around(corners.map(|corner| to_pixels.apply(corner)))
            .ok_or_else(|| Error::new("the files do not lie anywhere"))?;
        let (left, right) = whole_pixels(covered.west, covered.east);
        let (top, bottom) = whole_pixels(covered.south, covered.north);
        let (columns, rows) = (right - left, bottom - top);
        let most = f64::from(i32::MAX);
        if !(columns <= most && rows <= most) {
            return Err(Error::new(
                "the files lie so far apart that the result has too many pixels",
            ));
        }
        let (x, y) = start.apply((left, top));
        Ok(Grid {
            transform: [x, width, 0.0, y, 0.0, -height],
            size: (columns as usize, rows as usize),
        })
    }

    /// The pixels of this grid that another one touches, which lies inside it. Whether they are the same pixels comes second.
    pub(crate) fn place_of(&self, other: &Grid) -> (Window, bool) {
        let to_pixels = Affine(self.transform).inverse().expect("a grid has pixels");
        let area = other.area();
        let first = to_pixels.apply((area.west, area.north));
        let last = to_pixels.apply((area.east, area.south));
        let (left, right) = whole_pixels(first.0, last.0);
        let (top, bottom) = whole_pixels(first.1, last.1);
        let is_whole = |number: f64| (number - number.round()).abs() <= ALIGNED;
        let is_same = [first.0, first.1, last.0, last.1].into_iter().all(is_whole)
            && ((last.0 - first.0).round(), (last.1 - first.1).round())
                == (other.size.0 as f64, other.size.1 as f64);
        let place = match is_same {
            true => Window {
                x: first.0.round() as usize,
                y: first.1.round() as usize,
                width: other.size.0,
                height: other.size.1,
            },
            false => Window {
                x: left as usize,
                y: top as usize,
                width: (right.min(self.size.0 as f64) - left) as usize,
                height: (bottom.min(self.size.1 as f64) - top) as usize,
            },
        };
        (place, is_same)
    }

    /// The part of this grid in a window of it.
    pub(crate) fn part(&self, window: Window) -> Grid {
        let (x, y) = Affine(self.transform).apply((window.x as f64, window.y as f64));
        let mut transform = self.transform;
        (transform[0], transform[3]) = (x, y);
        Grid {
            transform,
            size: (window.width, window.height),
        }
    }
}

/// Whether the pixels of two rasters of this size lie on each other, all the way to the corners. Two without a position do.
pub(crate) fn same_pixels(
    one: Option<[f64; 6]>,
    other: Option<[f64; 6]>,
    (width, height): (usize, usize),
) -> bool {
    let (Some(one), Some(other)) = (one, other) else {
        return one.is_none() && other.is_none();
    };
    if one == other {
        return true;
    }
    let Some(to_pixels) = Affine(other).inverse() else {
        return false;
    };
    let (right, bottom) = (width as f64, height as f64);
    let corners = [(0.0, 0.0), (right, 0.0), (0.0, bottom), (right, bottom)];
    corners.into_iter().all(|corner| {
        let (column, row) = to_pixels.apply(Affine(one).apply(corner));
        (column - corner.0).abs() <= ALIGNED && (row - corner.1).abs() <= ALIGNED
    })
}

/// The edges of the pixels that hold this stretch.
fn whole_pixels(from: f64, to: f64) -> (f64, f64) {
    let start = (from + ALIGNED).floor();
    (start, (to - ALIGNED).ceil().max(start + 1.0))
}

/// Whether the places together cover every pixel of a grid.
pub(crate) fn cover(places: &[Window], (width, height): (usize, usize)) -> bool {
    let mut edges: Vec<usize> = (places.iter())
        .flat_map(|place| [place.y, place.y + place.height])
        .chain([0, height])
        .collect();
    edges.sort_unstable();
    edges.dedup();
    edges.windows(2).all(|edge| {
        let mut stretches: Vec<_> = (places.iter())
            .filter(|place| place.y <= edge[0] && edge[1] <= place.y + place.height)
            .map(|place| (place.x, place.x + place.width))
            .collect();
        stretches.sort_unstable();
        let reached = (stretches.into_iter()).fold(0, |reached, (from, to)| {
            if from <= reached {
                reached.max(to)
            } else {
                reached
            }
        });
        reached >= width
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(x: usize, y: usize, width: usize, height: usize) -> Window {
        Window {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn places_cover_a_grid_only_without_a_gap() {
        let four = [
            window(0, 0, 5, 4),
            window(5, 0, 5, 4),
            window(0, 4, 3, 6),
            window(2, 4, 8, 6),
        ];
        assert!(cover(&four, (10, 10)));
        assert!(!cover(&four[..3], (10, 10)));
        assert!(!cover(&[window(0, 0, 10, 9)], (10, 10)));
        assert!(!cover(&[window(1, 0, 9, 10)], (10, 10)));
    }

    #[test]
    fn a_grid_around_others_keeps_the_pixels_of_one() {
        let first = Grid {
            transform: [100.0, 2.0, 0.0, 50.0, 0.0, -2.0],
            size: (10, 10),
        };
        // Ends half a pixel beyond, and starts two pixels before.
        let second = Grid {
            transform: [96.0, 5.0, 0.0, 51.0, 0.0, -5.0],
            size: (5, 2),
        };
        let all = Grid::around(&[first, second], first, None).unwrap();
        assert_eq!(all.transform, [96.0, 2.0, 0.0, 52.0, 0.0, -2.0]);
        assert_eq!(all.size, (13, 11));
        assert_eq!(all.place_of(&first), (window(2, 1, 10, 10), true));
        assert_eq!(all.place_of(&second), (window(0, 0, 13, 6), false));
    }
}
