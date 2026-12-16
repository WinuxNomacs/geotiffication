"""The tools that make files, against numpy and geometry. How well each does its work is tested in the engine; here it counts that
every option reaches it.
"""

import json
import math
import warnings

import numpy as np
import pytest
from conftest import names, write_polygons

import geotiffy

WEST, NORTH = 500000, 4983000


def same(path, expected):
    return np.array_equal(geotiffy.open(path).read(), expected, equal_nan=True)


@pytest.fixture
def classes(tmp_path):
    """Two classes, with a speck of three pixels, two of which lie in line and the third at their corner."""
    path = tmp_path / "classes.tif"
    values = np.full((40, 60), 1, "uint8")
    values[:, 30:] = 2
    values[10, 10:12] = 7
    values[11, 12] = 7
    geotiffy.write(path, values)
    return path


def test_a_part_is_kept_by_an_area(hills, heights, tmp_path):
    raster = geotiffy.open(hills)
    raster.convert(tmp_path / "part.tif", area=(WEST + 400, NORTH - 300, WEST + 1400, NORTH - 50))
    assert same(tmp_path / "part.tif", heights[10:60, 40:140])
    # The same place in degrees. Whole pixels are kept, so a little more than was asked for.
    raster.convert(tmp_path / "degrees.tif", area=(3.005, 44.997, 3.02, 44.999), area_crs=4326)
    part = geotiffy.open(tmp_path / "degrees.tif")
    middle = raster.at(3.0125, 44.998, crs=4326)
    found = part.at(3.0125, 44.998, crs=4326)
    assert found.values == middle.values and part.width < 130
    assert part.at(3.0045, 44.998, crs=4326) is None


def test_a_part_is_kept_by_polygons(hills, heights, tmp_path):
    corners = [(WEST + 1000, NORTH - 100), (WEST + 1500, NORTH - 100), (WEST + 1000, NORTH - 600)]
    write_polygons(tmp_path / "corner.geojson", {"name": "one", "corners": corners})
    geotiffy.open(hills).convert(tmp_path / "part.tif", polygons=tmp_path / "corner.geojson")
    rows, columns = np.mgrid[0:200, 0:300] + 0.5
    inside = (columns > 100) & (rows > 20) & ((columns - 100) * 10 + (rows - 20) * 5 < 500)
    expected = np.where(inside, heights, np.nan)[20:120, 100:150]
    part = geotiffy.open(tmp_path / "part.tif")
    assert part.bounds == (WEST + 1000, NORTH - 600, WEST + 1500, NORTH - 100)
    # On the long side of the triangle lie middles of pixels, which can count or not.
    difference = part.read() != expected
    difference &= ~(np.isnan(part.read()) & np.isnan(expected))
    on_the_side = ((columns - 100) * 10 + (rows - 20) * 5 == 500)[20:120, 100:150]
    assert not (difference & ~on_the_side).any()


def test_pixels_change_their_size_by_the_chosen_rule(hills, heights, tmp_path):
    raster = geotiffy.open(hills)
    blocks = heights[40:200, :].reshape(40, 4, 150, 2)
    for resampling, expected in [
        (None, blocks.mean(axis=(1, 3))),
        ("average", blocks.mean(axis=(1, 3))),
        ("nearest", None),
    ]:
        path = tmp_path / f"{resampling}.tif"
        area = (WEST, NORTH - 1000, WEST + 3000, NORTH - 200)
        raster.convert(path, area=area, pixel_size=20, resampling=resampling)
        large = geotiffy.open(path)
        assert large.pixel_size == (20, 20)
        if expected is not None:
            assert np.allclose(large.read(), expected, atol=1e-4)
        else:
            chosen = large.read()[:, :, None, None]
            assert (chosen == blocks.transpose(0, 2, 1, 3)).any(axis=(2, 3)).all()


