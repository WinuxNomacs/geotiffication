//! Basemaps drawn from synthetic tiles, compared with what GDAL makes of the same tiles.

use std::sync::Arc;

use geotiffy_core::{Area, Basemap, Crs, MOST_TILES, Picture, Service, TileNumber, Tiles};
use test_files::tile_server::tile_colour;

const HALF: f64 = std::f64::consts::PI * 6_378_137.0;

fn service() -> Service {
    Service::own("Test", "https://tiles.example.org/{z}/{x}/{y}.png", 19, "").unwrap()
}

fn tile(number: TileNumber) -> Option<Arc<Picture>> {
    let rgba = (0..256)
        .flat_map(|row| (0..256).map(move |column| (column, row)))
        .flat_map(|(column, row)| tile_colour(number.level, number.x, number.y, column, row))
        .collect();
    Some(Arc::new(Picture {
        width: 256,
        height: 256,
        rgba,
    }))
}

fn tiles_of(numbers: &[TileNumber]) -> Tiles {
    let mut tiles = Tiles::default();
    for &number in numbers {
        tiles.insert(number, tile(number));
    }
    tiles
}

/// 2 km by 1.5 km in UTM 31N, around 44.88 N 3.25 E.
const SURVEY: Area = Area {
    west: 519_000.0,
    south: 4_968_500.0,
    east: 521_000.0,
    north: 4_970_000.0,
};

#[test]
fn tiles_cover_the_world_as_other_tile_libraries_say() {
    // From mercantile 1.2.1, `xy_bounds`: west, south, east, north.
    for ((level, x, y), (west, south, east, north)) in [
        ((0, 0, 0), (-HALF, -HALF, HALF, HALF)),
        ((1, 1, 0), (0.0, 0.0, HALF, HALF)),
        (
            (3, 4, 5),
            (
                0.0,
                -10_018_754.171_394_624,
                5_009_377.085_697_311,
                -5_009_377.085_697_312,
            ),
        ),
        (
            (15, 16_679, 11_746),
            (
                360_782.773_506_030_44,
                5_671_016.002_533_796,
                362_005.765_958_593_3,
                5_672_238.994_986_359,
            ),
        ),
        (
            (19, 262_143, 262_143),
            (-76.437_028_285_115_96, 0.0, 0.0, 76.437_028_285_115_96),
        ),
    ] {
        let area = TileNumber { level, x, y }.area();
        let found = [area.west, area.south, area.east, area.north];
        for (found, expected) in found.into_iter().zip([west, south, east, north]) {
            assert!(
                (found - expected).abs() < 1e-6,
                "{level}/{x}/{y}: {found} instead of {expected}"
            );
        }
    }
}

