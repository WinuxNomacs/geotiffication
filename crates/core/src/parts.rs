use crate::raster::{MAX_PIXELS_PER_READ, Window};

/// The most pixels in a part, unless one block of the file holds more.
const PIXELS_AT_ONCE: usize = 4 * 1024 * 1024;

/// A raster split into parts that follow its blocks, so that no block is decoded more often than needed.
pub(crate) struct Parts {
    width: usize,
    height: usize,
    part_width: usize,
    part_height: usize,
}

impl Parts {
    pub(crate) fn of(width: usize, height: usize, block: (usize, usize)) -> Self {
        Parts::smaller(width, height, block, PIXELS_AT_ONCE)
    }

    /// With at most this many pixels in each, unless one block holds more.
    pub(crate) fn smaller(
        width: usize,
        height: usize,
        block: (usize, usize),
        pixels: usize,
    ) -> Self {
        // As many whole blocks as fit in `most`, but at least one.
        let grown = |block: usize, whole: usize, most: usize| {
            let block = block.clamp(1, whole.max(1));
            (block * (most / block).max(1)).min(whole.max(1))
        };
        let part_width =
            grown(block.0, width, 2048.min(pixels / block.1.max(1))).min(MAX_PIXELS_PER_READ);
        let part_height =
            grown(block.1, height, pixels / part_width).min(MAX_PIXELS_PER_READ / part_width);
        Parts {
            width,
            height,
            part_width,
            part_height,
        }
    }

    pub(crate) fn count(&self) -> usize {
        self.width.div_ceil(self.part_width) * self.height.div_ceil(self.part_height)
    }

    pub(crate) fn windows(&self) -> impl Iterator<Item = Window> {
        (0..self.height)
            .step_by(self.part_height)
            .flat_map(move |y| {
                (0..self.width)
                    .step_by(self.part_width)
                    .map(move |x| Window {
                        x,
                        y,
                        width: self.part_width.min(self.width - x),
                        height: self.part_height.min(self.height - y),
                    })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_cover_every_pixel_once_and_do_not_cut_blocks() {
        for (width, height, block) in [
            (1, 1, (256, 256)),
            (300, 200, (128, 128)),
            (5000, 4100, (5000, 1)),
            (5000, 4100, (512, 512)),
            (4097, 33, (4096, 16)),
            (9000, 2, (3000, 70_000)),
        ] {
            let parts = Parts::of(width, height, block);
            assert_eq!(parts.windows().count(), parts.count());
            let covered: usize = parts.windows().map(|w| w.width * w.height).sum();
            assert_eq!(covered, width * height, "{width} x {height} {block:?}");
            for window in parts.windows() {
                assert!(window.x + window.width <= width && window.y + window.height <= height);
                assert!(window.x % block.0 == 0 && window.y % block.1 == 0);
            }
        }
    }

    #[test]
    fn a_block_too_large_to_read_at_once_is_split() {
        for (width, height) in [(20_000, 20_000), (2_000_000_000, 1)] {
            let parts = Parts::of(width, height, (width, height));
            assert!(parts.count() > 1);
            for window in parts.windows() {
                assert!(window.width * window.height <= MAX_PIXELS_PER_READ);
            }
        }
    }
}
