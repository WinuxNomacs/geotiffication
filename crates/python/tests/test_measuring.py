"""The tools that find numbers, against numpy and geometry."""

import math

import numpy as np
import pytest
from conftest import write_polygons

import geotiffy

WEST, NORTH = 500000, 4983000

GROUND = 1 / 0.9996**2
"""Square metres on the ground for each one on the map, in the middle of a UTM zone."""


@pytest.fixture
def scaled(tmp_path):
    """Whole numbers that stand for themselves times -0.5 plus 100, with a pixel that holds no data."""
    path = tmp_path / "scaled.tif"
    stored = np.random.default_rng(1).integers(0, 50, (80, 90), "int16")
    stored[5, 5] = -1
    geotiffy.write(path, stored, nodata=-1, scale=-0.5, offset=100)
    return path


def box(left, top, right, bottom):
    """The corners of a rectangle of pixels in `hills`."""
    west, east = WEST + 10 * left, WEST + 10 * right
    north, south = NORTH - 5 * top, NORTH - 5 * bottom
    return [(west, north), (east, north), (east, south), (west, south)]


def test_statistics_are_those_of_numpy(hills, heights, scaled):
    found = geotiffy.open(hills).stats()
    assert (found.pixels, found.pixels_with_data) == (60000, 60000 - 800)
    assert (found.lowest, found.highest) == (np.nanmin(heights), np.nanmax(heights))
    assert found.mean == pytest.approx(np.nanmean(heights.astype("f8")), rel=1e-12)
    assert found.standard_deviation == pytest.approx(np.nanstd(heights.astype("f8")), rel=1e-12)
    raster = geotiffy.open(scaled)
    for raw, values in [(False, raster.read()), (True, raster.read(raw=True).astype("f8"))]:
        values = np.where(raster.read(raw=True) == -1, np.nan, values)
        found = raster.stats(raw=raw)
        assert (found.lowest, found.highest) == (np.nanmin(values), np.nanmax(values))
        assert found.mean == pytest.approx(np.nanmean(values), rel=1e-12)
        assert found.standard_deviation == pytest.approx(np.nanstd(values), rel=1e-12)


def test_bands_without_data_have_no_statistics(tmp_path):
    geotiffy.write(tmp_path / "empty.tif", np.full((5, 5), np.nan, "float32"))
    raster = geotiffy.open(tmp_path / "empty.tif")
    assert raster.stats() == geotiffy.Stats(25, 0, None, None, None, None)
    assert raster.histogram() is None
    assert len(raster.count_values().values) == 0


def test_histograms_are_those_of_numpy(hills, heights, scaled):
    raster = geotiffy.open(hills)
    values = heights[~np.isnan(heights)].astype("f8")
    assert len(raster.histogram().pixels) == 256
    for steps, limits in [(256, None), (7, None), (10, (100, 200))]:
        pixels, edges = np.histogram(values, steps, limits)
        found = raster.histogram(steps, range=limits)
        assert np.array_equal(found.pixels, pixels), steps
        assert np.allclose(found.edges, edges, rtol=1e-12)
    # The scale turns the order round. No value lies on an edge, where that would make a difference.
    raster = geotiffy.open(scaled)
    meant = raster.read()[~np.isnan(raster.read())]
    for raw, limits, values in [(False, (80.1, 95.1), meant), (True, (9.5, 39.5), (meant - 100) / -0.5)]:
        pixels, edges = np.histogram(values, 10, limits)
        found = raster.histogram(10, range=limits, raw=raw)
        assert np.array_equal(found.pixels, pixels) and np.allclose(found.edges, edges)
    with pytest.raises(ValueError, match="lower one"):
        raster.histogram(range=(2, 1))
    with pytest.raises(ValueError, match="two numbers, and not 3"):
        raster.histogram(range=(1, 2, 3))
    with pytest.raises(geotiffy.Error, match="65536"):
        raster.histogram(70_000)