def test_each_rule_for_new_pixels_is_the_one_that_was_named(tmp_path):
    """Seen at an edge between two values, and on larger pixels of which three quarters have one value."""
    edge = np.zeros((20, 20), "float32")
    edge[:, 10:] = 100
    place = {"crs": 32631, "bounds": (WEST, NORTH - 20, WEST + 20, NORTH)}
    geotiffy.write(tmp_path / "edge.tif", edge, **place)
    most = np.tile(np.array([[1, 5], [1, 1]], "uint8"), (10, 10))
    geotiffy.write(tmp_path / "most.tif", most, **place)

    def result(name, size, resampling):
        geotiffy.open(tmp_path / name).convert(
            tmp_path / "result.tif", pixel_size=size, resampling=resampling, overwrite=True
        )
        return geotiffy.open(tmp_path / "result.tif").read()

    assert set(np.unique(result("edge.tif", 0.4, "nearest"))) == {0, 100}
    smooth = result("edge.tif", 0.4, "bilinear")
    assert len(np.unique(smooth)) > 2 and (smooth.min(), smooth.max()) == (0, 100)
    assert result("edge.tif", 0.4, "cubic").max() > 101
    assert (result("most.tif", 2, "most-common") == 1).all()
    assert (result("most.tif", 2, "average") == 2).all()


def test_another_coordinate_system_comes_with_a_warning_when_places_can_be_off(hills, tmp_path):
    raster = geotiffy.open(hills)
    with pytest.warns(geotiffy.InexactConversion, match="off by") as told:
        raster.convert(tmp_path / "etrs.tif", crs=25831)
    # It names the line of the script, and not one of the package.
    assert told[0].filename == __file__
    assert geotiffy.open(tmp_path / "etrs.tif").crs.epsg == 25831
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        raster.convert(tmp_path / "degrees.tif", crs="EPSG:4326")
        raster.convert(tmp_path / "same.tif")
        geotiffy.calculate("A", [hills], tmp_path / "also.tif")
    for tool in [
        lambda: raster.terrain("slope", tmp_path / "slope.tif", crs=25831),
        lambda: geotiffy.merge([hills, hills], tmp_path / "merged.tif", crs=25831),
        lambda: geotiffy.calculate("A", [hills], tmp_path / "more.tif", crs=25831),
    ]:
        with pytest.warns(geotiffy.InexactConversion, match="off by") as told:
            tool()
        assert told[0].filename == __file__
    place = (3.01, 44.995)
    near = geotiffy.open(tmp_path / "degrees.tif").at(*place).values[0]
    # Within a pixel, which is 0.75 m to the east and 1.75 m to the south.
    assert near == pytest.approx(raster.at(*place, crs=4326).values[0], abs=2.5)


def test_bands_are_chosen_and_put_in_order(tmp_path):
    pixels = np.arange(3 * 4 * 5, dtype="uint8").reshape(3, 4, 5)
    geotiffy.write(tmp_path / "three.tif", pixels)
    geotiffy.open(tmp_path / "three.tif").convert(tmp_path / "two.tif", bands=[3, 1])
    assert np.array_equal(geotiffy.open(tmp_path / "two.tif").read(None), pixels[[2, 0]])
    for bands, message in [([4], "no band 4"), ([], "no band is asked for")]:
        with pytest.raises(ValueError, match=message):
            geotiffy.open(tmp_path / "three.tif").convert(tmp_path / "no.tif", bands=bands)
    geotiffy.write(tmp_path / "placed.tif", pixels, crs=32631, bounds=(500000, 4999960, 500050, 5000000))
    sources = [tmp_path / "placed.tif"] * 2
    geotiffy.merge(sources, tmp_path / "merged.tif", bands=[2])
    assert np.array_equal(geotiffy.open(tmp_path / "merged.tif").read(None), pixels[[1]])
    with pytest.raises(ValueError, match="no band is asked for"):
        geotiffy.merge(sources, tmp_path / "no.tif", bands=[])