#[test]
fn a_basemap_is_drawn_in_another_coordinate_system_as_gdalwarp_draws_its_tiles() {
    let basemap = Basemap::new(service(), &Crs::from_epsg(32631).unwrap()).unwrap();
    let (width, height) = (400, 300);
    let level = basemap.level(SURVEY, width, height).unwrap();
    // Pixels of 5 m on the ground are 7.1 m in Web Mercator here: level 15 has pixels of 4.8 m.
    assert_eq!(level, 15);
    let needed = basemap.needed(SURVEY, width, height, level);
    assert!((2..=12).contains(&needed.len()), "{needed:?}");
    assert!(
        needed.contains(&TileNumber {
            level: 15,
            x: 16_679,
            y: 11_803
        }),
        "the tile of 44.876 N 3.25 E"
    );
    let drawn = basemap
        .draw(SURVEY, width, height, level, &tiles_of(&needed))
        .unwrap();

    // The same tiles as one GeoTIFF in Web Mercator, warped by GDAL, which converts every pixel exactly with `-et 0`.
    let folder = tempfile::tempdir().unwrap();
    let mosaic = folder.path().join("mosaic.tif");
    let first = needed.iter().map(|tile| (tile.x, tile.y)).min().unwrap();
    let columns = needed
        .iter()
        .map(|tile| tile.x - first.0 + 1)
        .max()
        .unwrap() as usize;
    let rows = needed.iter().map(|tile| tile.y).max().unwrap() as usize
        - needed.iter().map(|tile| tile.y).min().unwrap() as usize
        + 1;
    let top = needed.iter().map(|tile| tile.y).min().unwrap();
    let corner = TileNumber {
        level,
        x: first.0,
        y: top,
    }
    .area();
    let pixel = 2.0 * HALF / (256.0 * f64::from(1_u32 << level));
    test_files::write_rgba(
        &mosaic,
        (columns * 256, rows * 256),
        [corner.west, pixel, 0.0, corner.north, 0.0, -pixel],
        3857,
        |column, row| {
            let (x, y) = (first.0 + (column / 256) as u32, top + (row / 256) as u32);
            tile_colour(level, x, y, column % 256, row % 256)
        },
    );
    let bounds = [SURVEY.west, SURVEY.south, SURVEY.east, SURVEY.north].map(|it| it.to_string());
    let reference = test_files::gdalwarp(
        &mosaic,
        &[
            "-t_srs",
            "EPSG:32631",
            "-te",
            &bounds[0],
            &bounds[1],
            &bounds[2],
            &bounds[3],
            "-ts",
            "400",
            "300",
            "-r",
            "near",
            "-et",
            "0",
        ],
    );
    assert_eq!(reference.size, (width, height));
    let mut different = 0;
    for at in 0..width * height {
        let ours = &drawn.rgba[at * 4..at * 4 + 4];
        let theirs: Vec<u8> = (0..4).map(|band| reference.bands[band][at] as u8).collect();
        // Next to the edge of a tile pixel, a point between those converted exactly may land on its neighbour.
        let is_near = (0..3).all(|channel| ours[channel].abs_diff(theirs[channel]) <= 1)
            || ours[2] != theirs[2];
        if ours != theirs.as_slice() {
            different += 1;
            assert!(is_near, "pixel {at}: {ours:?} instead of {theirs:?}");
        }
    }
    assert!(
        different * 1000 < width * height,
        "{different} pixels differ"
    );
}

#[test]
fn where_a_tile_has_not_arrived_a_coarser_one_is_enlarged_and_otherwise_nothing_shows() {
    let basemap = Basemap::new(service(), &Crs::from_epsg(32631).unwrap()).unwrap();
    let (width, height) = (400, 300);
    let level = basemap.level(SURVEY, width, height).unwrap();
    let coarser: Vec<TileNumber> = basemap.needed(SURVEY, width, height, level - 2);
    let from_coarser = basemap
        .draw(SURVEY, width, height, level, &tiles_of(&coarser))
        .unwrap();
    let at_coarser = basemap
        .draw(SURVEY, width, height, level - 2, &tiles_of(&coarser))
        .unwrap();
    assert_eq!(from_coarser, at_coarser);
    let nothing = basemap
        .draw(SURVEY, width, height, level, &Tiles::default())
        .unwrap();
    assert!(nothing.rgba.iter().all(|&byte| byte == 0));
    // A tile that the service does not have is see-through, and no coarser one shows there.
    let mut without = tiles_of(&coarser);
    for &number in &basemap.needed(SURVEY, width, height, level) {
        without.insert(number, None);
    }
    let see_through = basemap
        .draw(SURVEY, width, height, level, &without)
        .unwrap();
    assert!(see_through.rgba.iter().all(|&byte| byte == 0));
}

#[test]
fn a_large_picture_takes_coarser_tiles_than_downloading_an_area_in_bulk() {
    let mercator = Crs::from_epsg(3857).unwrap();
    let basemap = Basemap::new(service(), &mercator).unwrap();
    let world = Area {
        west: -HALF,
        south: -HALF,
        east: HALF,
        north: HALF,
    };
    // At its own pixels this would need level 6, with 4,096 tiles.
    let level = basemap.level(world, 10_000, 10_000).unwrap();
    let needed = basemap.needed(world, 10_000, 10_000, level);
    assert_eq!(level, 4);
    assert!(needed.len() <= MOST_TILES, "{}", needed.len());
    // A finer service never gives finer tiles than it has.
    let coarse = Service::own("Coarse", "https://a.org/{z}/{x}/{y}.png", 2, "").unwrap();
    let basemap = Basemap::new(coarse, &mercator).unwrap();
    assert_eq!(basemap.level(world, 10_000, 10_000), Some(2));
}

