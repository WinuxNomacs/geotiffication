"""The examples that people copy."""

import re
from pathlib import Path

import numpy as np
import pytest
from conftest import names, write_polygons

import geotiffy

ROOT = Path(__file__).parents[3]
PLACE = {"crs": 25833, "bounds": (391000, 5817000, 394000, 5819000)}


@pytest.fixture
def surface():
    """1200 x 1500 pixels, 2.5 m wide and 1.33 m high, with a heap."""
    surface = np.full((1500, 1200), 100, "float32")
    surface[:200, :300] += np.linspace(0, 120, 300, dtype="float32")
    surface[400:420, 50:90] = np.nan
    surface[100:120, 50:70] += 50
    return surface


@pytest.fixture
def folder(tmp_path, monkeypatch, surface):
    """What the examples need."""
    geotiffy.write(tmp_path / "surface.tif", surface, units="m", **PLACE)
    geotiffy.write(tmp_path / "surface-2025.tif", surface - 1, **PLACE)
    geotiffy.write(tmp_path / "ground.tif", np.full_like(surface, 60), **PLACE)
    for name, value in [("nir.tif", 3), ("red.tif", 1)]:
        geotiffy.write(tmp_path / name, np.full((50, 60), value, "uint8"), **PLACE)
    for name, west in [("west.tif", 391000), ("east.tif", 392000)]:
        bounds = (west, 5817000, west + 1000, 5818000)
        geotiffy.write(tmp_path / name, np.full((100, 100), west, "float32"), crs=25833, bounds=bounds)
    corners = [(393000, 5817000), (393500, 5817000), (393500, 5817500), (393000, 5817500)]
    field = {"name": "south", "corners": corners}
    write_polygons(tmp_path / "fields.geojson", field, epsg=25833, column="field")
    write_polygons(tmp_path / "lake.geojson", {"name": "lake", "corners": corners}, epsg=25833)
    monkeypatch.chdir(tmp_path)
    return tmp_path


def run_examples(file, count, **replaced):
    """Runs them one after the other, as one script."""
    examples = re.findall(r"^```python\n(.*?)^```", (ROOT / file).read_text(encoding="utf8"), re.DOTALL | re.MULTILINE)
    assert len(examples) == count
    script = {}
    for example in examples:
        for old, new in replaced.items():
            example = example.replace(old, new)
        exec(compile(example, file, "exec"), script)
    return script


@pytest.mark.filterwarnings("ignore::geotiffy.InexactConversion")
def test_the_examples_in_the_readme_do_what_they_say(folder, capsys, surface):
    before = names(folder)
    run_examples("README.md", 3)
    printed = capsys.readouterr().out.splitlines()
    assert printed[0] == (
        "ETRS89 / UTM zone 33N (EPSG:25833) Bounds(west=391000.0, south=5817000.0, east=394000.0, north=5819000.0) m"
    )
    assert float(printed[2]) == pytest.approx(np.nanmean(surface.astype("f8")))
    assert printed[4].startswith("south 100.0 ") and printed[5] == "False"
    results = ["both.tif", "difference.tif", "height.tif", "lines.geojson", "site.geotiffy", "site.png", "slope.tif"]
    results += ["small.tif", "surface.old.tif", "surface.png"]
    assert names(folder) == sorted([*before, *results])
    for name in ["difference.tif", "height.tif"]:
        assert np.array_equal(geotiffy.open(name).read(), surface - 60, equal_nan=True)
    assert geotiffy.open("both.tif").bounds == (391000, 5817000, 393000, 5818000)
    check_edits(surface)


@pytest.mark.filterwarnings("ignore::geotiffy.InexactConversion")
def test_the_example_on_pypi_does_what_it_says(folder, surface):
    before = names(folder)
    run_examples("crates/python/README.md", 1)
    results = ["height.tif", "lines.geojson", "small.tif", "surface.old.tif", "surface.png"]
    assert names(folder) == sorted([*before, *results])
    assert np.array_equal(geotiffy.open("height.tif").read(), surface - 60, equal_nan=True)
    assert geotiffy.open("surface.tif").at(393250, 5817250).values == [98.5]


def check_edits(surface):
    """A level lake, and no heap."""
    assert np.array_equal(geotiffy.open("surface.old.tif").read(), surface, equal_nan=True)
    edited = geotiffy.open("surface.tif")
    assert edited.at(393250, 5817250).values == [98.5]
    assert np.abs(edited.read()[100:120, 50:70] - (surface[100:120, 50:70] - 50)).max() < 5


@pytest.mark.filterwarnings("ignore::geotiffy.InexactConversion")
def test_the_examples_in_the_guide_do_what_they_say(folder, capsys, surface, tiles):
    before = names(folder)
    with pytest.warns(geotiffy.IncompletePicture) as told:
        addresses = {"https://tiles.example.com/{z}/{x}/{y}.png": tiles.url, '"openstreetmap"': repr(tiles.url)}
        script = run_examples("docs/python.md", 14, **addresses)
    # The service in the project stands in for one that Geotiffy knows.
    notes = [str(it.message)[:40] for it in told if it.category is geotiffy.IncompletePicture]
    assert notes == ["the basemap the service given is left ou"]
    assert tiles.asked
    results = ["both.tif", "classes.tif", "detail.png", "doubled.tif", "feet.tif", "fields.tif", "flags.tif"]
    results += [
        "fields.png",
        "height.tif",
        "lines.dbf",
        "lines.prj",
        "lines.shp",
        "lines.shx",
        "map.png",
        "ndvi.tif",
        "part.tif",
    ]
    results += ["site.geotiffy", "site.png", "slope.tif", "small.tif", "surface.old.tif", "surface.png", "town.png"]
    results += ["viridis.png", "web.tif"]
    assert names(folder) == sorted([*before, *results])
    assert np.allclose(geotiffy.open("feet.tif").read(), surface / 0.3048, rtol=1e-6, equal_nan=True)
    assert np.array_equal(geotiffy.open("doubled.tif").read(), surface * 2, equal_nan=True)
    assert (geotiffy.open("ndvi.tif").read() == 0.5).all()
    assert script["picture"].shape == (1000, 1000, 4)
    check_edits(surface)
    edited = script["surface"]
    assert np.isnan(edited.at(391050, 5817050).values[0] or np.nan)
    assert edited.metadata == {"survey": "spring"} and edited.bands[0].name == "height"
    printed = capsys.readouterr().out
    assert "openstreetmap © OpenStreetMap contributors None" in printed and "100%" in printed