def test_every_tool_takes_the_band_that_was_named(hills, heights, tmp_path):
    """It gives the same as for a file that holds nothing else."""
    other = np.where(np.isnan(heights), 7, np.round(heights[::-1] / 60))
    other[100, 100:102] = 50
    other[150, 200] = np.nan
    raster = geotiffy.open(hills)
    geotiffy.write(tmp_path / "both.tif", np.stack([heights, other]).astype("float32"), like=raster)
    geotiffy.write(tmp_path / "alone.tif", other.astype("float32"), like=raster)
    both, alone = geotiffy.open(tmp_path / "both.tif"), geotiffy.open(tmp_path / "alone.tif")
    for name, tool in {
        "reclassify": lambda it, path, band: it.reclassify(path, [(None, 4, 1)], band=band),
        "sieve": lambda it, path, band: it.sieve(path, 3, band=band, dtype="uint8", fit="cut-off"),
        "terrain": lambda it, path, band: it.terrain("roughness", path, band=band),
        "fill": lambda it, path, band: it.fill(path, bands=[band]),
    }.items():
        if name == "sieve":
            # It takes whole numbers alone.
            whole = np.nan_to_num(np.stack([heights, other])).astype("int16")
            geotiffy.write(tmp_path / "whole.tif", whole)
            geotiffy.write(tmp_path / "one.tif", whole[1])
            two, one = geotiffy.open(tmp_path / "whole.tif"), geotiffy.open(tmp_path / "one.tif")
        else:
            two, one = both, alone
        tool(two, tmp_path / f"{name}2.tif", 2)
        tool(one, tmp_path / f"{name}1.tif", 1)
        found, expected = (geotiffy.open(tmp_path / f"{name}{number}.tif").read(None) for number in (2, 1))
        assert np.array_equal(found, expected, equal_nan=True) and found.std() != 0, name
    assert both.contours(tmp_path / "a.shp", 2, band=2) == alone.contours(tmp_path / "b.shp", 2)
    assert both.stats(2) == alone.stats() != both.stats()
    assert np.array_equal(both.histogram(9, 2).pixels, alone.histogram(9).pixels)
    assert np.array_equal(both.count_values(2).values, alone.count_values().values)
    line = [(WEST, NORTH), (WEST + 3000, NORTH - 1000)]
    assert np.array_equal(both.profile(line, band=2).values, alone.profile(line).values, equal_nan=True)
    assert both.volume(3, band=2) == alone.volume(3) != both.volume(3)
    corners = [(WEST + 100, NORTH - 100), (WEST + 500, NORTH - 100), (WEST + 500, NORTH - 600)]
    write_polygons(tmp_path / "corner.geojson", {"name": "one", "corners": corners})
    places = tmp_path / "corner.geojson"
    assert both.volumes(places, 3, band=2) == alone.volumes(places, 3) != both.volumes(places, 3)


def test_numbers_become_another_kind_as_was_said(hills, heights, tmp_path):
    raster = geotiffy.open(hills)
    assert np.nanmax(heights) > 255
    with pytest.raises(geotiffy.Error, match="35293 values do not fit"):
        raster.convert(tmp_path / "no.tif", dtype="uint8")
    raster.convert(tmp_path / "cut.tif", dtype=np.uint8, fit="cut-off")
    cut = geotiffy.open(tmp_path / "cut.tif")
    assert cut.bands[0].dtype == np.uint8
    data = ~np.isnan(heights)
    assert np.abs(cut.read()[data] - np.clip(heights, 0, 255)[data]).max() <= 1
    raster.convert(tmp_path / "stretched.tif", dtype="uint16", fit="stretch", range=(100, 400))
    stretched = geotiffy.open(tmp_path / "stretched.tif").read()
    assert np.abs(stretched[data] - np.clip(heights, 100, 400)[data]).max() < 0.01
    assert np.isnan(stretched[~data]).all()
    raster.convert(tmp_path / "all.tif", dtype="uint16", fit="stretch")
    assert np.abs(geotiffy.open(tmp_path / "all.tif").read() - heights)[data].max() < 0.01


