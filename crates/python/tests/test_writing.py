import os
import subprocess
import sys
import warnings

import numpy as np
import pytest
from conftest import names

import geotiffy

KINDS = ["uint8", "int8", "uint16", "int16", "uint32", "int32", "uint64", "int64", "float32", "float64"]


def test_every_kind_of_number_comes_back_as_it_was(tmp_path):
    for kind in KINDS:
        limits = np.iinfo(kind) if np.dtype(kind).kind in "iu" else np.finfo(kind)
        pixels = np.array([[limits.min, 0, 1], [limits.max, 5, 7]], dtype=kind)
        path = tmp_path / f"{kind}.tif"
        geotiffy.write(path, pixels)
        read = geotiffy.open(path).read(raw=True)
        assert read.dtype == pixels.dtype and np.array_equal(read, pixels), kind


def test_numbers_that_no_file_holds_are_refused_with_advice(tmp_path):
    for pixels, message in [
        (np.zeros((2, 2), bool), "uint8"),
        (np.zeros((2, 2), "float16"), "float32"),
        (np.zeros((2, 2), complex), "fractions"),
        (np.array([["a"]]), "whole numbers"),
    ]:
        with pytest.raises(ValueError, match=message):
            geotiffy.write(tmp_path / "no.tif", pixels)
    assert names(tmp_path) == []


def test_arrays_of_a_wrong_shape_are_refused(tmp_path):
    for shape, message in [
        ((5,), "1 dimensions"),
        ((2, 2, 2, 2), "4 dimensions"),
        ((0, 5), "no pixels"),
        ((50, 60, 3), "moveaxis"),
    ]:
        with pytest.raises(ValueError, match=message):
            geotiffy.write(tmp_path / "no.tif", np.zeros(shape, "uint8"))
    assert names(tmp_path) == []


def test_the_order_of_an_array_in_memory_makes_no_difference(tmp_path):
    pixels = np.arange(3 * 70 * 90, dtype="int32").reshape(3, 70, 90)
    every_second = np.repeat(pixels, 2, axis=2)[:, :, ::2]
    for number, array in enumerate([np.asfortranarray(pixels), pixels.astype(">i4"), every_second, pixels[:, ::-1]]):
        path = tmp_path / f"{number}.tif"
        geotiffy.write(path, array)
        assert np.array_equal(geotiffy.open(path).read(None, raw=True), array), number


def test_a_result_lies_where_the_raster_lies_that_it_is_like(hills, heights, tmp_path):
    source = geotiffy.open(hills)
    geotiffy.write(tmp_path / "twice.tif", source.read() * 2, like=source)
    twice = geotiffy.open(tmp_path / "twice.tif")
    assert (twice.geotransform, twice.crs, twice.bands[0].nodata) == (source.geotransform, source.crs, -9999)
    assert np.array_equal(twice.read(), heights * 2, equal_nan=True)

    window = (40, 10, 100, 50)
    geotiffy.write(tmp_path / "part.tif", source.read(window=window), like=source, window=window)
    part = geotiffy.open(tmp_path / "part.tif")
    assert part.bounds == (500400, 4982700, 501400, 4982950)
    place = (501007, 4982733)
    assert part.at(*place).values == source.at(*place).values

    with pytest.raises(ValueError, match="300 x 200"):
        geotiffy.write(tmp_path / "no.tif", np.zeros((5, 5)), like=source)


def test_nan_is_stored_as_the_nodata_value(tmp_path):
    pixels = np.array([[1, np.nan]], dtype="float64")
    for nodata in [-5, 0.1]:
        for kind in ["float32", "float64"]:
            path = tmp_path / f"{nodata} {kind}.tif"
            geotiffy.write(path, pixels.astype(kind), nodata=nodata)
            raster = geotiffy.open(path)
            assert np.array_equal(raster.read(raw=True), np.array([[1, nodata]], dtype=kind))
            assert np.array_equal(raster.read(), pixels, equal_nan=True)