def test_every_value_is_counted_with_its_ground(hills, heights, scaled):
    raster = geotiffy.open(hills)
    values, pixels = np.unique(heights[~np.isnan(heights)], return_counts=True)
    found = raster.count_values()
    assert np.array_equal(found.values, values) and np.array_equal(found.pixels, pixels)
    assert found.in_metres
    assert np.allclose(found.areas, pixels * 50 * GROUND, rtol=1e-5)
    raster = geotiffy.open(scaled)
    for raw in [False, True]:
        values = raster.read(raw=raw)[raster.read(raw=True) != -1]
        found = raster.count_values(raw=raw)
        assert np.array_equal(found.values, np.unique(values)) and not found.in_metres
        assert np.array_equal(found.pixels, np.unique(values, return_counts=True)[1])


def test_a_profile_has_the_values_along_its_line(hills, heights):
    raster = geotiffy.open(hills)
    # Along the middle of row 30, through the hole, and out of the raster.
    y = NORTH - 5 * 30.5
    along = raster.profile([(WEST + 5, y), (WEST + 3200, y)])
    columns = np.floor((along.xs - WEST) / 10).astype(int)
    inside = columns < 300
    assert not inside.all() and np.isnan(along.values[~inside]).all()
    assert np.array_equal(along.values[inside], heights[30, columns[inside]], equal_nan=True)
    assert set(columns[inside]) == set(range(300))
    assert along.in_metres and along.distances[0] == 0
    assert along.distances[-1] == pytest.approx(3195 * math.sqrt(GROUND), rel=1e-5)
    assert np.allclose(along.ys, y)
    degrees = raster.profile([(3.001, 44.995), (3.02, 44.995)], crs=4326)
    place = len(degrees.xs) // 2
    expected = raster.at(degrees.xs[place], degrees.ys[place], crs=4326)
    assert degrees.values[place] == expected.values[0] and degrees.ys[place] == 44.995
    # Along a parallel of the ellipsoid, which is hardly longer than the shortest way.
    latitude = math.radians(44.995)
    radius = 6378137 * math.cos(latitude) / math.sqrt(1 - 0.00669438 * math.sin(latitude) ** 2)
    assert degrees.distances[-1] == pytest.approx(math.radians(0.019) * radius, rel=1e-6)
    for line in [[], [(1, 2)], [(1, 2), (3, math.nan)], [(1, 2, 3), (1, 2, 3)]]:
        with pytest.raises(ValueError):
            raster.profile(line)


def test_zones_sum_up_what_lies_in_polygons(hills, heights, tmp_path):
    write_polygons(
        tmp_path / "fields.geojson",
        {"name": "low", "corners": box(10, 10, 60, 40)},
        {"name": "hole", "corners": box(60, 22, 80, 38)},
        {"name": "edge", "corners": box(290, 100, 310, 110)},
    )
    raster = geotiffy.open(hills)
    low, hole, edge = raster.zones(tmp_path / "fields.geojson", name="name")
    values = heights[10:40, 10:60].astype("f8")
    data = values[~np.isnan(values)]
    assert (low.name, low.pixels, low.sum) == ("low", data.size, data.sum())
    assert (low.lowest, low.highest) == (data.min(), data.max())
    assert (low.mean, low.standard_deviation) == (pytest.approx(data.mean()), pytest.approx(data.std()))
    assert low.in_metres and low.area == pytest.approx(data.size * 50 * GROUND, rel=1e-5)
    assert low.area_without_data == pytest.approx((values.size - data.size) * 50 * GROUND, rel=1e-5)
    assert (hole.pixels, hole.sum, hole.mean, hole.lowest) == (0, 0, None, None)
    assert edge.pixels == 100 and edge.area_without_data == pytest.approx(edge.area, rel=1e-4)
    assert [zone.name for zone in raster.zones(str(tmp_path / "fields.geojson"))] == ["1", "2", "3"]
    with pytest.raises(geotiffy.Error, match="owner"):
        raster.zones(tmp_path / "fields.geojson", name="owner")


