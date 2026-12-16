"""Styles, basemaps and projects. Tiles come from a server on this computer."""

import json
import os
import pickle
import shutil
import signal
import sys
import threading
import time

import numpy as np
import pytest
from conftest import names, tile_colour

import geotiffy

HALF = np.pi * 6_378_137.0


def tile_area(level, x, y):
    side = 2 * HALF / 2**level
    return (x * side - HALF, HALF - (y + 1) * side, (x + 1) * side - HALF, HALF - y * side)


@pytest.fixture
def island(tmp_path):
    """The south west quarter of tile 10/520/368, in black and white, in its coordinate system."""
    west, south, east, north = tile_area(10, 520, 368)
    values = np.zeros((128, 128, 3), "uint8")
    values[::2] = 255
    path = tmp_path / "island.tif"
    bounds = (west, south, (west + east) / 2, (south + north) / 2)
    geotiffy.write(path, np.moveaxis(values, -1, 0), crs=3857, bounds=bounds)
    return path


def service(tiles, name="Mine", **options):
    return geotiffy.Basemap(name, tiles.url, **options)


def test_a_style_can_be_changed_and_given_back(hills, tmp_path):
    raster = geotiffy.open(hills)
    style = raster.style()
    ramp = style["show"]["ramp"]
    assert style["geotiffy_style"] == 1 and ramp["band"]["low"] < ramp["band"]["high"]
    assert np.array_equal(raster.picture(90, style=style), raster.picture(90))

    ramp["colours"] = "viridis"
    ramp["band"] |= {"range": "typed", "low": np.float64(0), "high": np.int64(100)}
    green = raster.picture(90, style=style)
    assert not np.array_equal(green, raster.picture(90))
    # Everything above 100 has the last colour.
    assert (green[-1, -1] == green[20, -1]).all()
    for path in [tmp_path / "green.json", tmp_path / "hills.tif.style.json"]:
        path.write_text(json.dumps(style, default=float))
    assert np.array_equal(raster.picture(90, style=tmp_path / "green.json"), green)
    # Beside the file, it is the usual one.
    assert raster.style() == raster.style(tmp_path / "green.json") == raster.style(style)
    assert np.array_equal(raster.picture(90), green)

    raster.save_picture(tmp_path / "green.png", 90, style=style)
    raster.colours(tmp_path / "green.tif", style)
    assert np.array_equal(geotiffy.open(tmp_path / "green.png").picture(), green)
    first = geotiffy.open(tmp_path / "green.tif").read(None, raw=True)[:3, -1, -1]
    assert np.array_equal(first, green[-1, -1, :3])


def test_the_ranges_of_a_style_are_found_for_each_raster(hills):
    style = {
        "geotiffy_style": 1,
        "show": {
            "ramp": {"band": {"number": 1, "range": "extremes", "within": "file"}, "colours": "batlow"},
        },
    }
    raster = geotiffy.open(hills)
    band = raster.style(style)["show"]["ramp"]["band"]
    assert (band["low"], band["high"]) == (raster.stats().lowest, raster.stats().highest)


def test_a_style_that_cannot_be_used_is_refused(hills, tmp_path):
    raster = geotiffy.open(hills)
    style = raster.style()
    style["show"]["ramp"]["band"]["number"] = 4
    for wrong, error, message in [
        (style, geotiffy.Error, r"cannot use the style for .*hills\.tif: "),
        ({}, geotiffy.Error, "cannot use the style: it is not a style made by Geotiffy"),
        ({"geotiffy_style": 1, "show": "nothing"}, geotiffy.Error, "cannot use the style: it is damaged"),
        ({"geotiffy_style": float("nan")}, ValueError, "JSON"),
        ({"geotiffy_style": raster}, TypeError, "a style has no Raster"),
        (5, TypeError, "a file or a dictionary, and not int"),
    ]:
        for use in [
            lambda wrong=wrong: raster.picture(style=wrong),
            lambda wrong=wrong: raster.colours(tmp_path / "no.tif", wrong),
            lambda wrong=wrong: raster.style(wrong),
        ]:
            with pytest.raises(error, match=message):
                use()
    assert names(tmp_path) == ["hills.tif"]


