//! The kinds of number a band can hold, and how a value gets from one kind to another.

/// A kind of number that a GeoTIFF can store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Numbers {
    UInt8,
    UInt16,
    Int16,
    UInt32,
    Int32,
    Float32,
    Float64,
    Int8,
    Int64,
    UInt64,
}

impl Numbers {
    /// Those that every program reads.
    pub const COMMON: [Numbers; 7] = [
        Numbers::UInt8,
        Numbers::UInt16,
        Numbers::Int16,
        Numbers::UInt32,
        Numbers::Int32,
        Numbers::Float32,
        Numbers::Float64,
    ];

    /// What [`crate::BandInfo::data_type`] calls it.
    pub fn name(self) -> &'static str {
        match self {
            Numbers::UInt8 => "Byte",
            Numbers::UInt16 => "UInt16",
            Numbers::Int16 => "Int16",
            Numbers::UInt32 => "UInt32",
            Numbers::Int32 => "Int32",
            Numbers::Float32 => "Float32",
            Numbers::Float64 => "Float64",
            Numbers::Int8 => "Int8",
            Numbers::Int64 => "Int64",
            Numbers::UInt64 => "UInt64",
        }
    }

    pub(crate) fn named(name: &str) -> Option<Numbers> {
        let rare = [Numbers::Int8, Numbers::Int64, Numbers::UInt64];
        (Numbers::COMMON.into_iter().chain(rare)).find(|numbers| numbers.name() == name)
    }

    pub(crate) fn bytes(self) -> usize {
        match self {
            Numbers::UInt8 | Numbers::Int8 => 1,
            Numbers::UInt16 | Numbers::Int16 => 2,
            Numbers::UInt32 | Numbers::Int32 | Numbers::Float32 => 4,
            Numbers::Float64 | Numbers::Int64 | Numbers::UInt64 => 8,
        }
    }

    /// Whole numbers from here on are not all exact as 64-bit fractions, which is how values are computed.
    pub(crate) const EXACT: f64 = 9_007_199_254_740_992.0;

    pub fn is_whole(self) -> bool {
        !matches!(self, Numbers::Float32 | Numbers::Float64)
    }

    /// The lowest and the highest value.
    pub fn limits(self) -> (f64, f64) {
        match self {
            Numbers::UInt8 => (0.0, f64::from(u8::MAX)),
            Numbers::UInt16 => (0.0, f64::from(u16::MAX)),
            Numbers::Int16 => (f64::from(i16::MIN), f64::from(i16::MAX)),
            Numbers::UInt32 => (0.0, f64::from(u32::MAX)),
            Numbers::Int32 => (f64::from(i32::MIN), f64::from(i32::MAX)),
            Numbers::Float32 => (f64::from(f32::MIN), f64::from(f32::MAX)),
            Numbers::Float64 => (f64::MIN, f64::MAX),
            Numbers::Int8 => (f64::from(i8::MIN), f64::from(i8::MAX)),
            Numbers::Int64 => (-Numbers::EXACT, Numbers::EXACT),
            Numbers::UInt64 => (0.0, Numbers::EXACT),
        }
    }

    /// Whether it can store this nodata value. A rounded one would no longer be recognised.
    pub(crate) fn holds_nodata(self, value: f64) -> bool {
        let (lowest, highest) = self.limits();
        match self {
            Numbers::Float64 => true,
            // Files write the lowest number of 32 bits with fewer digits than it has.
            Numbers::Float32 => !value.is_finite() || (value as f32).is_finite(),
            _ => value.fract() == 0.0 && (lowest..=highest).contains(&value),
        }
    }

    /// The value that data needs least, to stand for pixels without data.
    pub(crate) fn spare(self) -> f64 {
        let (lowest, highest) = self.limits();
        if lowest < 0.0 { lowest } else { highest }
    }

    /// The nearest value that can be stored, and whether `value` lies between the limits.
    pub(crate) fn nearest(self, value: f64) -> (f64, bool) {
        let (lowest, highest) = self.limits();
        let value = if self.is_whole() {
            value.round()
        } else {
            value
        };
        let nearest = value.clamp(lowest, highest);
        (nearest, nearest == value)
    }

    /// The nearest value other than this one.
    pub(crate) fn beside(self, value: f64) -> f64 {
        let (_, highest) = self.limits();
        match self {
            Numbers::Float32 => f64::from((value as f32).next_up()),
            Numbers::Float64 => value.next_up(),
            _ if value < highest => value + 1.0,
            _ => value - 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_rounded_and_those_outside_the_limits_are_noticed() {
        assert_eq!(Numbers::UInt8.nearest(254.6), (255.0, true));
        assert_eq!(Numbers::UInt8.nearest(255.6), (255.0, false));
        assert_eq!(Numbers::UInt8.nearest(-0.4), (0.0, true));
        assert_eq!(Numbers::Int16.nearest(-40_000.0), (-32_768.0, false));
        assert_eq!(Numbers::Float32.nearest(0.1), (0.1, true));
        assert!(!Numbers::Float32.nearest(1e39).1);
    }

    #[test]
    fn a_nodata_value_stays_only_where_it_can_be_stored_exactly() {
        assert!(Numbers::Int16.holds_nodata(-9999.0));
        assert!(!Numbers::UInt8.holds_nodata(-9999.0));
        assert!(!Numbers::Int32.holds_nodata(f64::NAN));
        assert!(!Numbers::UInt8.holds_nodata(0.5));
        assert!(Numbers::Float32.holds_nodata(f64::NAN));
        assert!(Numbers::Float32.holds_nodata(-3.402_823_466_385_288_6e38));
        assert!(!Numbers::Float32.holds_nodata(f64::MIN));
    }

    #[test]
    fn the_value_beside_another_can_be_stored() {
        assert_eq!(Numbers::UInt8.beside(255.0), 254.0);
        assert_eq!(Numbers::UInt8.beside(0.0), 1.0);
        let beside = Numbers::Float32.beside(-9999.0);
        assert!(beside != -9999.0 && f64::from(beside as f32) == beside);
    }
}
