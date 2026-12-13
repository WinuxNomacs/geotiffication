//! Table for values from low to high.

use std::sync::LazyLock;

/// 256 colours, from the lowest value to the highest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ramp {
    Grey,
    Viridis,
    Magma,
    Inferno,
    Plasma,
    Batlow,
    Lajolla,
    Davos,
    Bamako,
    Vik,
    Broc,
    Roma,
    Oleron,
    Bukavu,
    RomaO,
    VikO,
}

/// What a ramp is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Anything,
    /// The colours in the middle stand out from both ends.
    Differences,
    /// The sea lies below the middle, the land above it.
    Heights,
    /// The last colour is the first one again.
    Directions,
}

pub type Table = [[u8; 3]; 256];

static GREY: LazyLock<Table> = LazyLock::new(|| std::array::from_fn(|level| [level as u8; 3]));

/// Those in the file, in its order.
static TABLES: LazyLock<Vec<(&str, Table)>> = LazyLock::new(|| {
    include_str!("ramps.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let mut words = line.split(' ');
            let name = words.next().expect("a name");
            let mut colours = [[0; 3]; 256];
            for colour in &mut colours {
                let word = words.next().expect("256 colours");
                let number = u32::from_str_radix(word, 16).expect("a colour");
                let [_, red, green, blue] = number.to_be_bytes();
                *colour = [red, green, blue];
            }
            (name, colours)
        })
        .collect()
});

impl Ramp {
    pub const ALL: [Ramp; 16] = [
        Ramp::Grey,
        Ramp::Viridis,
        Ramp::Magma,
        Ramp::Inferno,
        Ramp::Plasma,
        Ramp::Batlow,
        Ramp::Lajolla,
        Ramp::Davos,
        Ramp::Bamako,
        Ramp::Vik,
        Ramp::Broc,
        Ramp::Roma,
        Ramp::Oleron,
        Ramp::Bukavu,
        Ramp::RomaO,
        Ramp::VikO,
    ];

    pub fn named(name: &str) -> Option<Self> {
        Ramp::ALL.into_iter().find(|ramp| ramp.name() == name)
    }

    /// As its author wrote it.
    pub fn name(self) -> &'static str {
        match self {
            Ramp::Grey => "grey",
            Ramp::Viridis => "viridis",
            Ramp::Magma => "magma",
            Ramp::Inferno => "inferno",
            Ramp::Plasma => "plasma",
            Ramp::Batlow => "batlow",
            Ramp::Lajolla => "lajolla",
            Ramp::Davos => "davos",
            Ramp::Bamako => "bamako",
            Ramp::Vik => "vik",
            Ramp::Broc => "broc",
            Ramp::Roma => "roma",
            Ramp::Oleron => "oleron",
            Ramp::Bukavu => "bukavu",
            Ramp::RomaO => "romaO",
            Ramp::VikO => "vikO",
        }
    }

    pub fn purpose(self) -> Purpose {
        match self {
            Ramp::Vik | Ramp::Broc | Ramp::Roma => Purpose::Differences,
            Ramp::Oleron | Ramp::Bukavu => Purpose::Heights,
            Ramp::RomaO | Ramp::VikO => Purpose::Directions,
            _ => Purpose::Anything,
        }
    }

    pub fn colours(self) -> &'static Table {
        let name = self.name();
        (TABLES.iter())
            .find(|(other, _)| *other == name)
            .map_or(&GREY, |(_, colours)| colours)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ramp_has_its_own_colours() {
        assert_eq!(TABLES.len() + 1, Ramp::ALL.len());
        for (index, ramp) in Ramp::ALL.iter().enumerate() {
            for other in &Ramp::ALL[..index] {
                assert!(ramp.colours() != other.colours(), "{ramp:?}, {other:?}");
            }
        }
        // As matplotlib 3 and the release of the Scientific colour maps have them.
        assert_eq!(Ramp::Viridis.colours()[0], [0x44, 0x01, 0x54]);
        assert_eq!(Ramp::Viridis.colours()[255], [0xfd, 0xe7, 0x25]);
        assert_eq!(Ramp::Grey.colours()[77], [77; 3]);
    }

    #[test]
    fn a_ramp_for_directions_ends_where_it_begins() {
        for ramp in Ramp::ALL {
            let colours = ramp.colours();
            let is_round = std::iter::zip(colours[0], colours[255])
                .all(|(first, last)| first.abs_diff(last) <= 4);
            assert_eq!(is_round, ramp.purpose() == Purpose::Directions, "{ramp:?}");
        }
    }
}