def test_a_basemap_is_drawn_under_a_raster(tiles, island, tmp_path):
    raster = geotiffy.open(island)
    alone = raster.picture((256, 256), area=tile_area(10, 520, 368))
    assert not alone[:128].any() and not alone[:, 128:].any() and (alone[128:, :128, 3] == 255).all()
    assert tiles.asked == []
    expected = np.where(alone[..., 3:] == 255, alone, np.array(tile_colour(10, 520, 368), "uint8"))
    basemap = service(tiles, credit="© me")
    shown = raster.picture((256, 256), area=tile_area(10, 520, 368), basemap=basemap)
    assert np.array_equal(shown, expected)
    # With those that touch its edges.
    asked = sorted(tiles.asked)
    assert asked == ["/10/520/368.png", "/10/520/369.png", "/10/521/368.png", "/10/521/369.png"]
    raster.save_picture(tmp_path / "map.png", (256, 256), tile_area(10, 520, 368), basemap=basemap)
    saved = geotiffy.open(tmp_path / "map.png")
    assert np.array_equal(np.moveaxis(saved.read(None, raw=True), 0, -1), expected)
    assert "© me".encode() in (tmp_path / "map.png").read_bytes()
    # It was kept on the disk.
    assert sorted(tiles.asked) == asked

    # The size is that without a basemap, and the address alone is enough.
    assert raster.picture(100, basemap=tiles.url).shape == raster.picture(100).shape
    for size, area in [(5000, None), (90, (0, 0, 20, 10))]:
        assert raster.picture(size, area, basemap=basemap).shape == raster.picture(size, area).shape
    # Also under edits, and on another map.
    with raster.edit() as edit:
        edit.set(None, everywhere=True)
        view = edit.view().picture((256, 256), area=tile_area(10, 520, 368), basemap=basemap)
        assert (view == tile_colour(10, 520, 368)).all()
        edit.close()
    turned = raster.picture((50, 50), area=(2.82, 45.0, 2.83, 45.01), crs=4326, basemap=basemap)
    assert (turned[..., 3] == 255).all()
    level = int(turned[25, 25, 0]) // 10
    assert level > 10 and turned[25, 25, 1] == int((2.82505 + 180) / 360 * 2**level) % 256


def test_a_picture_without_all_its_tiles_is_told(tiles, island, hills, tmp_path):
    raster = geotiffy.open(island)
    tiles.status = 500
    basemap = service(tiles)
    with pytest.warns(geotiffy.IncompletePicture, match="4 of the 4 tiles of Mine are missing") as told:
        raster.picture((256, 256), area=tile_area(10, 520, 368), basemap=basemap)
        raster.save_picture(tmp_path / "map.png", (256, 256), tile_area(10, 520, 368), basemap=basemap)
        project = geotiffy.Project([geotiffy.Layer(basemap=basemap)], crs=3857, view=tile_area(10, 520, 368))
        project.picture((256, 256))
        project.save_picture(tmp_path / "project.png", (256, 256))
    assert len(told) == 4 and all(it.filename == __file__ for it in told)
    geotiffy.write(tmp_path / "nowhere.tif", np.zeros((5, 5)))
    with pytest.raises(geotiffy.Error, match="it has no coordinate system"):
        geotiffy.open(tmp_path / "nowhere.tif").picture(basemap=basemap)


def test_waiting_for_tiles_ends_with_an_interruption(tiles, island):
    """As Ctrl+C does. A server that does not answer must not hold a script."""
    tiles.delay = 3
    raster = geotiffy.open(island)
    layers, area = [geotiffy.Layer(basemap=service(tiles))], tile_area(12, 2000, 1300)
    for draw in [
        lambda: raster.picture((256, 256), area=area, basemap=service(tiles)),
        geotiffy.Project(layers, crs=3857, view=area).picture,
    ]:
        timer = threading.Timer(0.5, signal.raise_signal, [signal.SIGINT])
        start = time.monotonic()
        with pytest.raises(KeyboardInterrupt):
            timer.start()
            draw()
        assert time.monotonic() - start < 2
    assert raster.read().shape == (128, 128)


