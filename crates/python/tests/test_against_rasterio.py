"""Pixels and positions are those that rasterio finds, with a GDAL of its own."""

import numpy as np
import pytest

import geotiffy

rasterio = pytest.importorskip("rasterio")
pyproj = pytest.importorskip("pyproj")


@pytest.mark.parametrize("name", ["dsm.tif", "dtm.tif", "orthophoto.tif"])
def test_a_real_survey_is_read_as_rasterio_reads_it(survey, name):
    ours = geotiffy.open(survey / name)
    with rasterio.open(survey / name) as theirs:
        assert (ours.width, ours.height, len(ours.bands)) == (theirs.width, theirs.height, theirs.count)
        assert ours.bounds == tuple(theirs.bounds)
        assert ours.geotransform == theirs.transform.to_gdal()
        assert ours.crs.epsg == theirs.crs.to_epsg()
        assert np.array_equal(ours.read(None, raw=True), theirs.read())
        colours = [number for number in theirs.indexes if number != ours.opacity_band]
        masked = theirs.read(colours, masked=True)
        assert masked.mask.any(), "this would not show what happens without data"
        assert np.array_equal(ours.read(colours), masked.astype("float32").filled(np.nan), equal_nan=True)
        window = (100, 37, 211, 301)
        part = theirs.read(window=rasterio.windows.Window(*window))
        assert np.array_equal(ours.read(None, window, raw=True), part)
        small = theirs.read(1, out_shape=(50, 70))
        assert np.array_equal(ours.read(1, size=(70, 50), raw=True), small)


def test_the_values_at_places_are_those_of_rasterio(survey):
    ours = geotiffy.open(survey / "dsm.tif")
    to_file = pyproj.Transformer.from_crs(4326, ours.crs.epsg, always_xy=True)
    west, south, east, north = ours.bounds
    rng = np.random.default_rng(3)
    places = np.column_stack([rng.uniform(west, east, 300), rng.uniform(south, north, 300)])
    with rasterio.open(survey / "dsm.tif") as theirs:
        for (x, y), [expected] in zip(places, theirs.sample(places, masked=True), strict=True):
            # Half of the last digit that 32 bits hold for a height of some hundred metres.
            value = None if expected is np.ma.masked else pytest.approx(float(expected), abs=2e-5)
            assert ours.at(x, y).values == [value]
            column, row = ~theirs.transform @ (x, y)
            # Too near to the edge of a pixel, the last digits decide.
            if 0.01 < column % 1 < 0.99 and 0.01 < row % 1 < 0.99:
                pixel = ours.at(*to_file.transform(x, y, direction="INVERSE"), crs=4326)
                assert (pixel.column, pixel.row) == (int(column), int(row))


@pytest.mark.parametrize("compression", ["none", "lzw", "deflate", "zstd"])
@pytest.mark.parametrize("layout", ["tiles", "strips", "cog"])
def test_rasterio_reads_what_is_written(tmp_path, compression, layout):
    rng = np.random.default_rng(5)
    for kind in ["uint8", "int8", "uint16", "int16", "uint32", "int32", "uint64", "int64", "float32", "float64"]:
        pixels = (rng.random((2, 300, 600)) * 100).astype(kind)
        path = tmp_path / f"{kind}.tif"
        geotiffy.write(
            path,
            pixels,
            crs=25832,
            bounds=(500000, 5400000, 500600, 5400600),
            nodata=99,
            names=["one", "two"],
            units="m",
            scale=0.5,
            offset=3,
            compression=compression,
            layout=layout,
        )
        with rasterio.open(path) as file:
            assert np.array_equal(file.read(), pixels)
            assert file.dtypes == (kind, kind)
            assert file.crs.to_epsg() == 25832
            assert file.transform.to_gdal() == (500000, 1, 0, 5400600, 0, -2)
            assert (file.nodata, file.descriptions, file.units) == (99, ("one", "two"), ("m", "m"))
            assert (file.scales, file.offsets) == ((0.5, 0.5), (3, 3))
            assert file.colorinterp[0] == rasterio.enums.ColorInterp.gray


def test_a_photograph_has_its_colours(tmp_path):
    pixels = np.random.default_rng(5).integers(0, 255, (4, 100, 120), "uint8")
    for count, names in [(3, ["red", "green", "blue"]), (4, ["red", "green", "blue", "alpha"])]:
        path = tmp_path / f"{count}.tif"
        geotiffy.write(path, pixels[:count], opacity=count == 4)
        with rasterio.open(path) as file:
            assert [role.name for role in file.colorinterp] == names
            assert np.array_equal(file.read(), pixels[:count])


def test_masked_arrays_of_rasterio_and_systems_of_pyproj_are_taken(survey, tmp_path):
    with rasterio.open(survey / "dsm.tif") as file:
        pixels = file.read(masked=True)
        options = {"crs": pyproj.CRS(file.crs), "geotransform": file.transform.to_gdal(), "nodata": file.nodata}
    geotiffy.write(tmp_path / "new.tif", pixels, **options)
    new = geotiffy.open(tmp_path / "new.tif")
    old = geotiffy.open(survey / "dsm.tif")
    assert new.crs.epsg == old.crs.epsg and new.bounds == old.bounds
    assert np.array_equal(new.read(), old.read(), equal_nan=True)
    assert pyproj.CRS.from_json(new.crs.to_json()) == pyproj.CRS(old.crs.epsg)