def test_the_usual_nodata_value_is_nan_for_fractions_and_none_for_whole_numbers(hills, tmp_path):
    like = geotiffy.open(hills)
    for name, pixels, options, expected in [
        ("fractions", np.zeros((2, 2)), {}, "nan"),
        ("whole", np.zeros((2, 2), "uint8"), {}, "None"),
        # 8 bits cannot hold the -9999 of the other raster.
        ("classes", np.zeros((200, 300), "uint8"), {"like": like}, "None"),
        # Classes made of heights: none of them says that there is no data.
        ("another kind", np.zeros((200, 300), "int16"), {"like": like}, "None"),
        ("finer fractions", np.zeros((200, 300)), {"like": like}, "nan"),
        ("taken over", np.zeros((200, 300), "float32"), {"like": like}, "-9999.0"),
        ("none", np.zeros((200, 300)), {"like": like, "nodata": None}, "None"),
    ]:
        path = tmp_path / f"{name}.tif"
        geotiffy.write(path, pixels, **options)
        assert str(geotiffy.open(path).bands[0].nodata) == expected, name
    with pytest.raises(geotiffy.Error, match="cannot hold the nodata value -1"):
        geotiffy.write(tmp_path / "no.tif", np.zeros((2, 2), "uint8"), nodata=-1)


def test_fractions_that_equal_the_nodata_value_taken_over_are_reported(hills, tmp_path, recwarn):
    warnings.simplefilter("always")
    like = geotiffy.open(hills)
    pixels = np.zeros((200, 300), "float32")
    geotiffy.write(tmp_path / "fine.tif", pixels, like=like)
    pixels[3, 4] = -9999
    geotiffy.write(tmp_path / "meant.tif", pixels, like=like, nodata=-9999)
    geotiffy.write(tmp_path / "kept.tif", pixels, like=like, nodata=float("nan"))
    assert len(recwarn) == 0
    geotiffy.write(tmp_path / "missing.tif", pixels, like=like)
    with geotiffy.create(tmp_path / "parts.tif", dtype="float32", like=like) as new:
        for row in range(0, 200, 100):
            new.write(pixels[:100], window=(0, row, 300, 100))
    # Once for each file.
    assert len(recwarn) == 2
    assert all("count as missing" in str(it.message) and it.filename == __file__ for it in recwarn)
    assert np.isnan(geotiffy.open(tmp_path / "missing.tif").read()[3, 4])
    assert geotiffy.open(tmp_path / "kept.tif").read()[3, 4] == -9999


def test_a_coordinate_system_is_named_by_its_number_in_any_form(tmp_path):
    for crs in [25832, np.int64(25832), np.uint16(25832), "EPSG:25832"]:
        geotiffy.write(tmp_path / "new.tif", np.zeros((2, 2)), crs=crs, bounds=(0, 0, 2, 2), overwrite=True)
        assert geotiffy.open(tmp_path / "new.tif").crs.epsg == 25832
    with pytest.raises(TypeError):
        geotiffy.write(tmp_path / "no.tif", np.zeros((2, 2)), crs=np.float64(25832))


def test_masked_pixels_hold_no_data(tmp_path):
    pixels = np.ma.masked_equal(np.array([[1, 2, 3]], dtype="uint8"), 2)
    with pytest.raises(ValueError, match="no nodata value"):
        geotiffy.write(tmp_path / "no.tif", pixels)
    assert names(tmp_path) == []
    geotiffy.write(tmp_path / "masked.tif", pixels, nodata=0)
    assert np.array_equal(geotiffy.open(tmp_path / "masked.tif").read(), [[1, np.nan, 3]], equal_nan=True)


def test_a_file_says_what_it_was_told_to(tmp_path):
    geotiffy.write(
        tmp_path / "told.tif",
        np.zeros((2, 10, 20), "int16"),
        crs="EPSG:25832",
        geotransform=(1000, 2, 0.5, 5000, 0.25, -3),
        names=["height", "error"],
        units=["m", "cm"],
        metadata={"SURVEY": "spring"},
        compression="zstd",
        layout="strips",
    )
    raster = geotiffy.open(tmp_path / "told.tif")
    assert raster.crs.epsg == 25832
    assert raster.geotransform == (1000, 2, 0.5, 5000, 0.25, -3)
    assert [(band.name, band.unit) for band in raster.bands] == [("height", "m"), ("error", "cm")]
    assert raster.metadata["SURVEY"] == "spring"
    assert raster.compression == "ZSTD"
    assert raster.bands[0].block_size[0] == 20


def test_compression_that_loses_detail_stays_within_what_was_allowed(tmp_path, heights):
    path = tmp_path / "rounded.tif"
    geotiffy.write(path, heights + 0.03, compression="lerc", tolerance=0.01)
    difference = np.nanmax(np.abs(geotiffy.open(path).read() - (heights + 0.03)))
    assert 0 < difference <= 0.0101
    for options in [{"compression": "lerc"}, {"tolerance": 0.1}]:
        with pytest.raises(ValueError, match="tolerance"):
            geotiffy.write(tmp_path / "no.tif", heights, **options)