def test_every_way_to_store_reaches_the_file(hills, heights, tmp_path):
    raster = geotiffy.open(hills)
    for compression, name in [("none", None), ("deflate", "DEFLATE"), ("zstd", "ZSTD")]:
        raster.convert(tmp_path / f"{compression}.tif", compression=compression)
        assert geotiffy.open(tmp_path / f"{compression}.tif").compression == name
    raster.convert(tmp_path / "strips.tif", compression="lzw", layout="strips")
    strips = geotiffy.open(tmp_path / "strips.tif")
    assert (strips.compression, strips.bands[0].block_size[0]) == ("LZW", 300)
    raster.convert(tmp_path / "rounded.tif", compression="lerc", tolerance=0.2)
    difference = np.nanmax(np.abs(geotiffy.open(tmp_path / "rounded.tif").read() - heights))
    assert 0 < difference <= 0.2001
    photo = np.random.default_rng(1).integers(0, 255, (3, 200, 200), "uint8")
    geotiffy.write(tmp_path / "photo.tif", photo)
    for quality in [20, 95]:
        options = {"compression": "jpeg", "quality": quality}
        geotiffy.open(tmp_path / "photo.tif").convert(tmp_path / f"{quality}.tif", **options)
    assert (tmp_path / "20.tif").stat().st_size * 2 < (tmp_path / "95.tif").stat().st_size
    geotiffy.open(tmp_path / "photo.tif").convert(tmp_path / "usual.tif", compression="jpeg")
    geotiffy.open(tmp_path / "photo.tif").convert(tmp_path / "90.tif", compression="jpeg", quality=90)
    assert same(tmp_path / "usual.tif", geotiffy.open(tmp_path / "90.tif").read())
    raster.convert(tmp_path / "cog.tif", layout="cog")
    # What such a file says about itself at its start.
    assert b"LAYOUT=IFDS_BEFORE_DATA" in (tmp_path / "cog.tif").read_bytes()[:200]
    with pytest.raises(geotiffy.Error, match="exists already"):
        raster.convert(tmp_path / "cog.tif")
    raster.convert(tmp_path / "cog.tif", overwrite=True)


def test_gaps_are_filled_as_far_as_was_said(hills, heights, tmp_path):
    raster = geotiffy.open(hills)
    gaps = np.isnan(heights)
    raster.fill(tmp_path / "all.tif")
    raster.fill(tmp_path / "near.tif", distance=3)
    raster.fill(tmp_path / "smooth.tif", smooth=10)
    filled, near, smooth = (geotiffy.open(tmp_path / f"{name}.tif").read() for name in ("all", "near", "smooth"))
    for result in (filled, near, smooth):
        assert np.array_equal(result[~gaps], heights[~gaps])
    assert not np.isnan(filled).any() and not np.isnan(smooth).any()
    assert np.isnan(near[30, 70]) and not np.isnan(near[20, 50])
    assert not np.array_equal(filled, smooth)
    # The ground rises evenly there.
    rows, columns = np.mgrid[0:200, 0:300]
    assert np.abs(filled - (3 * columns + 7 * rows) * 0.25)[gaps].max() < 25


def test_the_last_file_lies_on_top(hills, heights, tmp_path):
    over = np.full((200, 100), 1000, "float32")
    over[:, 50:] = np.nan
    geotiffy.write(tmp_path / "over.tif", over, crs=32631, bounds=(502000, 4982000, 503000, 4983000))
    expected = heights.copy()
    expected[:, 200:250] = 1000
    geotiffy.merge([geotiffy.open(hills), tmp_path / "over.tif"], tmp_path / "both.tif")
    assert same(tmp_path / "both.tif", expected)
    geotiffy.merge([str(tmp_path / "over.tif"), hills], tmp_path / "other.tif")
    assert same(tmp_path / "other.tif", np.where(np.isnan(heights), expected, heights))


def test_files_become_the_bands_of_one(hills, heights, tmp_path):
    geotiffy.write(tmp_path / "twice.tif", heights * 2, like=geotiffy.open(hills))
    geotiffy.stack([hills, tmp_path / "twice.tif"], tmp_path / "both.tif")
    both = geotiffy.open(tmp_path / "both.tif")
    assert np.array_equal(both.read(None), [heights, heights * 2], equal_nan=True)
    geotiffy.stack([hills, tmp_path / "twice.tif"], tmp_path / "turned.tif", bands=[2, 1])
    assert np.array_equal(geotiffy.open(tmp_path / "turned.tif").read(2), heights, equal_nan=True)


