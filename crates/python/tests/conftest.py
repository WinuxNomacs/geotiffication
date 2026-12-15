from pathlib import Path

import numpy as np
import pytest

import geotiffy

SURVEY = Path(__file__).parents[2] / "core" / "tests" / "data" / "aukerman"


@pytest.fixture
def survey():
    """Pieces of a real drone survey: `dsm.tif`, `dtm.tif` and `orthophoto.tif`."""
    return SURVEY


@pytest.fixture
def heights():
    """Heights on 300 x 200 pixels, with a hole. Each is exact in 32 bits."""
    rows, columns = np.mgrid[0:200, 0:300]
    heights = ((3 * columns + 7 * rows) * 0.25).astype("float32")
    heights[20:40, 50:90] = np.nan
    return heights


@pytest.fixture
def hills(tmp_path, heights):
    """Those heights as a file, whose pixels are 10 m wide and 5 m high."""
    path = tmp_path / "hills.tif"
    geotiffy.write(path, heights, crs=32631, bounds=(500000, 4982000, 503000, 4983000), nodata=-9999)
    return path


def names(folder):
    return sorted(file.name for file in folder.iterdir())