def test_a_basemap_says_what_it_is(tiles):
    known = {basemap.key: basemap for basemap in geotiffy.basemaps()}
    assert known.keys() == {"openstreetmap", "sentinel-2-cloudless"}
    assert "OpenStreetMap" in known["openstreetmap"].credit and known["openstreetmap"].link.startswith("https://")
    assert "non-commercial" in known["sentinel-2-cloudless"].terms
    basemap = geotiffy.Basemap(" Mine ", tiles.url + "?key=secret", 12, " me ")
    assert (basemap.name, basemap.finest_level, basemap.credit, basemap.key) == ("Mine", 12, "me", None)
    assert "secret" not in repr(basemap) and basemap.url.endswith("?key=secret")
    assert pickle.loads(pickle.dumps(basemap)) == basemap
    for arguments, error, message in [
        (("", tiles.url), geotiffy.Error, "needs a name"),
        (("a", "https://example.com/tiles"), geotiffy.Error, "needs {z}, {x} and {y}"),
        (("a", "file:///{z}/{x}/{y}.png"), geotiffy.Error, "starts with https://"),
        (("a", tiles.url, 23), ValueError, "from 0 to 22"),
        (("a", tiles.url, -1), ValueError, "from 0 to 22"),
    ]:
        with pytest.raises(error, match=message):
            geotiffy.Basemap(*arguments)


def test_a_word_that_names_no_basemap_is_refused(hills):
    with pytest.raises(ValueError, match="choose openstreetmap or sentinel-2-cloudless"):
        geotiffy.open(hills).picture(basemap="openstreetmaps")
    with pytest.raises(TypeError, match="and not int"):
        geotiffy.Layer(basemap=5)


def test_a_project_shows_its_layers_over_each_other(tiles, island, tmp_path):
    area = tile_area(10, 520, 368)
    below = np.full((1, 4, 4), 100, "uint8")
    geotiffy.write(tmp_path / "grey.tif", below, crs=3857, bounds=area)
    grey = geotiffy.Layer(tmp_path / "grey.tif", style={"geotiffy_style": 1, "show": as_stored()})
    project = geotiffy.Project([geotiffy.Layer(geotiffy.open(island)), grey])
    assert [layer.name for layer in project.layers] == ["island", "grey"]
    picture = project.picture((256, 256))
    alone = geotiffy.open(island).picture((256, 256), area=area)
    assert np.array_equal(picture, np.where(alone[..., 3:] == 255, alone, np.uint8([100, 100, 100, 255])))

    project.layers[0].opacity = 0.5
    assert set(np.unique(project.picture((256, 256))[128:, :128, 0])) <= {50, 177, 178}
    project.layers[0].visible = False
    assert (project.picture((256, 256)) == [100, 100, 100, 255]).all()
    project.layers.reverse()
    project.layers[1].visible, project.layers[1].opacity = True, 1
    assert (project.picture((256, 256)) == [100, 100, 100, 255]).all()
    project.layers.pop(0)
    project.layers.append(geotiffy.Layer(basemap=service(tiles)))
    project.view = area
    expected = np.where(alone[..., 3:] == 255, alone, np.uint8(tile_colour(10, 520, 368)))
    assert np.array_equal(project.picture((256, 256)), expected)
    project.save_picture(tmp_path / "map.png", (256, 256))
    assert np.array_equal(geotiffy.open(tmp_path / "map.png").picture((256, 256)), expected)
    with pytest.raises(geotiffy.Error, match="exists already"):
        project.save_picture(tmp_path / "map.png")
    project.save_picture(tmp_path / "map.png", 60, overwrite=True)
    assert geotiffy.open(tmp_path / "map.png").width == 60
    # The longer side, and no finer than the finest layer: the view is twice as wide as the island, with its 128 pixels.
    assert project.picture(100).shape == (100, 100, 4) and project.picture(9000).shape == (256, 256, 4)

    project.crs, project.view = "EPSG:4326", None
    assert project.crs.epsg == 4326 and project.view is None
    assert project.picture(200).shape != geotiffy.open(island).picture(200).shape