def test_a_formula_knows_files_by_order_and_by_name(hills, heights, tmp_path):
    raster = geotiffy.open(hills)
    ground = tmp_path / "the ground.tif"
    geotiffy.write(ground, np.stack([heights - 5, heights * 0 + 2]), like=raster)
    result = tmp_path / "result.tif"
    expected = heights - (heights - 5) * 2
    for formula, sources in [
        ("A - B * B@2", [raster, ground]),
        ('hills - "the ground" * "the ground@2"', [hills, str(ground)]),
        ("surface - low * low@2", {"low": ground, "surface": raster}),
        ("b - A * A@2", {"a": ground, "b": raster}),
    ]:
        geotiffy.calculate(formula, sources, result, overwrite=True)
        assert same(result, expected), formula
    geotiffy.calculate("A > 100", [raster], tmp_path / "high.tif")
    high = geotiffy.open(tmp_path / "high.tif")
    assert high.bands[0].dtype == np.uint8
    assert np.array_equal(high.read() == 1, heights > 100)
    geotiffy.calculate("A / 3", [raster], tmp_path / "third.tif", dtype="float64", crs=4326)
    third = geotiffy.open(tmp_path / "third.tif")
    assert (third.bands[0].dtype, third.crs.epsg) == (np.float64, 4326)


def test_a_wrong_formula_says_where_and_writes_nothing(hills, tmp_path):
    result = tmp_path / "no.tif"
    with pytest.raises(geotiffy.Error, match="character 5"):
        geotiffy.calculate("A - * 2", [hills], result)
    with pytest.raises(geotiffy.Error, match="no file is called C"):
        geotiffy.calculate("A - C", [hills, hills], result)
    # B would be the second file, whatever the dictionary calls it.
    with pytest.raises(ValueError, match="by its order"):
        geotiffy.calculate("A - B", {"B": hills, "A": hills}, result)
    for tool in [geotiffy.merge, geotiffy.stack]:
        with pytest.raises(TypeError, match="a list of files"):
            tool(str(hills), result)
        with pytest.raises(geotiffy.Error, match="two files or more"):
            tool([hills], result)
    assert names(tmp_path) == ["hills.tif"]


def test_values_become_others_by_a_table(hills, heights, tmp_path):
    raster = geotiffy.open(hills)
    expected = np.select([heights < 100, heights < 300, heights >= 300], [1, 2, np.nan], np.nan)
    rows = [(None, 100, 1), (100, 300, 2), (300, None, None)]
    raster.reclassify(tmp_path / "rows.tif", rows)
    assert same(tmp_path / "rows.tif", expected)
    # Values that no row is about could stay, and need their kind of number.
    assert geotiffy.open(tmp_path / "rows.tif").bands[0].dtype == np.float32
    raster.reclassify(tmp_path / "small.tif", rows, others="nodata")
    assert same(tmp_path / "small.tif", expected)
    table = np.array([(-np.inf, 100, 1), (100, 300, 2), (300, np.inf, np.nan)])
    raster.reclassify(tmp_path / "array.tif", table, others="nodata")
    assert same(tmp_path / "array.tif", expected)
    assert geotiffy.open(tmp_path / "small.tif").bands[0].dtype == np.uint8
    (tmp_path / "table.csv").write_text("from,to,new\n,100,1\n100,300,2\n300,,nodata\n")
    raster.reclassify(tmp_path / "table.tif", tmp_path / "table.csv")
    assert same(tmp_path / "table.tif", expected)