def test_zones_can_be_the_values_of_another_raster(hills, heights, tmp_path):
    raster = geotiffy.open(hills)
    classes = np.zeros((2, 200, 300), "uint8")
    classes[1, :, 100:] = 4
    geotiffy.write(tmp_path / "classes.tif", classes, like=raster)
    both = geotiffy.open(tmp_path / "classes.tif")
    left, right = raster.zones(zones=both, zones_band=2)
    assert (left.name, right.name) == (0, 4)
    assert left.pixels == 200 * 100 - 800 and right.sum == heights[:, 100:].astype("f8").sum()
    assert left.most_common is None
    [only] = both.zones(zones=tmp_path / "classes.tif")
    assert (only.name, only.most_common) == (0, 0)
    [_, second] = both.zones(zones=both, zones_band=2, band=2)
    assert (second.mean, second.most_common) == (4, 4)
    for options in [
        {},
        {"polygons": "a.geojson", "zones": hills},
        {"zones": hills, "name": "x"},
        {"polygons": "a.geojson", "zones_band": 1},
    ]:
        with pytest.raises(ValueError):
            raster.zones(**options)


def test_volumes_are_those_of_a_box(tmp_path):
    """A box of 10 x 20 pixels, 3 m high, on level ground at 50 m, with a pit of 2 x 2 pixels, 1 m deep."""
    surface = np.full((60, 80), 50, "float32")
    surface[20:40, 30:40] = 53
    surface[5:7, 5:7] = 49
    place = {"crs": 32631, "bounds": (WEST, NORTH - 60, WEST + 80, NORTH)}
    geotiffy.write(tmp_path / "surface.tif", surface, units="m", **place)
    geotiffy.write(tmp_path / "ground.tif", np.stack([surface * 0, surface * 0 + 50]), **place)
    raster = geotiffy.open(tmp_path / "surface.tif")
    box, pit = pytest.approx(600 * GROUND, rel=1e-5), pytest.approx(4 * GROUND, rel=1e-5)

    everything = raster.volume(50)
    assert (everything.above, everything.below, everything.name) == (box, pit, None)
    assert everything.net == everything.above - everything.below and everything.in_metres
    assert everything.area == pytest.approx(4800 * GROUND, rel=1e-5)
    assert everything.base == (50, 50) and everything.outline_with_data is None
    assert raster.volume(51).below > 4000
    assert raster.volume(against=tmp_path / "ground.tif", against_band=2).above == box
    assert raster.volume(against=geotiffy.open(tmp_path / "ground.tif")).below == 0
    with pytest.raises(ValueError, match="against_band"):
        raster.volume(50, against_band=1)

    outline = [(WEST + 25, NORTH - 15), (WEST + 45, NORTH - 15), (WEST + 45, NORTH - 45), (WEST + 25, NORTH - 45)]
    for base in ["plane", "lowest", "mean"]:
        found = raster.volume(base=base, outline=outline)
        assert (found.above, found.below) == (box, pytest.approx(0, abs=1e-6)), base
        assert found.outline_with_data == 1 and found.area == box and found.name is None
    degrees = [(2.9999, 45.0005), (3.0002, 45.0005), (3.0002, 44.9), (2.9999, 44.9)]
    assert raster.volume(50, outline=degrees, outline_crs=4326).area_without_data > 0

    pit_outline = [(WEST + 3, NORTH - 3), (WEST + 9, NORTH - 3), (WEST + 9, NORTH - 9), (WEST + 3, NORTH - 9)]
    features = {"name": "heap", "corners": outline}, {"name": "pit", "corners": pit_outline}
    write_polygons(tmp_path / "places.geojson", *features)
    heap, hole = raster.volumes(tmp_path / "places.geojson", base="mean", name="name")
    assert (heap.name, heap.above, hole.name, hole.below) == ("heap", box, "pit", pit)
    assert [it.name for it in raster.volumes(tmp_path / "places.geojson", 50)] == ["1", "2"]


def test_each_base_follows_from_the_outline_in_its_own_way(hills, heights):
    """On an even slope the tilted plane is the ground itself, and as much lies above the mean as is missing below it."""
    raster = geotiffy.open(hills)
    outline = box(100, 60, 200, 160)
    plane, lowest, mean = (raster.volume(base=base, outline=outline) for base in ("plane", "lowest", "mean"))
    inside = heights[60:160, 100:200]
    ground = 10_000 * 50 * GROUND
    assert plane.above + plane.below < ground * 0.01 and plane.base[1] > plane.base[0] + 200
    assert lowest.base[0] == lowest.base[1] == pytest.approx(inside.min(), abs=3)
    assert lowest.above == pytest.approx((inside.mean() - lowest.base[0]) * ground, rel=1e-3)
    assert mean.base[0] == pytest.approx(inside.mean(), abs=3)
    assert mean.above == pytest.approx(mean.below, rel=0.1) and mean.above > ground * 10


