"""rasterio brings its own GDAL and PROJ. Both have to work in one process, whichever is loaded first."""

import subprocess
import sys

import pytest

pytest.importorskip("rasterio")

ORDERS = [
    "import geotiffy, rasterio",
    "import rasterio, geotiffy",
    "import pyproj, geotiffy, rasterio",
]

PREPARED = """
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
from rasterio.transform import from_origin
from rasterio.warp import transform_bounds

folder = Path(sys.argv[1])
source = folder / "source.tif"
heights = (np.arange(200 * 300, dtype="float32").reshape(200, 300) * 0.25) % 977

def write(path):
    with rasterio.open(path, "w", driver="GTiff", width=300, height=200, count=1, dtype="float32", crs="EPSG:32631",
                       transform=from_origin(500000, 4983000, 10, 10), compress="deflate", tiled=True,
                       blockxsize=128, blockysize=128) as file:
        file.write(heights, 1)

def check(result):
    with rasterio.open(result) as file:
        assert file.crs.to_epsg() == 4326
        expected = transform_bounds("EPSG:32631", "EPSG:4326", 500000, 4981000, 503000, 4983000)
        # A pixel is about 0.0001 degrees.
        assert np.allclose(file.bounds, expected, atol=0.0002), (file.bounds, expected)
"""


def run(folder, imports, script):
    # A process of its own for each, since a library is loaded only once. A crash ends that one, and not the tests.
    done = subprocess.run(
        [sys.executable, "-I", "-c", f"{imports}\n{PREPARED}\n{script}\nprint('reached the end')", str(folder)],
        capture_output=True,
        text=True,
        timeout=120,
    )
    assert done.returncode == 0, f"exit code {done.returncode:#x}\n{done.stderr}"
    assert done.stdout == "reached the end\n"
    assert done.stderr == ""


@pytest.mark.parametrize("imports", ORDERS)
def test_both_read_write_and_convert_in_turn(tmp_path, imports):
    run(
        tmp_path,
        imports,
        """
assert geotiffy.engine_version() != rasterio.__gdal_version__, "this would not show a clash"
for round in range(5):
    write(source)
    ours = geotiffy.open(source)
    with rasterio.open(source) as theirs:
        assert np.array_equal(ours.read(), theirs.read(1))
        assert np.array_equal(ours.read(1, (100, 50, 64, 32)), theirs.read(1)[50:82, 100:164])
    ours.convert(folder / f"{round}.tif", epsg=4326)
    check(folder / f"{round}.tif")
""",
    )


@pytest.mark.parametrize("imports", ORDERS)
def test_both_work_at_the_same_time_in_threads(tmp_path, imports):
    run(
        tmp_path,
        imports,
        """
write(source)
shared = geotiffy.open(source)

def work(number):
    result = folder / f"{number}.tif"
    if number % 2:
        geotiffy.open(source).convert(result, epsg=4326)
        check(result)
        assert np.array_equal(shared.read(), heights)
    else:
        write(result)
        assert np.array_equal(geotiffy.open(result).read(), heights)

with ThreadPoolExecutor(8) as threads:
    list(threads.map(work, range(64)))
""",
    )


@pytest.mark.parametrize("imports", ORDERS)
def test_each_keeps_its_own_settings_and_errors(tmp_path, imports):
    run(
        tmp_path,
        imports,
        """
write(source)
damaged = folder / "damaged.tif"
damaged.write_bytes(source.read_bytes()[:2000])
for round in range(3):
    # With this, GDAL finds no file of the kind at all.
    with rasterio.Env(GDAL_SKIP="GTiff", GDAL_CACHEMAX=1):
        assert np.array_equal(geotiffy.open(source).read(), heights)
    try:
        geotiffy.open(damaged).read()
    except geotiffy.Error as error:
        assert "damaged.tif" in str(error)
    else:
        raise AssertionError("geotiffy read a damaged file")
    try:
        rasterio.open(folder / "missing.tif")
    except rasterio.errors.RasterioIOError as error:
        assert "missing.tif" in str(error)
    else:
        raise AssertionError("rasterio opened a missing file")
    assert np.array_equal(geotiffy.open(source).read(), heights)
""",
    )