#[test]
fn across_the_180th_meridian_only_the_tiles_on_either_side_are_needed() {
    // Mercator centred on 150 degrees east: 400 km on each side of the 180th meridian, which lies 30 degrees east of the
    // middle, near the equator.
    let pacific = Crs::from_epsg(3832).unwrap();
    let basemap = Basemap::new(service(), &pacific).unwrap();
    let area = Area {
        west: 2_939_585.0,
        south: -200_000.0,
        east: 3_739_585.0,
        north: 200_000.0,
    };
    let level = basemap.level(area, 400, 200).unwrap();
    let needed = basemap.needed(area, 400, 200, level);
    let count = 1_u32 << level;
    let columns: Vec<u32> = needed.iter().map(|tile| tile.x).collect();
    assert!(
        columns.iter().any(|&x| x < 4) && columns.iter().any(|&x| x >= count - 4),
        "{columns:?}"
    );
    assert!(
        columns.iter().all(|&x| x < 4 || x >= count - 4),
        "{columns:?}"
    );
    let drawn = basemap
        .draw(area, 400, 200, level, &tiles_of(&needed))
        .unwrap();
    let opaque = drawn.rgba.chunks(4).filter(|pixel| pixel[3] == 255).count();
    assert_eq!(opaque, 400 * 200, "there is no gap at the meridian");
}

#[test]
fn near_the_poles_where_there_are_no_tiles_nothing_is_drawn() {
    // Polar stereographic north, 2,000 km around the pole.
    let polar = Crs::from_epsg(3413).unwrap();
    let basemap = Basemap::new(service(), &polar).unwrap();
    let area = Area {
        west: -2_000_000.0,
        south: -2_000_000.0,
        east: 2_000_000.0,
        north: 2_000_000.0,
    };
    let level = basemap.level(area, 300, 300).unwrap();
    let needed = basemap.needed(area, 300, 300, level);
    assert!(
        !needed.is_empty() && needed.len() <= MOST_TILES,
        "{}",
        needed.len()
    );
    let count = 1_u32 << level;
    assert!(
        needed.iter().all(|tile| tile.x < count && tile.y < count),
        "tiles beyond 85 degrees are asked for: {needed:?}"
    );
    let drawn = basemap
        .draw(area, 300, 300, level, &tiles_of(&needed))
        .unwrap();
    let middle = (150 * 300 + 150) * 4;
    assert_eq!(drawn.rgba[middle + 3], 0, "the pole lies beyond 85 degrees");
    let corner = 4 * 3;
    assert_eq!(drawn.rgba[corner + 3], 255, "72 degrees north has tiles");
}

/// Places on screens of 800 x 500 pixels: the system, the middle and the size of a pixel.
const SCREENS: [(u32, (f64, f64), f64); 5] = [
    (32631, (520_000.0, 4_969_000.0), 7.0),
    (3857, (250_000.0, 5_600_000.0), 40.0),
    // Around the 180th meridian.
    (3832, (3_339_585.0, 0.0), 900.0),
    (4326, (10.0, 60.0), 0.001),
    // 72 degrees north in polar stereographic, where north is not up.
    (3413, (1_400_000.0, 1_300_000.0), 300.0),
];

