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
    with dsm.edit() as edit:
        pixels: int = edit.set((1, 2), outline=[(0, 0), (5, 0), (5, 5)], crs=4326, bands=[1, 2]).pixels
        edit.fill(everywhere=True, smooth=5, progress=print)
        edit.describe(nodata=None, names=["height", None], metadata={"a": None})
        old: str | None = edit.save(keep_old=True)
        geotiffy.stack([edit.view(), dsm], "l.tif")
    style = dsm.style()
    style["show"]["ramp"]["colours"] = "viridis"
    dsm.save_picture("m.png", (5, 5), style=style, basemap="openstreetmap")
    project = geotiffy.Project([geotiffy.Layer(dsm, opacity=0.5), geotiffy.Layer(basemap=geotiffy.basemaps()[0])])
    project.crs, project.view = 4326, (0, 0, 5, 5)
    if project.crs is not None and project.layers[1].basemap is not None:
        print(project.crs.epsg, project.layers[1].basemap.credit, project.picture(5).shape)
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
dsm.edit().set(1, polygon="lake.geojson")
dsm.edit().smooth(5, pixel=3)
dsm.picture(basemap=5)
geotiffy.Layer(5)
"""
    )
    done = run("mypy", "--strict", "right.py", folder=tmp_path)
    assert done.returncode == 0, done.stdout + done.stderr
    done = run("mypy", "--strict", "wrong.py", folder=tmp_path)
    assert done.stdout.count("error:") == 11, done.stdout + done.stderr


def test_the_package_carries_the_notices_of_everything_inside():
    text = geotiffy.licences()
    for expected in ["MIT License", "GDAL/OGR Licensing", "Independent JPEG Group", "pyo3 0."]:
        assert expected in text
