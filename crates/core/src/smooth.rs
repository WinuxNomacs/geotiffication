//! Smoothing the values of pixels, for the edit of that name and for what filling gives gaps.

use crate::error::{Error, Result};
use crate::raster::Window;

/// The widest that smoothing reaches, in pixels.
pub const SMOOTHEST: usize = 50;

/// Whether pixels of a file can be smoothed within this radius.
pub(crate) fn check_smoothing(radius: usize, has_classes: bool) -> Result<()> {
    if has_classes {
        return Err(Error::new(
            "the file holds classes, whose values cannot be mixed: sieve removes small patches of them",
        ));
    }
    if !(1..=SMOOTHEST).contains(&radius) {
        return Err(Error::new(format!(
            "the radius of smoothing goes from 1 to {SMOOTHEST} pixels"
        )));
    }
    Ok(())
}

/// The pixels of `part` smoothed: each the mean of those with data at most `radius` columns and rows away, weighted by a bell
/// curve whose standard deviation is half the radius. Pixels without data do not count.
pub(crate) fn smoothed(values: &[f64], width: usize, part: Window, radius: usize) -> Vec<f64> {
    let height = values.len() / width;
    let sigma = radius as f64 / 2.0;
    let weights: Vec<f64> = (0..=radius)
        .map(|step| (-((step * step) as f64) / (2.0 * sigma * sigma)).exp())
        .collect();
    let rows = part.y.saturating_sub(radius)..(part.y + part.height + radius).min(height);
    // Across first: for each row and each column of the part, the weighted sum and the sum of the weights.
    let mut across = vec![(0.0, 0.0); rows.len() * part.width];
    for (line, y) in rows.clone().enumerate() {
        let row = &values[y * width..][..width];
        for column in 0..part.width {
            let x = part.x + column;
            let (mut sum, mut total) = (0.0, 0.0);
            for from in x.saturating_sub(radius)..(x + radius + 1).min(width) {
                let value = row[from];
                if !value.is_nan() {
                    let weight = weights[from.abs_diff(x)];
                    sum += value * weight;
                    total += weight;
                }
            }
            across[line * part.width + column] = (sum, total);
        }
    }
    // Then down.
    let mut smooth = Vec::with_capacity(part.width * part.height);
    for y in part.y..part.y + part.height {
        for column in 0..part.width {
            let (mut sum, mut total) = (0.0, 0.0);
            for from in y.saturating_sub(radius)..(y + radius + 1).min(height) {
                let (part_sum, part_total) = across[(from - rows.start) * part.width + column];
                let weight = weights[from.abs_diff(y)];
                sum += part_sum * weight;
                total += part_total * weight;
            }
            smooth.push(sum / total);
        }
    }
    smooth
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothing_is_the_same_as_working_out_each_pixel_by_itself() {
        let (width, height, radius) = (23, 17, 4);
        let values: Vec<f64> = (0..width * height)
            .map(|index| match index % 7 {
                3 => f64::NAN,
                _ => ((index * 37) % 101) as f64,
            })
            .collect();
        let part = Window {
            x: 3,
            y: 2,
            width: 15,
            height: 12,
        };
        let smooth = smoothed(&values, width, part, radius);
        let sigma = radius as f64 / 2.0;
        for (index, &value) in smooth.iter().enumerate() {
            let (x, y) = (part.x + index % part.width, part.y + index / part.width);
            let (mut sum, mut total) = (0.0, 0.0);
            for (from, &other) in values.iter().enumerate() {
                let (dx, dy) = ((from % width).abs_diff(x), (from / width).abs_diff(y));
                if dx <= radius && dy <= radius && !other.is_nan() {
                    let weight = (-((dx * dx + dy * dy) as f64) / (2.0 * sigma * sigma)).exp();
                    sum += other * weight;
                    total += weight;
                }
            }
            assert!((value - sum / total).abs() < 1e-9, "{x}, {y}");
        }
    }
}
