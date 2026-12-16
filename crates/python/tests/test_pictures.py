import warnings

import numpy as np
import pytest
from conftest import names

import geotiffy


def test_a_picture_shows_low_values_dark_and_hides_what_has_no_data(hills):
    picture = geotiffy.open(hills).picture()
    assert picture.shape[2] == 4 and picture.dtype == np.uint8
    # The raster is three times as wide as high on the ground, and the pixels of a picture are squares.
    assert picture.shape[1] / picture.shape[0] == pytest.approx(3, rel=0.02)
    assert picture[0, 0, 0] < picture[-1, -1, 0]
    assert (picture[0, 0, 3], picture[-1, -1, 3]) == (255, 255)
    rows, columns = picture.shape[:2]
    assert picture[30 * rows // 200, 70 * columns // 300, 3] == 0
    picture[0, 0] = 0  # It can be changed.


def test_the_size_is_the_longer_side_or_both_sides(hills):
    raster = geotiffy.open(hills)
    assert raster.picture(90).shape == (30, 90, 4)
    assert raster.picture((40, 50)).shape == (50, 40, 4)
    area = (500000, 4982000, 500500, 4983000)
    assert raster.picture(80, area=area).shape == (80, 40, 4)
    for size in [0, (0, 5), (5, 5, 5), -1]:
        with pytest.raises(ValueError):
            raster.picture(size)
    with pytest.raises(geotiffy.Error, match="cannot make a picture"):
        raster.picture((200_000, 200_000))


def test_an_area_is_drawn_where_it_lies(hills, heights):
    """Four pixels of the picture across and down for each of the file, around the hole."""
    raster = geotiffy.open(hills)
    west, north = 500000 + 10 * 45, 4983000 - 5 * 15
    picture = raster.picture((200, 120), area=(west, north - 5 * 30, west + 10 * 50, north))
    expected = ~np.isnan(heights[15:45, 45:95])
    assert np.array_equal(picture[2::4, 2::4, 3] == 255, expected)


def test_another_coordinate_system_bends_the_picture(hills):
    raster = geotiffy.open(hills)
    assert raster.picture(200, crs=4326).shape != raster.picture(200).shape
    beside = raster.picture((50, 50), area=(0, 0, 1, 1), crs=4326)
    assert not beside.any()


def test_a_picture_is_saved_as_a_png_file_once(hills, tmp_path):
    raster = geotiffy.open(hills)
    path = tmp_path / "hills.png"
    raster.save_picture(path, 90)
    saved = geotiffy.open(path)
    assert saved.format == "PNG"
    assert np.array_equal(np.moveaxis(saved.read(None, raw=True), 0, -1), raster.picture(90))
    saved.close()
    with pytest.raises(geotiffy.Error, match="exists already"):
        raster.save_picture(path)
    raster.save_picture(path, 30, overwrite=True)
    assert geotiffy.open(path).width == 30
    with pytest.raises(geotiffy.Error, match="cannot use the style"):
        raster.picture(style=tmp_path / "missing.json")
    assert names(tmp_path) == ["hills.png", "hills.tif"]


def test_a_rough_picture_is_told(tmp_path):
    path = tmp_path / "large.tif"
    with geotiffy.create(path, dtype="uint8", width=12000, height=12000, crs=32631, bounds=(0, 0, 12000, 12000)) as new:
        new.write(np.full((100, 12000), 200, "uint8"), window=(0, 0, 12000, 100))
    raster = geotiffy.open(path)
    project = geotiffy.Project([geotiffy.Layer(raster)])
    with pytest.warns(geotiffy.RoughPicture, match="no overviews") as told:
        raster.picture(50)
        raster.save_picture(tmp_path / "a.png", 50)
        project.picture(50)
        project.save_picture(tmp_path / "b.png", 50)
    assert [it.filename for it in told] == [__file__] * 4
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        raster.picture(50, area=(0, 0, 1000, 1000))
        raster.build_overviews()
        raster.picture(50)
