import json
import pickle
import threading
from concurrent.futures import ThreadPoolExecutor

import numpy as np
import pytest
from conftest import names

import geotiffy


def test_a_file_says_what_it_is(hills):
    with geotiffy.open(hills) as raster:
        assert (raster.width, raster.height, raster.format) == (300, 200, "GeoTIFF")
        assert raster.path == str(hills)
        assert raster.file_size == hills.stat().st_size
        assert raster.compression == "DEFLATE"
        assert raster.bounds == (500000, 4982000, 503000, 4983000)
        assert raster.bounds.north == 4983000
        assert raster.pixel_size == (10, 5)
        assert raster.geotransform == (500000, 10, 0, 4983000, 0, -5)
        assert (raster.crs.name, raster.crs.epsg) == ("WGS 84 / UTM zone 31N", 32631)
        assert json.loads(raster.crs.to_json())["id"]["code"] == 32631
        [band] = raster.bands
        assert (band.dtype, band.nodata, band.scale, band.offset) == (np.float32, -9999, 1, 0)
        assert (raster.opacity_band, raster.has_mask) == (None, False)
        assert repr(raster) == f"<geotiffy.Raster {str(hills)!r}: 300 x 200, 1 x Float32>"


def test_a_file_without_a_position_says_so(tmp_path):
    geotiffy.write(tmp_path / "plain.tif", np.zeros((4, 5), "uint8"))
    raster = geotiffy.open(tmp_path / "plain.tif")
    assert (raster.crs, raster.bounds, raster.pixel_size, raster.geotransform) == (None, None, None, None)


def test_pixels_without_data_are_nan_unless_raw_ones_are_asked_for(hills, heights):
    raster = geotiffy.open(hills)
    assert np.array_equal(raster.read(), heights, equal_nan=True)
    assert raster.read().dtype == np.float32
    assert np.array_equal(raster.read(raw=True), np.where(np.isnan(heights), -9999, heights))


def test_a_part_is_the_same_as_that_part_of_everything(hills, heights):
    raster = geotiffy.open(hills)
    part = raster.read(window=(45, 15, 64, 33))
    assert np.array_equal(part, heights[15:48, 45:109], equal_nan=True)
    assert raster.read(window=(299, 199, 1, 1)).tolist() == [[heights[199, 299]]]


def test_large_files_are_read_in_steps_that_fit_together(hills, heights, monkeypatch):
    """Steps of whole blocks, from a window that begins inside one, and of less than a block."""
    raster = geotiffy.open(hills)
    assert raster.bands[0].block_size == (256, 256)
    for pixels in [1, 1000, 300 * 100, 300 * 256]:
        monkeypatch.setattr("geotiffy._raster.PIXELS_AT_ONCE", pixels)
        for row in [0, 3]:
            part = raster.read(window=(0, row, 300, 200 - row))
            assert np.array_equal(part, heights[row:], equal_nan=True), (pixels, row)


def test_one_band_has_two_dimensions_and_several_have_three(tmp_path):
    pixels = np.arange(3 * 4 * 5, dtype="int16").reshape(3, 4, 5)
    geotiffy.write(tmp_path / "three.tif", pixels)
    raster = geotiffy.open(tmp_path / "three.tif")
    assert np.array_equal(raster.read(2), pixels[1])
    assert np.array_equal(raster.read([3, 1]), pixels[[2, 0]])
    assert np.array_equal(raster.read([2]), pixels[1:2])
    assert np.array_equal(raster.read(None), pixels)
    for band in [0, 4, -1, []]:
        with pytest.raises(ValueError, match="no band"):
            raster.read(band)


