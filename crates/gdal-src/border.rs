//! Gives each country its own NAD27 grid. The American grids cover southern Canada and the Canadian one claims the northern
//! USA, with differences of up to 27 m, and PROJ does not know the border. So the American grids lose their values in
//! Canada, where PROJ then goes on to the Canadian one, and come first everywhere else.

use std::io::{Read, Write};

const NODES: &str = include_str!("border.txt");
pub const SQL: &str = include_str!("border.sql");

/// The checksum of PROJ's database with `SQL` in it. PROJ's build asks for another one after it has found a changed
/// database to be valid.
pub const SQL_MD5: &str = "6e5ceac8864f378008c4ad78edabbcb9";

const GRID: &str = "us_noaa_nadcon5_nad27_nad83_1986_";

/// The grid without its values in Canada, or as it is when it has none there.
pub fn without_canada(name: &str, grid: Vec<u8>) -> Vec<u8> {
    let Some(part) = name
        .strip_prefix(GRID)
        .and_then(|rest| rest.strip_suffix(".tif"))
    else {
        return grid;
    };
    let nodes: Vec<(usize, usize)> = NODES
        .lines()
        .filter_map(|line| line.strip_prefix(part)?.strip_prefix(' '))
        .flat_map(nodes_of_line)
        .collect();
    assert!(!nodes.is_empty(), "no nodes to take out of {name}");
    without_values(grid, &nodes)
}

/// The rows and columns in a line such as `7: 96-97 108-108`.
fn nodes_of_line(line: &str) -> impl Iterator<Item = (usize, usize)> {
    let number = |text: &str| text.parse::<usize>().expect("a number in border.txt");
    let (row, spans) = line.split_once(": ").expect("a row in border.txt");
    let row = number(row);
    spans.split(' ').flat_map(move |span| {
        let (first, last) = span.split_once('-').expect("a span in border.txt");
        (number(first)..=number(last)).map(move |column| (row, column))
    })
}

const COMPRESSION: u16 = 259;
const PREDICTOR: u16 = 317;

/// Writes "not a number" at `nodes` in a TIFF file of the only kind that the American grids come in: little-endian, 32-bit
/// floating point, and in one strip of Deflate with the predictor for such numbers.
fn without_values(mut tiff: Vec<u8>, nodes: &[(usize, usize)]) -> Vec<u8> {
    assert_eq!(tiff[..4], *b"II*\0", "another kind of TIFF file");
    let directory = long(&tiff, 4);
    let entries = usize::from(short(&tiff, directory));
    let entry = |tiff: &[u8], tag: u16| {
        let found = (0..entries)
            .map(|index| directory + 2 + 12 * index)
            .find(|at| short(tiff, *at) == tag);
        found.unwrap_or_else(|| panic!("the grid has no tag {tag}"))
    };
    let value = |tiff: &[u8], tag: u16| {
        let at = entry(tiff, tag);
        assert_eq!(long(tiff, at + 4), 1, "more than one value in tag {tag}");
        match short(tiff, at + 2) {
            3 => usize::from(short(tiff, at + 8)),
            _ => long(tiff, at + 8),
        }
    };
    let (columns, rows) = (value(&tiff, 256), value(&tiff, 257));
    let bands = value(&tiff, 277);
    let (start, length) = (value(&tiff, 273), value(&tiff, 279));
    assert_eq!(value(&tiff, COMPRESSION), 8, "not Deflate");
    assert_eq!(value(&tiff, PREDICTOR), 3, "another predictor");
    assert_eq!(value(&tiff, 284), 1, "bands apart from each other");

    let mut packed = Vec::new();
    flate2::read::ZlibDecoder::new(&tiff[start..start + length])
        .read_to_end(&mut packed)
        .expect("the grid is damaged");
    let numbers = columns * bands;
    assert_eq!(packed.len(), rows * numbers * 4, "another size of number");

    // The predictor keeps the differences between bytes, and puts all first bytes of a row before all second ones.
    let mut plain = vec![0; packed.len()];
    for (packed, plain) in packed
        .chunks_exact_mut(numbers * 4)
        .zip(plain.chunks_exact_mut(numbers * 4))
    {
        for index in bands..packed.len() {
            packed[index] = packed[index].wrapping_add(packed[index - bands]);
        }
        for (index, number) in plain.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            for (byte, place) in number.iter_mut().zip([3, 2, 1, 0]) {
                *byte = packed[place * numbers + index];
            }
        }
    }
    for &(row, column) in nodes {
        assert!(row < rows && column < columns, "a node outside the grid");
        let first = (row * columns + column) * bands * 4;
        plain[first..first + bands * 4]
            .as_chunks_mut()
            .0
            .fill(f32::NAN.to_le_bytes());
    }

    // The new strip goes to the end, without a predictor.
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&plain).expect("memory takes everything");
    let strip = encoder.finish().expect("memory takes everything");
    let no_predictor = entry(&tiff, PREDICTOR) + 8;
    tiff[no_predictor..no_predictor + 2].copy_from_slice(&1_u16.to_le_bytes());
    for (tag, value) in [(273, tiff.len()), (279, strip.len())] {
        let at = entry(&tiff, tag);
        assert_eq!(short(&tiff, at + 2), 4, "a short offset");
        let value = u32::try_from(value).expect("a grid is small");
        tiff[at + 8..at + 12].copy_from_slice(&value.to_le_bytes());
    }
    tiff.extend(strip);
    tiff
}

fn short(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn long(bytes: &[u8], at: usize) -> usize {
    let value = u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    usize::try_from(value).expect("a 32-bit number fits")
}
