import re
from pathlib import Path

import numpy as np
from conftest import names

import geotiffy

README = Path(__file__).parents[3] / "README.md"


def test_the_examples_in_the_readme_do_what_they_say(tmp_path, monkeypatch, capsys, heights):
    place = {"crs": 25833, "bounds": (391000, 5817000, 394000, 5819000)}
    surface = np.full((1500, 1200), 100, "float32")
    surface[:200, :300] += heights
    geotiffy.write(tmp_path / "surface.tif", surface, units="m", **place)
    geotiffy.write(tmp_path / "ground.tif", np.full_like(surface, 60), **place)
    monkeypatch.chdir(tmp_path)
    examples = re.findall(r"^```python\n(.*?)^```", README.read_text(encoding="utf8"), re.DOTALL | re.MULTILINE)
    assert len(examples) == 2
    script = {}
    for example in examples:
        exec(example, script)

    assert capsys.readouterr().out.splitlines()[0] == (
        "ETRS89 / UTM zone 33N (EPSG:25833) Bounds(west=391000.0, south=5817000.0, east=394000.0, north=5819000.0) m"
    )
    results = ["degrees.tif", "feet.tif", "height.tif", "surface.png"]
    assert names(tmp_path) == sorted([*results, "ground.tif", "surface.tif"])
    assert np.array_equal(geotiffy.open("height.tif").read(), surface - 60, equal_nan=True)
    feet = geotiffy.open("feet.tif")
    assert feet.bands[0].unit == "ft"
    assert np.allclose(feet.read(), surface / 0.3048, rtol=1e-6, equal_nan=True)