def test_values_mean_themselves_times_the_scale_plus_the_offset(tmp_path):
    stored = np.array([[0, 100, -32768]], dtype="int16")
    path = tmp_path / "scaled.tif"
    geotiffy.write(path, stored, scale=0.5, offset=200, nodata=-32768, units="m")
    raster = geotiffy.open(path)
    assert (raster.bands[0].scale, raster.bands[0].offset, raster.bands[0].unit) == (0.5, 200, "m")
    meant = raster.read()
    assert meant.dtype == np.float64
    assert np.array_equal(meant, [[200, 250, np.nan]], equal_nan=True)
    assert np.array_equal(raster.read(raw=True), stored)


def test_numbers_have_32_bits_only_when_that_holds_them_exactly(tmp_path):
    expected = {"uint8": "f4", "int16": "f4", "uint16": "f4", "int32": "f8", "uint32": "f8", "float64": "f8"}
    for kind, dtype in expected.items():
        path = tmp_path / f"{kind}.tif"
        highest = np.iinfo(kind).max if kind != "float64" else 0.1
        geotiffy.write(path, np.array([[highest]], dtype=kind))
        pixels = geotiffy.open(path).read()
        assert (pixels.dtype, pixels[0, 0]) == (np.dtype(dtype), highest), kind


def test_whole_numbers_that_no_fraction_holds_are_refused_and_not_rounded(tmp_path):
    path = tmp_path / "large.tif"
    pixels = np.array([[2**53 + 1, 2**63 - 1]], dtype="int64")
    geotiffy.write(path, pixels)
    raster = geotiffy.open(path)
    assert np.array_equal(raster.read(raw=True), pixels)
    with pytest.raises(geotiffy.Error, match=r"2\^53"):
        raster.read()


def test_what_the_opacity_band_hides_is_nan(tmp_path):
    pixels = np.full((4, 2, 3), 100, dtype="uint8")
    pixels[3] = [[255, 1, 0], [0, 255, 255]]
    geotiffy.write(tmp_path / "photo.tif", pixels, opacity=True)
    raster = geotiffy.open(tmp_path / "photo.tif")
    assert raster.opacity_band == 4
    read = raster.read(None)
    for colour in read[:3]:
        assert np.array_equal(colour, [[100, 100, np.nan], [np.nan, 100, 100]], equal_nan=True)
    # The opacity itself is a value like any other.
    assert np.array_equal(read[3], pixels[3])


def test_a_smaller_size_gives_samples_of_the_window(hills, heights):
    raster = geotiffy.open(hills)
    small = raster.read(window=(100, 0, 200, 200), size=(20, 10))
    assert small.shape == (10, 20)
    for row, column in np.ndindex(small.shape):
        covered = heights[row * 20 : row * 20 + 20, 100 + column * 10 : 110 + column * 10]
        assert small[row, column] in covered


def test_more_than_the_limit_is_refused(hills):
    raster = geotiffy.open(hills)
    with pytest.raises(geotiffy.Error, match="240,000 bytes, and the limit is 239,999"):
        raster.read(limit=239_999)
    assert raster.read(limit=240_000).shape == (200, 300)


def test_windows_that_make_no_sense_are_refused(hills):
    raster = geotiffy.open(hills)
    for window, message in [
        ((0, 0, 301, 1), "not inside"),
        ((300, 0, 1, 1), "not inside"),
        ((0, 0, 0, 5), "cannot read"),
        ((0, 0, 5, 0), "cannot read"),
        ((2**62, 0, 1, 1), "not inside"),
        ((0, 0, 2**62, 1), "the limit"),
    ]:
        with pytest.raises(geotiffy.Error, match=message):
            raster.read(window=window)
    for window in [(-1, 0, 5, 5), (0, 0, 5)]:
        with pytest.raises(ValueError):
            raster.read(window=window)
    with pytest.raises(TypeError):
        raster.read(window=(0.5, 0, 5, 5))


