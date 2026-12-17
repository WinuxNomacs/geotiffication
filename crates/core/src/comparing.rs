//! Whether two files hold the same, and by how much their values differ.

use std::iter;

use crate::compute::VALUES_AT_ONCE;
use crate::convert::{Plan, check_can_be_computed, check_is_one_image};
use crate::crs::Conversion;
use crate::error::{Error, Result};
use crate::job::OnProgress;
use crate::placed::Affine;
use crate::raster::{BandInfo, Raster, Window, check_block_size};
use crate::sheets::same_pixels;
use crate::table::{Cell, Table};
use crate::task::values_on_finest;

/// What [`Raster::compare`] finds.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub same_size: bool,
    /// The top left corner, and the size and direction of the pixels, to a hundredth of a pixel.
    pub same_place: bool,
    pub same_crs: bool,
    pub same_number_of_bands: bool,
    /// Those that both files have. Empty when the values could not be compared.
    pub bands: Vec<BandComparison>,
    /// Why there are no values to compare, such as files that do not overlap. Never in files on the same grid.
    pub obstacle: Option<String>,
    /// Whether the pixels do not lie on each other, so that those of one file had to be brought onto the others.
    pub is_resampled: bool,
}

/// A band of the first file against the one with the same number in the second, where both files lie. Differences are the
/// value of the second file less that of the first.
#[derive(Debug, Clone, PartialEq)]
pub struct BandComparison {
    /// Those that have data in both.
    pub pixels: u64,
    /// Those of them whose values lie further apart than the tolerance.
    pub different: u64,
    /// Those with data in the first file alone.
    pub only_first: u64,
    /// Those with data in the second file alone.
    pub only_second: u64,
    /// `None` when no pixel has data in both.
    pub differences: Option<Differences>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Differences {
    pub mean: f64,
    pub root_mean_square: f64,
    /// The one furthest from zero, the first from the top. `None` when all are zero.
    pub largest: Option<LargestDifference>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LargestDifference {
    pub difference: f64,
    /// In the first file, counted from 0.
    pub column: usize,
    pub row: usize,
    /// The middle of the pixel that was compared, which is smaller than that of the first file when the second one is finer. In the coordinate system of the first file. `None` when it does not say where it lies.
    pub place: Option<(f64, f64)>,
}

impl Comparison {
    /// The same grid, coordinate system and number of bands, with all values within the tolerance. How the files store them does
    /// not count.
    pub fn is_same(&self) -> bool {
        self.same_size
            && self.same_place
            && self.same_crs
            && self.same_number_of_bands
            && self.bands.iter().all(BandComparison::is_same)
    }

    /// One row for each band.
    pub fn table(&self) -> Table {
        let titles = [
            "band",
            "pixels",
            "different",
            "only_first",
            "only_second",
            "mean",
            "root_mean_square",
            "largest",
            "largest_x",
            "largest_y",
        ];
        let rows = self.bands.iter().enumerate().map(|(index, band)| {
            let differences = band.differences.as_ref();
            let largest = differences.and_then(|it| it.largest);
            let place = largest.and_then(|it| it.place);
            vec![
                Cell::Count(index as u64 + 1),
                Cell::Count(band.pixels),
                Cell::Count(band.different),
                Cell::Count(band.only_first),
                Cell::Count(band.only_second),
                differences.map(|it| it.mean).into(),
                differences.map(|it| it.root_mean_square).into(),
                largest.map(|it| it.difference).into(),
                place.map(|it| it.0).into(),
                place.map(|it| it.1).into(),
            ]
        });
        Table::new(titles.map(str::to_owned).to_vec(), rows.collect())
    }
}

impl BandComparison {
    pub fn is_same(&self) -> bool {
        self.different == 0 && self.only_first == 0 && self.only_second == 0
    }
}

impl Raster {
    /// Compares what the values of two files stand for, and where they lie. Values that lie at most `tolerance` apart are the
    /// same, and so are pixels without data in both. Files on other grids are compared where they overlap, on the finer pixels,
    /// as a formula would take them.
    pub fn compare(
        &self,
        other: &Raster,
        tolerance: f64,
        on_progress: OnProgress,
    ) -> Result<Comparison> {
        if !(tolerance.is_finite() && tolerance >= 0.0) {
            return Err(Error::new("the tolerance must be 0 or more"));
        }
        for raster in [self, other] {
            let mut bands = raster.info().bands.iter();
            (check_is_one_image(raster))
                .and_then(|()| check_can_be_computed(raster))
                .and_then(|()| bands.try_for_each(|band| check_block_size(band.block_size)))
                .map_err(|error| error.context(raster.info().path.display()))?;
        }
        let (first, second) = (self.info(), other.info());
        let same_crs = match (&first.crs, &second.crs) {
            (Some(one), Some(other)) => matches!(Conversion::between(other, one), Ok(None)),
            (one, other) => one.is_none() && other.is_none(),
        };
        let mut found = Comparison {
            same_size: (first.width, first.height) == (second.width, second.height),
            same_place: same_pixels(
                self.transform(),
                other.transform(),
                (first.width, first.height),
            ),
            same_crs,
            same_number_of_bands: first.bands.len() == second.bands.len(),
            bands: Vec::new(),
            obstacle: None,
            is_resampled: false,
        };
        if same_crs
            && let (Some(one), Some(other)) = (first.placement, second.placement)
            && (one.east.min(other.east) <= one.west.max(other.west)
                || one.north.min(other.north) <= one.south.max(other.south))
        {
            found.obstacle = Some(APART.into());
            return Ok(found);
        }

        let count = first.bands.len().min(second.bands.len());
        // `None` for files that do not overlap. The window is what both cover.
        let prepare = |from: usize, to: usize| -> Result<Option<(Plan, Window)>> {
            let bands: Vec<_> = (from + 1..=to)
                .flat_map(|band| [(self, band), (other, band)])
                .collect();
            let mut plan = values_on_finest(&bands)?;
            let computed = plan.computed.as_ref().expect("they are always computed");
            let places = computed.sheets.iter().map(|sheet| Some(sheet.place));
            let Some(Some(shared)) = places.reduce(|all, next| all?.overlap(next?)) else {
                return Ok(None);
            };
            let mut part = shared;
            (part.x, part.y) = (shared.x - plan.window.x, shared.y - plan.window.y);
            plan.narrow(part);
            Ok(Some((plan, part)))
        };
        let (plan, part) = match prepare(0, count) {
            Ok(Some(prepared)) => prepared,
            Ok(None) => {
                found.obstacle = Some(APART.into());
                return Ok(found);
            }
            // The same grid needs no work, so this is about something else.
            Err(error) if found.same_size && found.same_place && same_crs => return Err(error),
            Err(error) => {
                found.obstacle = Some(error.to_string());
                return Ok(found);
            }
        };
        found.is_resampled = plan.resampling.is_some();
        let to_place = plan.transform.map(Affine);
        drop(plan);

        let mut tallies: Vec<Tally> = iter::zip(&first.bands, &second.bands)
            .map(|(one, other)| Tally::new(tolerance, [one, other]))
            .collect();
        // Whole rows of all bands at once would take any amount of memory.
        let together = (VALUES_AT_ONCE / 4 / part.width).max(1);
        for (index, tallies) in tallies.chunks_mut(together).enumerate() {
            let begun = index * together;
            let prepared = prepare(begun, begun + tallies.len())?;
            let (plan, part) = prepared.ok_or_else(|| Error::new(APART))?;
            let share = tallies.len() as f64;
            let mut report = |done: f64| on_progress((begun as f64 + done * share) / count as f64);
            let mut row = 0;
            let computed = plan.computed.as_ref().expect("they are always computed");
            computed.rows(&mut report, &mut |values, height| {
                let pixels = part.width * height;
                for (tally, pair) in tallies.iter_mut().zip(values.chunks_exact(2 * pixels)) {
                    let (one, other) = pair.split_at(pixels);
                    tally.take(one, other, row * part.width);
                }
                row += height;
                Ok(())
            })?;
        }

        let to_own = self.transform().and_then(|own| Affine(own).inverse());
        let whereabouts = |index: usize| {
            let pixel = (index % part.width, index / part.width);
            let middle = (pixel.0 as f64 + 0.5, pixel.1 as f64 + 0.5);
            let (Some(to_place), Some(to_own)) = (to_place, to_own) else {
                return (pixel, None);
            };
            let place = to_place.apply(middle);
            let (column, row) = to_own.apply(place);
            // The middle of a pixel at the edge of a common grid can lie just beside the file.
            let inside = |at: f64, size: usize| (at.max(0.0) as usize).min(size - 1);
            let own = (inside(column, first.width), inside(row, first.height));
            (own, Some(place))
        };
        found.bands = (tallies.into_iter())
            .map(|tally| tally.result(whereabouts))
            .collect();
        Ok(found)
    }
}

/// How much rounding adds to the tolerance at most, as a part of it. Where numbers are stored more coarsely, they differ.
const MOST_FORGIVEN: f64 = 0.1;

const APART: &str = "the files do not overlap";

/// What is known of one band so far.
struct Tally {
    tolerance: f64,
    /// For both files: how far a stored number can lie from the one that was meant, as a part of it, and the offset that
    /// was added to it. The sum is rounded once more, to 64 bits.
    rounding: [(f64, f64); 2],
    pixels: u64,
    different: u64,
    only_first: u64,
    only_second: u64,
    sum: f64,
    squares: f64,
    /// With the pixel where it was found, counted through all rows.
    largest: (f64, usize),
}

impl Tally {
    fn new(tolerance: f64, bands: [&BandInfo; 2]) -> Self {
        let rounding = bands.map(|band| {
            let is_short = ["Float16", "Float32"].contains(&band.data_type.as_str());
            let part = match is_short {
                true => f64::from(f32::EPSILON) / 2.0,
                false => 0.0,
            };
            (part, band.conversion.1)
        });
        Tally {
            tolerance,
            rounding,
            pixels: 0,
            different: 0,
            only_first: 0,
            only_second: 0,
            sum: 0.0,
            squares: 0.0,
            largest: (0.0, 0),
        }
    }

    /// `start` is the number of the first pixel.
    fn take(&mut self, first: &[f64], second: &[f64], start: usize) {
        for (index, (&one, &other)) in first.iter().zip(second).enumerate() {
            match (one.is_nan(), other.is_nan()) {
                (true, true) => continue,
                (false, true) => self.only_first += 1,
                (true, false) => self.only_second += 1,
                (false, false) => {
                    let difference = other - one;
                    self.pixels += 1;
                    // 100.02 less 100 is a little more than 0.02 in a file with 32 bits.
                    let [(part, offset), (other_part, other_offset)] = self.rounding;
                    let rounding = (one - offset).abs() * part
                        + (other - other_offset).abs() * other_part
                        + (one.abs() + other.abs()) * f64::EPSILON;
                    let most = self.tolerance + rounding.min(self.tolerance * MOST_FORGIVEN);
                    self.different += u64::from(difference.abs() > most);
                    self.sum += difference;
                    self.squares += difference * difference;
                    if difference.abs() > self.largest.0.abs() {
                        self.largest = (difference, start + index);
                    }
                }
            }
        }
    }

    fn result(
        self,
        whereabouts: impl Fn(usize) -> ((usize, usize), Option<(f64, f64)>),
    ) -> BandComparison {
        let (difference, index) = self.largest;
        let largest = (difference != 0.0).then(|| {
            let ((column, row), place) = whereabouts(index);
            LargestDifference {
                difference,
                column,
                row,
                place,
            }
        });
        BandComparison {
            pixels: self.pixels,
            different: self.different,
            only_first: self.only_first,
            only_second: self.only_second,
            differences: (self.pixels > 0).then(|| Differences {
                mean: self.sum / self.pixels as f64,
                root_mean_square: (self.squares / self.pixels as f64).sqrt(),
                largest,
            }),
        }
    }
}