#[test]
fn on_a_screen_the_tiles_lie_side_by_side_where_proj_puts_them() {
    let mercator = Crs::from_epsg(3857).unwrap();
    for (epsg, (x, y), pixel) in SCREENS {
        let map = Crs::from_epsg(epsg).unwrap();
        let basemap = Basemap::new(service(), &map).unwrap();
        let area = Area {
            west: x - 400.0 * pixel,
            east: x + 400.0 * pixel,
            south: y - 250.0 * pixel,
            north: y + 250.0 * pixel,
        };
        let level = basemap.screen_level(area, 800, 500).unwrap();
        let pieces = basemap.pieces(area, 800, 500, level);

        // As large together as the cells of 32 pixels that cover the screen: no gaps, and none over each other.
        let size = |[a, b, c]: [(f64, f64); 3]| {
            ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)).abs() / 2.0
        };
        let covered: f64 = (pieces.iter())
            .map(|piece| size(piece.corners.map(|corner| corner.at)))
            .sum();
        assert!(
            (covered - 800.0 * 512.0).abs() < 1e-3,
            "EPSG:{epsg}: {covered}"
        );

        let corners: Vec<_> = (pieces.iter())
            .flat_map(|piece| piece.corners.map(|corner| (piece.tile, corner)))
            .collect();
        let on_map: Vec<_> = (corners.iter())
            .map(|(_, corner)| {
                (
                    area.west + corner.at.0 * pixel,
                    area.north - corner.at.1 * pixel,
                )
            })
            .collect();
        let expected = geotiffy_core::convert_points(&map, &mercator, &on_map).unwrap();
        for ((tile, corner), expected) in corners.iter().zip(expected) {
            let (tile_area, expected) = (tile.area(), expected.unwrap());
            let x = tile_area.west + corner.in_tile.0 * tile_area.width();
            let y = tile_area.north - corner.in_tile.1 * tile_area.height();
            let world = 2.0 * std::f64::consts::PI * 6_378_137.0;
            let aside = (x - expected.0).rem_euclid(world);
            let off = aside.min(world - aside).hypot(y - expected.1) / tile_area.width() * 256.0;
            assert!(
                off < 0.5,
                "EPSG:{epsg}: {off} pixels off at {:?}",
                corner.at
            );
        }
    }
}

#[test]
fn on_a_screen_tiles_are_shown_at_the_size_closest_to_their_own() {
    let mercator = Crs::from_epsg(3857).unwrap();
    let basemap = Basemap::new(service(), &mercator).unwrap();
    // The size of a pixel of level 12.
    let own = 2.0 * std::f64::consts::PI * 6_378_137.0 / (256.0 * 4096.0);
    for (times, level) in [
        (1.0, 12),
        (1.4, 12),
        (1.45, 11),
        (0.72, 12),
        (0.69, 13),
        (1e-4, 19),
    ] {
        let pixel = own * times;
        let area = Area {
            west: 250_000.0,
            east: 250_000.0 + 800.0 * pixel,
            south: 5_600_000.0,
            north: 5_600_000.0 + 500.0 * pixel,
        };
        assert_eq!(basemap.screen_level(area, 800, 500), Some(level), "{times}");
    }
}

/// The bounds of EPSG:32631 are those that the EPSG registry gives.
#[test]
fn a_coordinate_system_says_what_it_is_made_for() {
    let close = |epsg: u32, [west, south, east, north]: [f64; 4], within: f64| {
        let extent = Crs::from_epsg(epsg).unwrap().extent().unwrap();
        let off = [
            extent.west - west,
            extent.south - south,
            extent.east - east,
            extent.north - north,
        ];
        assert!(
            off.iter().all(|off| off.abs() < within),
            "{epsg}: {extent:?}"
        );
    };
    let half = std::f64::consts::PI * 6_378_137.0;
    // The registry rounds its latitudes to 85.06 degrees.
    close(3857, [-half, -half, half, half], 12_000.0);
    close(32631, [166_021.44, 0.0, 833_978.56, 9_329_005.18], 0.01);
    close(4326, [-180.0, -90.0, 180.0, 90.0], 1e-9);
    // It reaches over the 180th meridian. The numbers are those of pyproj, for points as many as here.
    let pacific = [
        -5_711_803.073,
        -8_362_698.549,
        15_807_367.693,
        10_023_392.492,
    ];
    close(3832, pacific, 0.01);
}
