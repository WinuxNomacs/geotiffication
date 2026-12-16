import json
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


def write_polygons(path, *features, epsg=32631, column="name"):
    """A GeoJSON file. Each feature has its corners, and a name in this column."""
    system = {"type": "name", "properties": {"name": f"urn:ogc:def:crs:EPSG::{epsg}"}}
    written = [
        {
            "type": "Feature",
            "properties": {column: feature["name"]},
            "geometry": {"type": "Polygon", "coordinates": [[*feature["corners"], feature["corners"][0]]]},
        }
        for feature in features
    ]
    path.write_text(json.dumps({"type": "FeatureCollection", "crs": system, "features": written}))


def names(folder):
    return sorted(file.name for file in folder.iterdir())