def test_single_values_become_others_by_a_dictionary(classes, tmp_path):
    raster = geotiffy.open(classes)
    old = raster.read()
    raster.reclassify(tmp_path / "kept.tif", {1: 5, 7: None})
    assert same(tmp_path / "kept.tif", np.select([old == 1, old == 2], [5, 2], np.nan))
    raster.reclassify(tmp_path / "gone.tif", {1: 5}, others="nodata")
    assert same(tmp_path / "gone.tif", np.where(old == 1, 5, np.nan))
    for rows, message in [
        ({None: 1}, "an old value is a number"),
        ([(1, 2)], "a row has"),
        ([5], "a row has"),
    ]:
        with pytest.raises(ValueError, match=message):
            raster.reclassify(tmp_path / "no.tif", rows)
    with pytest.raises(ValueError, match="keep"):
        raster.reclassify(tmp_path / "no.tif", {1: 5}, others="forget")
    with pytest.raises(geotiffy.Error):
        raster.reclassify(tmp_path / "no.tif", [(1, 5, 1), (4, 6, 2)])


def test_small_patches_take_the_value_around_them(classes, tmp_path):
    raster = geotiffy.open(classes)
    clean = np.where(raster.read() == 7, 1, raster.read())
    raster.sieve(tmp_path / "clean.tif", 3)
    assert same(tmp_path / "clean.tif", clean)
    # Three pixels, when a corner counts.
    raster.sieve(tmp_path / "same.tif", 3, corners=True)
    assert same(tmp_path / "same.tif", raster.read())
    raster.sieve(tmp_path / "corners.tif", 4, corners=True)
    assert same(tmp_path / "corners.tif", clean)


def test_the_shape_of_an_even_slope(hills, tmp_path):
    """It rises by 0.75 m every 10 m to the east, and by 1.75 m every 5 m to the south."""
    raster = geotiffy.open(hills)
    steepness = math.hypot(0.075, 0.35)
    for what, options, expected in [
        ("slope", {}, math.degrees(math.atan(steepness))),
        ("slope", {"percent": True}, steepness * 100),
        ("aspect", {}, 360 - math.degrees(math.atan(0.075 / 0.35))),
        ("ruggedness", {}, math.sqrt(6 * (0.75**2 + 1.75**2))),
        ("roughness", {}, 5),
        ("position", {}, 0),
    ]:
        path = tmp_path / f"{what}{len(options)}.tif"
        raster.terrain(what, path, **options)
        # A metre of the map is up to 0.04% longer or shorter than one on the ground.
        assert geotiffy.open(path).at(501505, 4982502.5).values == [pytest.approx(expected, rel=1e-3, abs=1e-4)]


def test_light_falls_from_where_it_was_told_to(hills, tmp_path):
    raster = geotiffy.open(hills)

    def brightness(**options):
        raster.terrain("hillshade", tmp_path / "light.tif", overwrite=True, **options)
        return geotiffy.open(tmp_path / "light.tif").at(501505, 4982502.5).stored[0]

    usual = brightness()
    assert usual == brightness(direction=315, height=45, exaggeration=1)
    assert brightness(direction=348) > usual > brightness(direction=168)
    assert brightness(direction=168, height=80) > brightness(direction=168)
    assert brightness(direction=168, exaggeration=2) < brightness(direction=168)


def test_colours_are_those_of_the_map(hills, tmp_path):
    raster = geotiffy.open(hills)
    raster.colours(tmp_path / "colours.tif")
    colours = geotiffy.open(tmp_path / "colours.tif")
    assert colours.opacity_band == 4 and colours.bounds == raster.bounds
    shown = np.moveaxis(colours.read(None, raw=True), 0, -1)
    picture = raster.picture((300, 200), area=raster.bounds)
    assert np.array_equal(shown[..., 3], picture[..., 3])
    seen = picture[..., 3] > 0
    assert np.array_equal(shown[seen], picture[seen])
    with pytest.raises(geotiffy.Error, match="cannot use the style"):
        raster.colours(tmp_path / "no.tif", style=tmp_path / "missing.json")


