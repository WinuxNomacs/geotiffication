"""Editors and type checkers learn from the package what it takes and gives."""

import inspect
import subprocess
import sys

import geotiffy
from geotiffy._writing import Options


def run(*command, folder):
    return subprocess.run([sys.executable, "-m", *command], cwd=folder, capture_output=True, text=True, timeout=300)


def test_the_compiled_part_is_what_its_stub_says(tmp_path):
    done = run("mypy.stubtest", "geotiffy._engine", folder=tmp_path)
    assert done.returncode == 0, done.stdout + done.stderr


def test_write_takes_every_option_of_create_but_those_that_the_array_says():
    options = inspect.signature(geotiffy.create).parameters.keys() - {"path", "dtype", "bands", "width", "height"}
    assert Options.__annotations__.keys() == options


def test_a_script_is_checked_against_the_package(tmp_path):
    (tmp_path / "right.py").write_text(
        """
import numpy as np
import geotiffy

with geotiffy.open("a.tif") as dsm:
    heights = dsm.read(window=(0, 0, 5, 5))
    pixel = dsm.at(1, 2, crs="EPSG:4326")
    if pixel is not None and dsm.bounds is not None:
        print(pixel.values, dsm.bounds.north)
    geotiffy.write("b.tif", np.sqrt(heights), like=dsm, window=(0, 0, 5, 5), nodata=None, compression="zstd")
    with geotiffy.create("c.tif", dtype="uint8", width=5, height=5) as new:
        new.write(np.zeros((5, 5), "uint8"))
    dsm.convert("d.tif", bands=[1], area=dsm.bounds, dtype=np.uint8, fit="cut-off", layout="cog", overwrite=True)
    dsm.reclassify("e.tif", {1: 2, 3: None}, others="nodata", progress=print)
    dsm.reclassify("f.tif", [(None, 5, 1), (5, None, None)])
    lines: int = dsm.contours("g.shp", 5, crs=4326).lines
    volume: float = dsm.volume(base="plane", outline=[(0, 0), (5, 0), (5, 5)]).net
    names = [zone.name for zone in dsm.zones(zones="h.tif")]
    geotiffy.calculate("A - low", {"high": dsm, "low": "i.tif"}, "j.tif", compression="zstd")
    geotiffy.merge([dsm, "i.tif"], "k.tif", resampling="cubic")
"""
    )
    (tmp_path / "wrong.py").write_text(
        """
import geotiffy

dsm = geotiffy.open("a.tif")
dsm.at("here", 2)
geotiffy.create("c.tif", dtype="uint8", compression="gzip")
geotiffy.write("b.tif", dsm.read(), compresion="zstd")
dsm.convert("d.tif", compresion="zstd")
dsm.terrain("depth", "e.tif")
dsm.contours("f.shp", 5, dtype="uint8")
geotiffy.calculate("A", [dsm], "g.tif", fit="squeeze")
"""
    )
    done = run("mypy", "--strict", "right.py", folder=tmp_path)
    assert done.returncode == 0, done.stdout + done.stderr
    done = run("mypy", "--strict", "wrong.py", folder=tmp_path)
    assert done.stdout.count("error:") == 7, done.stdout + done.stderr