def test_a_cloud_optimized_file_has_overviews(tmp_path):
    pixels = np.tile(np.arange(1200, dtype="uint16"), (1100, 1))
    geotiffy.write(tmp_path / "cog.tif", pixels, layout="cog")
    raster = geotiffy.open(tmp_path / "cog.tif")
    assert raster.bands[0].overviews > 0
    assert np.array_equal(raster.read(raw=True), pixels)


def test_four_bands_are_colours_and_opacity_only_when_told(tmp_path):
    pixels = np.zeros((4, 5, 6), "uint8")
    geotiffy.write(tmp_path / "four.tif", pixels)
    assert geotiffy.open(tmp_path / "four.tif").opacity_band is None
    geotiffy.write(tmp_path / "photo.tif", pixels, opacity=True)
    photo = geotiffy.open(tmp_path / "photo.tif")
    assert [band.role for band in photo.bands] == ["Red", "Green", "Blue", "Alpha"]


def test_a_file_made_in_parts_is_the_same_as_one_made_at_once(hills, heights, tmp_path):
    path = tmp_path / "parts.tif"
    with geotiffy.create(path, dtype="float32", like=geotiffy.open(hills)) as new:
        for row in range(0, 200, 70):
            for column in range(0, 300, 130):
                part = heights[row : row + 70, column : column + 130]
                new.write(part, window=(column, row, part.shape[1], part.shape[0]))
                assert not path.exists()
    assert np.array_equal(geotiffy.open(path).read(), heights, equal_nan=True)


def test_large_arrays_are_written_in_steps_that_fit_together(tmp_path, monkeypatch):
    monkeypatch.setattr("geotiffy._writing.PIXELS_AT_ONCE", 1)
    pixels = np.arange(2 * 700 * 30, dtype="uint16").reshape(2, 700, 30)
    geotiffy.write(tmp_path / "steps.tif", pixels)
    assert np.array_equal(geotiffy.open(tmp_path / "steps.tif").read(None), pixels)


def test_bands_are_written_one_by_one_or_together(tmp_path):
    pixels = np.arange(2 * 30 * 40, dtype="uint16").reshape(2, 30, 40)
    with geotiffy.create(tmp_path / "new.tif", dtype="uint16", bands=2, width=40, height=30) as new:
        new.write(pixels[:, :10], window=(0, 0, 40, 10))
        for band in [1, 2]:
            new.write(pixels[band - 1, 10:], band=band, window=(0, 10, 40, 20))
        with pytest.raises(ValueError, match="say which one"):
            new.write(pixels[0])
        with pytest.raises(geotiffy.Error, match="no band 3"):
            new.write(pixels[0], band=3)
        with pytest.raises(ValueError, match="convert them with astype"):
            new.write(pixels.astype("int32"))
        with pytest.raises(ValueError, match="shape"):
            new.write(pixels[:, 1:])
        with pytest.raises(geotiffy.Error, match="not inside"):
            new.write(pixels[0, :5], band=1, window=(0, 28, 40, 5))
    assert np.array_equal(geotiffy.open(tmp_path / "new.tif").read(None), pixels)


def test_what_is_never_written_holds_no_data(tmp_path):
    for nodata, expected in [(7, np.nan), (None, 0)]:
        path = tmp_path / f"{nodata}.tif"
        with geotiffy.create(path, dtype="uint8", width=600, height=600, nodata=nodata) as new:
            new.write(np.ones((10, 10), "uint8"), window=(0, 0, 10, 10))
        pixels = geotiffy.open(path).read()
        assert pixels[5, 5] == 1
        # Beside what was written, and in a tile of its own.
        assert np.array_equal(pixels[[10, 599], [10, 599]], [expected, expected], equal_nan=True)


def test_nothing_stays_of_a_file_that_is_given_up(tmp_path):
    ones = np.ones((600, 600), "uint8")
    with pytest.raises(RuntimeError, match="changed my mind"):
        with geotiffy.create(tmp_path / "new.tif", dtype="uint8", width=600, height=600) as new:
            new.write(ones)
            raise RuntimeError("changed my mind")
    assert names(tmp_path) == []
    with pytest.raises(geotiffy.Error, match="closed"):
        new.write(ones)

    def stop(_):
        raise KeyboardInterrupt

    with pytest.raises(KeyboardInterrupt):
        geotiffy.write(tmp_path / "new.tif", ones, progress=stop)
    assert names(tmp_path) == []

    # One that is simply forgotten.
    new = geotiffy.create(tmp_path / "new.tif", dtype="uint8", width=600, height=600)
    assert len(names(tmp_path)) == 1
    del new
    assert names(tmp_path) == []