def test_bases_that_make_no_sense_are_refused(hills):
    raster = geotiffy.open(hills)
    corners = box(0, 0, 5, 5)
    for options in [
        {},
        {"level": 5, "base": "mean", "outline": corners},
        {"base": "mean"},
        {"level": 5, "outline_crs": 4326},
        {"level": 5, "outline": corners[:2]},
        {"base": "highest", "outline": corners},
    ]:
        with pytest.raises(ValueError):
            raster.volume(**options)
    with pytest.raises(ValueError, match="one of level"):
        raster.volumes("places.geojson")


def test_damage_is_listed_and_no_error(hills):
    raster = geotiffy.open(hills)
    check = raster.validate()
    assert (check.blocks, check.damaged, check.damage) == (2, 0, [])
    raster.close()
    content = bytearray(hills.read_bytes())
    place = len(content) * 3 // 4
    content[place : place + 8] = bytes(8)
    hills.write_bytes(content)
    check = geotiffy.open(hills).validate()
    assert (check.blocks, check.damaged) == (2, 1)
    [damage] = check.damage
    assert (damage.band, damage.overview, damage.in_mask) == (1, 0, False)
    assert damage.window.column == 256 and damage.message


def test_numbers_come_while_threads_share_the_raster(hills, heights):
    """Another raster that a tool needs is opened again, so that two tools never wait for each other's."""
    from concurrent.futures import ThreadPoolExecutor

    one, other = geotiffy.open(hills), geotiffy.open(hills)
    with ThreadPoolExecutor(8) as threads:
        pairs = [(one, other), (other, one)] * 10
        work = [threads.submit(lambda a, b: a.volume(against=b).net, *pair) for pair in pairs]
        assert [it.result(timeout=60) for it in work] == [0] * 20


def test_files_are_compared_by_their_values(tmp_path):
    old = np.full((4, 5), 10, "float32")
    old[0, 0] = np.nan
    new = old.copy()
    new[2, 3], new[1, 1], new[0, 1] = 12, 10.01, np.nan
    place = {"crs": 32631, "bounds": (WEST, NORTH - 4, WEST + 5, NORTH), "nodata": np.nan}
    geotiffy.write(tmp_path / "old.tif", old, **place)
    geotiffy.write(tmp_path / "new.tif", new, **place)
    raster = geotiffy.open(tmp_path / "old.tif")

    found = raster.compare(tmp_path / "new.tif", 0.02)
    assert (found.same, found.same_size, found.same_place, found.same_crs, found.same_number_of_bands) == (
        (False,) + (True,) * 4
    )
    assert found.obstacle is None and not found.resampled
    [band] = found.bands
    assert (band.pixels, band.different, band.only_first, band.only_second, band.same) == (18, 1, 1, 0, False)
    less = (new.astype("float64") - old)[~np.isnan(new)]
    assert band.mean == pytest.approx(less.mean()) and band.root_mean_square == pytest.approx(np.sqrt((less**2).mean()))
    assert band.largest == geotiffy.LargestDifference(2, 3, 2, WEST + 3.5, NORTH - 2.5)
    with pytest.raises(TypeError, match="same"):
        bool(found)

    itself = raster.compare(raster)
    assert itself.same and itself.bands[0].largest is None
    with raster.edit() as edit:
        edit.set(11, pixel=(0, 0))
        assert raster.compare(edit.view()).bands[0].only_second == 1
        edit.undo()
    geotiffy.write(tmp_path / "far.tif", old, **{**place, "bounds": (WEST + 100, NORTH, WEST + 105, NORTH + 4)})
    apart = raster.compare(tmp_path / "far.tif")
    assert not apart.same and apart.bands == [] and "overlap" in apart.obstacle
    with pytest.raises(geotiffy.Error, match="tolerance"):
        raster.compare(raster, -1)
