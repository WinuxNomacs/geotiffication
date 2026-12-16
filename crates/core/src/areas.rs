//! How much ground the pixels of a raster cover.

use gdal::spatial_ref::SpatialRef;

use crate::placed::Affine;
use crate::raster::Raster;
use crate::relief::Surface;

/// The places from the left to the right and from the top to the bottom where a pixel is measured. Between them its size
/// changes evenly.
const COLUMNS: usize = 33;
const ROWS: usize = 257;

/// Maps stretch the earth differently in every place, so pixels of the same size on a map are not so on the ground.
pub(crate) struct PixelAreas {
    /// One row after the other, or one for all.
    sizes: Vec<f64>,
    in_metres: bool,
    width: usize,
    height: usize,
}

impl PixelAreas {
    pub(crate) fn of(raster: &Raster) -> Self {
        let transform = raster.transform().unwrap_or(Affine::UNPLACED.0);
        let crs = raster.dataset().spatial_ref().ok();
        let info = raster.info();
        PixelAreas::under(crs.as_ref(), transform, (info.width, info.height))
    }

    /// The same for pixels that are not those of a file.
    pub(crate) fn under(
        crs: Option<&SpatialRef>,
        transform: [f64; 6],
        (width, height): (usize, usize),
    ) -> Self {
        let [_, across, x_down, _, y_across, down] = transform;
        let flat = (across * down - x_down * y_across).abs();
        let (sizes, in_metres) = match crs.and_then(Surface::under) {
            None => (vec![flat], false),
            Some(Surface::Flat { unit }) => (vec![flat * unit * unit], true),
            Some(Surface::Earth(earth)) => {
                // Long enough that rounding does not matter, also for pixels of some millimetres.
                let side = width.max(height) as f64 / 1000.0;
                let mut points = Vec::with_capacity(COLUMNS * ROWS * 4);
                for row in 0..ROWS {
                    for column in 0..COLUMNS {
                        let x = width as f64 * column as f64 / (COLUMNS - 1) as f64;
                        let y = height as f64 * row as f64 / (ROWS - 1) as f64;
                        let half = side / 2.0;
                        points.extend([(x - half, y), (x + half, y), (x, y - half), (x, y + half)]);
                    }
                }
                for point in &mut points {
                    *point = Affine(transform).apply(*point);
                }
                let places = earth.in_space(points);
                let sizes: Vec<f64> = (places.as_chunks::<4>().0.iter())
                    .map(|&[left, right, above, below]| {
                        let size = spanned(minus(right, left), minus(below, above));
                        size / (side * side)
                    })
                    .collect();
                (completed(sizes), true)
            }
        };
        PixelAreas {
            sizes,
            in_metres,
            width,
            height,
        }
    }

    /// Whether they are in square metres. If not, they are in square units of the raster.
    pub(crate) fn in_metres(&self) -> bool {
        self.in_metres
    }

    /// The areas of `count` pixels of a row, from the column `from` on.
    pub(crate) fn row(&self, row: usize, from: usize, count: usize, areas: &mut Vec<f64>) {
        let columns = (from..from + count).map(|column| column as f64 + 0.5);
        self.along(row as f64 + 0.5, columns, areas);
    }

    /// How large a pixel would be at each of these columns, counted from the edge and not in whole ones.
    pub(crate) fn along(
        &self,
        row: f64,
        columns: impl ExactSizeIterator<Item = f64>,
        areas: &mut Vec<f64>,
    ) {
        areas.clear();
        if let [size] = self.sizes[..] {
            areas.resize(columns.len(), size);
            return;
        }
        let place = row / self.height as f64 * (ROWS - 1) as f64;
        let upper = (place as usize).min(ROWS - 2);
        let part = place - upper as f64;
        let at = |column: usize| {
            let size = |row: usize| self.sizes[row * COLUMNS + column];
            size(upper) + (size(upper + 1) - size(upper)) * part
        };
        let between: [f64; COLUMNS] = std::array::from_fn(at);
        areas.extend(columns.map(|column| {
            let place = column / self.width as f64 * (COLUMNS - 1) as f64;
            let left = (place as usize).min(COLUMNS - 2);
            between[left] + (between[left + 1] - between[left]) * (place - left as f64)
        }));
    }
}

/// Beyond the edge of a projection there is no ground. What lies there is as large as at the nearest place of its row that has
/// some, or else as in the row before.
fn completed(mut sizes: Vec<f64>) -> Vec<f64> {
    let mut known = sizes.iter().copied().find(|size| size.is_finite());
    for row in sizes.as_chunks_mut::<COLUMNS>().0 {
        known = row.iter().copied().find(|size| size.is_finite()).or(known);
        for size in row {
            if size.is_finite() {
                known = Some(*size);
            } else {
                *size = known.unwrap_or(0.0);
            }
        }
    }
    sizes
}

type Vector = [f64; 3];

fn minus(one: Vector, other: Vector) -> Vector {
    std::array::from_fn(|axis| one[axis] - other[axis])
}

/// The size of the parallelogram between two sides.
fn spanned([a, b, c]: Vector, [d, e, f]: Vector) -> f64 {
    let normal = [b * f - c * e, c * d - a * f, a * e - b * d];
    normal.iter().map(|part| part * part).sum::<f64>().sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_of_a_row_has_the_areas_of_its_own_columns() {
        let sizes = (0..ROWS * COLUMNS).map(|it| (it * it) as f64);
        let areas = PixelAreas {
            sizes: sizes.collect(),
            in_metres: true,
            width: 1000,
            height: 700,
        };
        let (mut whole, mut part) = (Vec::new(), Vec::new());
        areas.row(350, 0, 1000, &mut whole);
        areas.row(350, 600, 50, &mut part);
        assert_eq!(part, whole[600..650]);
        assert_ne!(part, whole[..50]);
    }

    #[test]
    fn where_there_is_no_ground_the_nearest_counts() {
        let mut sizes = vec![f64::NAN; 3 * COLUMNS];
        (sizes[COLUMNS + 2], sizes[COLUMNS + 5]) = (4.0, 6.0);
        let sizes = completed(sizes);
        assert_eq!((sizes[0], sizes[COLUMNS]), (4.0, 4.0));
        assert_eq!((sizes[COLUMNS + 3], sizes[COLUMNS + 9]), (4.0, 6.0));
        assert_eq!(sizes[2 * COLUMNS], 6.0);
        assert_eq!(completed(vec![f64::NAN; COLUMNS]), [0.0; COLUMNS]);
    }
}