@pytest.mark.skipif(sys.platform == "win32", reason="only Linux limits the size of files")
def test_a_full_disk_is_an_error_and_leaves_the_old_file(tmp_path):
    """The limit is met while the pixels are written, and then while the finished file is stored."""
    script = """
import resource, sys
import numpy as np
import geotiffy

path, limit, compression = sys.argv[1], int(sys.argv[2]), sys.argv[3]
kinds = np.random.default_rng(1).integers(0, 4, (1500, 1500), "uint8")
geotiffy.write(path, np.zeros((5, 5), "uint8"))
resource.setrlimit(resource.RLIMIT_FSIZE, (limit, limit))
try:
    geotiffy.write(path, kinds, compression=compression, overwrite=True)
except geotiffy.Error as error:
    print(error)
assert geotiffy.open(path).width == 5
"""
    for limit in [100_000, 1_500_000]:
        command = [sys.executable, "-c", script, str(tmp_path / "new.tif"), str(limit), "none"]
        done = subprocess.run(command, capture_output=True, text=True, timeout=60)
        assert done.returncode == 0, done.stderr
        assert done.stdout.startswith("cannot write") and done.stdout.count("\n") == 1, done.stdout
        assert names(tmp_path) == ["new.tif"]
        (tmp_path / "new.tif").unlink()


def test_no_file_is_replaced_without_permission(hills, heights, tmp_path):
    before = hills.read_bytes()
    with pytest.raises(geotiffy.Error, match="exists already"):
        geotiffy.write(hills, heights)
    with geotiffy.open(hills) as source:
        # Not even with it, when the result lies where that file says.
        with pytest.raises(geotiffy.Error, match="the file being read"):
            geotiffy.write(hills, source.read(), like=source, overwrite=True)
    assert hills.read_bytes() == before and names(tmp_path) == ["hills.tif"]
    geotiffy.write(hills, heights[:5], overwrite=True)
    assert geotiffy.open(hills).height == 5


def test_options_that_contradict_each_other_are_refused(hills, tmp_path):
    pixels = np.zeros((200, 300), "uint8")
    for options, message in [
        ({"window": (0, 0, 5, 5)}, "given as like"),
        ({"bounds": (0, 0, 1, 1), "geotransform": (0, 1, 0, 0, 0, -1)}, "give one"),
        ({"bounds": (1, 0, 0, 1)}, "in this order"),
        ({"geotransform": (0, 1, 0)}, "6 numbers"),
        ({"names": ["one", "two"]}, "1 bands"),
        ({"compression": "gzip"}, "choose none, lzw"),
        ({"layout": "piles"}, "choose tiles"),
        ({"crs": "somewhere"}, "EPSG"),
        ({"crs": "EPSG:abc"}, "give its EPSG code"),
        ({"crs": 0}, "EPSG"),
        ({"compression": "jpeg", "quality": 0}, "quality"),
    ]:
        with pytest.raises(ValueError, match=message):
            geotiffy.write(tmp_path / "no.tif", pixels, **options)
    for options, message in [
        ({"crs": 999999}, "EPSG:999999"),
        ({"geotransform": (0, 0, 0, 0, 0, 0)}, "no size"),
        ({"geotransform": (0, float("inf"), 0, 0, 0, 1)}, "no size"),
        ({"opacity": True}, "only band"),
        ({"scale": 0}, "scale"),
    ]:
        with pytest.raises(geotiffy.Error, match=message):
            geotiffy.write(tmp_path / "no.tif", pixels, **options)
    with pytest.raises(TypeError, match="that of the array"):
        geotiffy.write(tmp_path / "no.tif", pixels, width=300)
    with pytest.raises(geotiffy.Error, match=r"must end in \.tif"):
        geotiffy.write(tmp_path / "no.png", pixels)
    with pytest.raises(geotiffy.Error, match="there is no folder"):
        geotiffy.write(tmp_path / "none" / "no.tif", pixels)
    assert names(tmp_path) == ["hills.tif"]


def test_a_text_cannot_name_a_file_or_an_address_as_a_coordinate_system(tmp_path):
    class Sly:
        def __init__(self, text):
            self.text = text

        def to_json(self):
            return self.text

    real = tmp_path / "system.txt"
    real.write_text("+proj=longlat +datum=WGS84 +no_defs")
    for text in [os.fspath(real), "https://example.invalid/crs.json", "", "{}", '{"type": "nothing"}']:
        with pytest.raises(geotiffy.Error, match="coordinate system"):
            geotiffy.write(tmp_path / "no.tif", np.zeros((2, 2)), crs=Sly(text))
