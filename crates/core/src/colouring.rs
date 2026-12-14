//! The colours of a style, for a file that holds them instead of the values.

use crate::picture::{Frame, Ink, hide};
use crate::raster::{BandInfo, Raster, Window};
use crate::relief::Ground;
use crate::style::{Colours, Style};

/// How to colour the pixels of one grid.
pub(crate) struct Colouring {
    style: Style,
    /// Those that the style shows, and what their heights are measured in.
    bands: Vec<(BandInfo, f64)>,
    /// That of the grid.
    pub(crate) ground: Ground,
    /// What the opacity band of the source holds where nothing shines through.
    opaque: f64,
}

impl Colouring {
    /// The style must have been checked.
    pub(crate) fn new(source: &Raster, style: &Style, ground: Ground) -> Self {
        let inks = source.inks(style);
        Colouring {
            style: style.clone(),
            bands: (inks.iter().map(|ink| (ink.band.clone(), ink.unit))).collect(),
            ground,
            opaque: source.opaque(),
        }
    }

    /// Whether a pixel with a value can end up without a colour, or see-through.
    pub(crate) fn can_hide(&self) -> bool {
        let shows_all = matches!(
            self.style.colours,
            Colours::Bands(_) | Colours::Ramp { .. } | Colours::Relief { .. }
        );
        !shows_all || !self.style.finish.hidden.is_empty()
    }

    /// How many pixels around one have a say in its colour.
    pub(crate) fn reach(&self) -> usize {
        usize::from(self.style.light().is_some())
    }

    /// The colours of some rows of `inner`, which lies inside `around`, a window of the grid. `values` has all pixels of that
    /// window, one band after the other, and then their opacity if a band of the source holds it. A pixel without data is
    /// not a number.
    pub(crate) fn run(
        &self,
        values: &[f64],
        around: Window,
        inner: Window,
        rows: std::ops::Range<usize>,
    ) -> Vec<[u8; 4]> {
        // With the rows that have a say.
        let start = (inner.y + rows.start).saturating_sub(self.reach());
        let end = (inner.y + rows.end + self.reach()).min(around.height);
        let window = Window {
            y: around.y + start,
            height: end - start,
            ..around
        };
        let mut layers = (values.chunks_exact(around.width * around.height))
            .map(|layer| &layer[start * around.width..end * around.width]);
        let shown: Vec<&[f64]> = layers.by_ref().take(self.bands.len()).collect();
        let inks: Vec<Ink> = (self.bands.iter())
            .map(|(band, unit)| Ink { band, unit: *unit })
            .collect();
        let mut opacity: Option<Vec<f64>> = layers.next().map(|layer| {
            let parts = layer.iter().map(|value| value / self.opaque);
            parts.map(|part| part.clamp(0.0, 1.0)).collect()
        });
        if !self.style.finish.hidden.is_empty() {
            let opacity = opacity.get_or_insert_with(|| vec![1.0; window.width * window.height]);
            hide(&self.style, &inks, &shown, opacity);
        }
        let frame = Frame {
            window,
            width: window.width,
            height: window.height,
        };
        let (style, opacity) = (&self.style, opacity.as_deref());
        let rgba = frame.paint(style, &inks, &shown, opacity, &self.ground);
        let first = inner.y + rows.start - start;
        (rgba.as_chunks::<4>().0.chunks_exact(around.width))
            .skip(first)
            .take(rows.len())
            .flat_map(|row| &row[inner.x..inner.x + inner.width])
            .copied()
            .collect()
    }
}