def test_contours_lie_at_the_heights_that_were_asked_for(hills, tmp_path):
    raster = geotiffy.open(hills)
    drawn = raster.contours(tmp_path / "every.geojson", 100, base=50)
    lines = json.loads((tmp_path / "every.geojson").read_text(encoding="utf8"))["features"]
    heights = {line["properties"]["ELEV"] for line in lines}
    assert heights == {50, 150, 250, 350, 450, 550}
    assert drawn == geotiffy.Contours(len(lines), 50, 550)
    assert raster.contours(tmp_path / "two.geojson", at=[100, 333.5]).highest == 333.5
    part = raster.contours(tmp_path / "part.shp", 100, area=(WEST, NORTH - 300, WEST + 600, NORTH))
    assert (part.lowest, part.highest) == (100, 100)
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        raster.contours(tmp_path / "metres.dxf", 100)
    with pytest.warns(UserWarning, match="in degrees"):
        raster.contours(tmp_path / "degrees.dxf", 100, crs=4326)
    with pytest.warns(geotiffy.InexactConversion, match="off by"):
        raster.contours(tmp_path / "etrs.geojson", 100, crs=25831)
    for options in [{}, {"interval": 5, "at": [5]}]:
        with pytest.raises(ValueError, match="either an interval"):
            raster.contours(tmp_path / "no.dxf", **options)
    with pytest.raises(TypeError, match=r"contours\(\) got an unexpected keyword argument 'compression'"):
        raster.contours(tmp_path / "no.dxf", 100, compression="zstd")


def test_overviews_are_used_at_once_and_replaced_only_when_told(tmp_path):
    path = tmp_path / "large.tif"
    geotiffy.write(path, np.tile(np.arange(1500, dtype="uint16"), (1100, 1)))
    before = path.read_bytes()
    raster = geotiffy.open(path)
    assert raster.bands[0].overviews == 0
    raster.build_overviews()
    count = raster.bands[0].overviews
    assert count > 0 and names(tmp_path) == ["large.tif", "large.tif.ovr"]
    with pytest.raises(geotiffy.Error, match="overviews"):
        raster.build_overviews()
    raster.build_overviews(overwrite=True)
    assert raster.bands[0].overviews == count and raster.read(raw=True)[0, 1499] == 1499
    assert path.read_bytes() == before
    raster.close()
    with pytest.raises(geotiffy.Error, match="closed"):
        raster.build_overviews(overwrite=True)


def test_options_that_make_no_sense_are_refused(hills, tmp_path):
    raster = geotiffy.open(hills)
    for options, error, message in [
        ({"compresion": "zstd"}, TypeError, r"convert\(\) got an unexpected keyword argument 'compresion'"),
        ({"area": (0, 0, 1, 1), "polygons": "a.geojson"}, ValueError, "give one"),
        ({"area": (1, 0, 0, 1)}, ValueError, "in this order"),
        ({"area_crs": 4326}, ValueError, "there is none"),
        ({"range": (0, 1)}, ValueError, "stretch"),
        ({"fit": "stretch", "dtype": "uint8", "range": (1, 0)}, ValueError, "lower one"),
        ({"fit": "stretch", "dtype": "uint8", "range": (1, 2, 3)}, ValueError, "two numbers, and not 3"),
        ({"fit": "squeeze"}, ValueError, "choose refuse, cut-off or stretch"),
        ({"resampling": "magic"}, ValueError, "choose nearest"),
        ({"quality": 50}, ValueError, "jpeg"),
        ({"compression": "jpeg", "quality": 0}, ValueError, "from 1 to 100"),
        ({"compression": "lerc"}, ValueError, "tolerance"),
        ({"dtype": "complex64"}, ValueError, "no file holds"),
        ({"pixel_size": 0}, geotiffy.Error, "pixel"),
        ({"polygons": tmp_path / "missing.geojson"}, geotiffy.Error, "cannot use the polygons"),
        ({"crs": 999999}, geotiffy.Error, "EPSG:999999"),
    ]:
        with pytest.raises(error, match=message):
            raster.convert(tmp_path / "no.tif", **options)
    for options, message in [
        ({"what": "slope", "direction": 5}, "hillshade"),
        ({"what": "aspect", "percent": True}, "slope"),
        ({"what": "depth"}, "choose slope"),
    ]:
        with pytest.raises(ValueError, match=message):
            raster.terrain(path=tmp_path / "no.tif", **options)
    for call in [
        lambda: raster.fill(tmp_path / "no.tif", distance=0),
        lambda: raster.sieve(tmp_path / "no.tif", 0),
        lambda: raster.terrain("slope", tmp_path / "no.tif", band=2),
    ]:
        with pytest.raises(ValueError):
            call()
    with pytest.raises(geotiffy.Error, match="1000"):
        raster.fill(tmp_path / "no.tif", distance=1001)
    assert names(tmp_path) == ["hills.tif"]


