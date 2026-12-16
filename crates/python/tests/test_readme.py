import re
from pathlib import Path

import numpy as np
import pytest
from conftest import names, write_polygons

import geotiffy

README = Path(__file__).parents[3] / "README.md"


@pytest.mark.filterwarnings("ignore::geotiffy.InexactConversion")
def test_the_examples_in_the_readme_do_what_they_say(tmp_path, monkeypatch, capsys, heights):
    place = {"crs": 25833, "bounds": (391000, 5817000, 394000, 5819000)}
    surface = np.full((1500, 1200), 100, "float32")
    surface[:200, :300] += heights
    geotiffy.write(tmp_path / "surface.tif", surface, units="m", **place)
    geotiffy.write(tmp_path / "ground.tif", np.full_like(surface, 60), **place)
    for name, west in [("west.tif", 391000), ("east.tif", 392000)]:
        bounds = (west, 5817000, west + 1000, 5818000)
        geotiffy.write(tmp_path / name, np.full((100, 100), west, "float32"), crs=25833, bounds=bounds)
    corners = [(393000, 5817000), (393500, 5817000), (393500, 5817500), (393000, 5817500)]
    write_polygons(tmp_path / "fields.geojson", {"name": "south", "corners": corners}, epsg=25833, column="field")
    monkeypatch.chdir(tmp_path)
    examples = re.findall(r"^```python\n(.*?)^```", README.read_text(encoding="utf8"), re.DOTALL | re.MULTILINE)
    assert len(examples) == 3
    script = {}
    for example in examples:
        exec(example, script)

    printed = capsys.readouterr().out.splitlines()
    assert printed[0] == (
        "ETRS89 / UTM zone 33N (EPSG:25833) Bounds(west=391000.0, south=5817000.0, east=394000.0, north=5819000.0) m"
    )
    assert float(printed[2]) == pytest.approx(np.nanmean(surface.astype("f8")))
    assert printed[4].startswith("south 100.0 ")
    sources = ["east.tif", "fields.geojson", "ground.tif", "surface.tif", "west.tif"]
    results = ["both.tif", "classes.tif", "difference.tif", "feet.tif", "filled.tif", "height.tif"]
    results += ["lines.geojson", "slope.tif", "small.tif", "surface.png"]
    assert names(tmp_path) == sorted([*sources, *results])
    assert np.array_equal(geotiffy.open("difference.tif").read(), surface - 60, equal_nan=True)
    assert geotiffy.open("both.tif").bounds == (391000, 5817000, 393000, 5818000)
    assert np.array_equal(geotiffy.open("height.tif").read(), surface - 60, equal_nan=True)
    feet = geotiffy.open("feet.tif")
    assert feet.bands[0].unit == "ft"
    assert np.allclose(feet.read(), surface / 0.3048, rtol=1e-6, equal_nan=True)