def as_stored():
    band = {"number": 1, "range": "as_stored", "within": "file"}
    return {"bands": {"red": band, "green": band, "blue": band}}


def test_a_project_is_saved_and_opened_again(tiles, hills, island, tmp_path, monkeypatch):
    style = geotiffy.open(hills).style()
    style["show"]["ramp"]["colours"] = "viridis"
    monkeypatch.chdir(tmp_path)
    layers = [
        geotiffy.Layer("hills.tif", name="Hügel", visible=False, opacity=0.25, style=style),
        geotiffy.Layer("island.tif"),
        geotiffy.Layer(basemap="openstreetmap"),
        geotiffy.Layer(basemap=geotiffy.Basemap("Mine", tiles.url + "?key=secret", 12, "me"), visible=False),
    ]
    project = geotiffy.Project(layers, crs=3857, view=tile_area(10, 520, 368))
    project.save("site.geotiffy")
    with pytest.raises(geotiffy.Error, match="exists already"):
        project.save("site.geotiffy")
    project.save("site.geotiffy", overwrite=True)
    text = (tmp_path / "site.geotiffy").read_text("utf-8")
    assert "secret" not in text
    assert [layer.get("file") for layer in json.loads(text)["layers"]] == ["hills.tif", "island.tif", None, None]

    # From another folder too.
    expected = geotiffy.Project([layers[1]]).picture(50)
    monkeypatch.chdir(tmp_path.parent)
    assert np.array_equal(geotiffy.Project([layers[1]]).picture(50), expected)
    opened = geotiffy.open_project(tmp_path / "site.geotiffy")
    assert opened.crs.epsg == 3857 and opened.view == pytest.approx(project.view)
    found = [(layer.name, layer.visible, layer.opacity, layer.file) for layer in opened.layers]
    assert found == [
        ("Hügel", False, 0.25, str(hills)),
        ("island", True, 1, str(island)),
        ("OpenStreetMap", True, 1, None),
        ("Mine", False, 1, None),
    ]
    assert opened.layers[0].style == style and opened.layers[1].style == geotiffy.open(island).style()
    assert opened.layers[2].basemap == geotiffy.basemaps()[0]
    mine = opened.layers[3].basemap
    assert (mine.url, mine.finest_level, mine.credit, mine.is_from_project) == (tiles.url, 12, "me", True)
    opened.layers.pop(2)
    again = tmp_path / "again.geotiffy"
    opened.save(again)
    assert geotiffy.open_project(again).layers[2].basemap == mine
    # Files that are gone are missed when they are drawn.
    os.remove(island)
    with pytest.raises(geotiffy.Error, match=r"cannot draw .*island\.tif"):
        geotiffy.open_project(again).picture()


def test_a_project_alone_never_connects_to_the_addresses_it_names(tiles, island, tmp_path):
    path = tmp_path / "site.geotiffy"
    mine = geotiffy.Basemap("Mine", tiles.url + "?key=secret")
    layers = [geotiffy.Layer(island), geotiffy.Layer(basemap=mine)]
    geotiffy.Project(layers, view=tile_area(10, 520, 368)).save(path)
    opened = geotiffy.open_project(path)
    named = opened.layers[1].basemap
    for draw in [opened.picture, lambda: opened.save_picture(tmp_path / "map.png")]:
        with pytest.warns(geotiffy.IncompletePicture, match="the basemap Mine is left out"):
            draw()
    with pytest.raises(geotiffy.Error, match="only a project names the basemap Mine"):
        geotiffy.open(island).picture(basemap=named)
    assert tiles.asked == []
    # The script can allow it.
    opened.layers[1] = geotiffy.Layer(basemap=mine)
    opened.picture((256, 256))
    assert "/10/520/368.png?key=secret" in tiles.asked