def test_every_tool_tells_its_progress_and_can_be_stopped(hills, classes, tmp_path):
    raster = geotiffy.open(hills)
    result = tmp_path / "result.tif"

    def overviews(**options):
        # A raster holds its overviews open, and they are deleted below.
        with geotiffy.open(hills) as own:
            own.build_overviews(**options)

    tools = {
        "convert": lambda **it: raster.convert(result, **it),
        "fill": lambda **it: raster.fill(result, **it),
        "reclassify": lambda **it: raster.reclassify(result, {0: 1}, **it),
        "sieve": lambda **it: geotiffy.open(classes).sieve(result, 2, **it),
        "terrain": lambda **it: raster.terrain("slope", result, **it),
        "colours": lambda **it: raster.colours(result, **it),
        "contours": lambda **it: raster.contours(result.with_suffix(".shp"), 100, **it),
        "overviews": overviews,
        "merge": lambda **it: geotiffy.merge([hills, hills], result, **it),
        "stack": lambda **it: geotiffy.stack([hills, hills], result, **it),
        "calculate": lambda **it: geotiffy.calculate("A", [hills], result, **it),
        "stats": raster.stats,
        "histogram": raster.histogram,
        "count_values": raster.count_values,
        "zones": lambda **it: raster.zones(zones=hills, **it),
        "volume": lambda **it: raster.volume(5, **it),
        "validate": raster.validate,
    }
    before = names(tmp_path)

    class Enough(Exception):
        pass

    def stop(_):
        raise Enough

    for name, tool in tools.items():
        with pytest.raises(Enough):
            tool(progress=stop)
        assert names(tmp_path) == before, name
        told = []
        tool(progress=told.append)
        assert told and told == sorted(told) and told[-1] == 1, (name, told)
        for file in names(tmp_path):
            if file not in before:
                (tmp_path / file).unlink()


def test_a_function_for_the_progress_cannot_use_the_raster_itself(hills):
    """It would wait for the work that waits for it."""
    raster, other = geotiffy.open(hills), geotiffy.open(hills)
    for use in [raster.stats, raster.close]:
        with pytest.raises(geotiffy.Error, match="is being worked on"):
            raster.stats(progress=lambda _, use=use: use())
    assert raster.stats(progress=lambda _: other.stats()) == raster.stats()


def test_a_result_never_replaces_its_source(hills, tmp_path):
    before = hills.read_bytes()
    raster = geotiffy.open(hills)
    for tool in [
        lambda: raster.convert(hills, overwrite=True),
        lambda: raster.terrain("slope", hills, overwrite=True),
        lambda: geotiffy.merge([hills, hills], hills, overwrite=True),
        lambda: geotiffy.calculate("A", [hills], hills, overwrite=True),
    ]:
        with pytest.raises(geotiffy.Error, match="the file being read"):
            tool()
    assert hills.read_bytes() == before


def test_a_short_name_still_works_from_another_folder(hills, heights, tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    raster = geotiffy.open("hills.tif")
    (tmp_path / "other").mkdir()
    monkeypatch.chdir(tmp_path / "other")
    assert raster.path == str(hills)
    geotiffy.calculate("A * 2", [raster], "twice.tif")
    assert same(tmp_path / "other" / "twice.tif", heights * 2)
    assert raster.at(WEST + 5, NORTH - 2, crs=32631).values == [0]