def test_the_pixel_at_a_place(hills, heights):
    raster = geotiffy.open(hills)
    pixel = raster.at(500000 + 10 * 120 + 1, 4983000 - 5 * 30 - 1)
    assert (pixel.column, pixel.row) == (120, 30)
    assert pixel.values == pixel.stored == [heights[30, 120]]
    hole = raster.at(500000 + 10 * 60 + 1, 4983000 - 5 * 30 - 1)
    assert (hole.values, hole.stored) == ([None], [-9999])
    assert raster.at(499999, 4982500) is None


def test_a_closed_file_is_not_read_but_still_described(hills):
    with geotiffy.open(hills) as raster:
        raster.at(500005, 4982500)
    assert raster.width == 300
    for use in [raster.read, lambda: raster.at(0, 0), raster.picture, lambda: raster.convert("never.tif")]:
        with pytest.raises(geotiffy.Error, match="closed"):
            use()
    raster.close()
    # Windows deletes no file that is open.
    hills.unlink()


def test_threads_share_a_file(hills, heights):
    raster = geotiffy.open(hills)

    def read(number):
        window = (number % 100, number, 150, 50)
        expected = heights[number : number + 50, number % 100 : number % 100 + 150]
        assert np.array_equal(raster.read(window=window), expected, equal_nan=True)
        # In another coordinate system every second time, for which the file is placed again.
        x, y = 500005 + 10 * number, 4982997 - 5 * 100
        if number % 2:
            assert raster.at(x, y, crs=32631).column == number
        else:
            assert raster.at(x, y, crs=32632) is None

    with ThreadPoolExecutor(8) as threads:
        list(threads.map(read, range(150)))


def test_another_process_opens_a_file_by_itself(hills, heights):
    again = pickle.loads(pickle.dumps(geotiffy.open(hills)))
    assert np.array_equal(again.read(), heights, equal_nan=True)


def test_an_error_names_the_file_and_the_reason(tmp_path):
    with pytest.raises(geotiffy.Error, match=r"cannot open .*missing\.tif"):
        geotiffy.open(tmp_path / "missing.tif")
    text = tmp_path / "text.tif"
    text.write_text("no raster")
    with pytest.raises(geotiffy.Error, match="not one of the kinds"):
        geotiffy.open(text)


def test_a_file_that_was_cut_off_is_an_error_and_not_wrong_pixels(hills, heights):
    content = hills.read_bytes()
    hills.write_bytes(content[: len(content) * 3 // 4])
    raster = geotiffy.open(hills)
    for raw in [False, True]:
        with pytest.raises(geotiffy.Error, match=r"cannot read .*hills\.tif: .*band 1"):
            raster.read(raw=raw)
    # What is whole can still be read.
    assert np.array_equal(raster.read(window=(0, 0, 40, 40)), heights[:40, :40])


def test_progress_is_told_and_an_error_in_it_stops_the_work(hills, tmp_path):
    told = []
    raster = geotiffy.open(hills)
    raster.convert(tmp_path / "new.tif", crs=4326, progress=told.append)
    assert told == sorted(told) and told[-1] == 1 and len(told) > 2

    class Enough(Exception):
        pass

    def stop(done):
        raise Enough(done)

    with pytest.raises(Enough):
        raster.convert(tmp_path / "other.tif", crs=4326, progress=stop)
    assert names(tmp_path) == ["hills.tif", "new.tif"]


def test_other_threads_go_on_while_one_works(hills, tmp_path):
    """The progress function waits for another thread, which would never come if the work held on to Python."""
    came = threading.Event()
    other = threading.Thread(target=came.set)
    raster = geotiffy.open(hills)

    def wait(_):
        if not came.is_set():
            other.start()
            assert came.wait(20)

    raster.convert(tmp_path / "new.tif", crs=4326, progress=wait)
    other.join()
    # And those that want the same file wait for their turns, without stopping the one that has it.
    with ThreadPoolExecutor(2) as threads:
        work = [threads.submit(raster.convert, tmp_path / f"{number}.tif", crs=4326) for number in range(2)]
        assert raster.read().shape == (200, 300)
        for one in work:
            one.result(timeout=30)