@pytest.mark.skipif(sys.platform != "win32", reason="only Windows reaches other computers by the name of a file")
def test_files_on_other_computers_have_to_be_allowed(hills, tmp_path):
    path = tmp_path / "site.geotiffy"
    geotiffy.Project([geotiffy.Layer(r"\\127.0.0.1\none\hills.tif", style=geotiffy.open(hills).style())]).save(path)
    with pytest.raises(geotiffy.Error, match=r"other computers: 127\.0\.0\.1\. If you trust it"):
        geotiffy.open_project(path)
    [layer] = geotiffy.open_project(path, other_computers=True).layers
    assert layer.file == r"\\127.0.0.1\none\hills.tif"


def test_mistakes_in_a_project_are_refused(tiles, hills, tmp_path):
    with pytest.raises(ValueError, match="either a file or a basemap"):
        geotiffy.Layer()
    with pytest.raises(ValueError, match="either a file or a basemap"):
        geotiffy.Layer(hills, basemap="openstreetmap")
    with pytest.raises(ValueError, match="a basemap has none"):
        geotiffy.Layer(basemap="openstreetmap", style={})
    with geotiffy.open(hills).edit() as edit, pytest.raises(geotiffy.Error, match="save them first"):
        geotiffy.Layer(edit.view())
    layer = geotiffy.Layer(hills)
    for project, error, message in [
        (geotiffy.Project(), geotiffy.Error, "shows nothing to draw"),
        (geotiffy.Project([geotiffy.Layer(hills, visible=False)]), geotiffy.Error, "shows nothing to draw"),
        (geotiffy.Project([geotiffy.Layer(hills, opacity=1.5)]), ValueError, "from 0 to 1"),
        (geotiffy.Project([geotiffy.Layer(hills, opacity=float("nan"))]), ValueError, "from 0 to 1"),
        (geotiffy.Project([str(hills)]), TypeError, "make one with geotiffy.Layer"),
        (geotiffy.Project([geotiffy.Layer(basemap=service(tiles))]), geotiffy.Error, "no coordinate system"),
    ]:
        with pytest.raises(error, match=message):
            project.picture()
    path = tmp_path / "site.geotiffy"
    with pytest.raises(geotiffy.Error, match="more than 1000 layers"):
        geotiffy.Project([geotiffy.Layer(hills, style=geotiffy.open(hills).style())] * 1001).save(path)
    with pytest.raises(geotiffy.Error, match="layer 2 has too long a name"):
        geotiffy.Project([layer, geotiffy.Layer(hills, name="x" * 1001)]).save(path)
    with pytest.raises(geotiffy.Error, match="its view has no end"):
        geotiffy.Project([layer], view=(0, 0, float("inf"), 1)).save(path)
    with pytest.raises(geotiffy.Error, match="cannot open the project"):
        geotiffy.open_project(path)
    with pytest.raises(geotiffy.Error, match=r"cannot open the project .* damaged"):
        geotiffy.open_project(hills)
    # A picture never takes the place of a file that it shows.
    with pytest.raises(geotiffy.Error, match=r"must end in \.png"):
        geotiffy.open(hills).save_picture(hills, overwrite=True)
    style, hills = tmp_path / "style.png", shutil.copy(hills, tmp_path / "hills.png")
    style.write_text(json.dumps(geotiffy.open(hills).style()))
    project = geotiffy.Project([geotiffy.Layer(hills, style=style)])
    for source in [hills, style]:
        with pytest.raises(geotiffy.Error, match="the file being read"):
            project.save_picture(source, overwrite=True)
        with pytest.raises(geotiffy.Error, match="the file being read"):
            geotiffy.open(hills).save_picture(source, style=style, overwrite=True)
    assert names(tmp_path) == ["hills.png", "hills.tif", "style.png"]
