"""Files of points, lines and polygons: what they hold, their pictures, and as layers of projects."""

import json
import os

import numpy as np
import pytest

import geotiffy

RED = (230, 25, 75)


def seen(picture):
    """What shows of a picture: the colour of a pixel that is see-through does not."""
    return picture[..., :3] * (picture[..., 3:] > 0), picture[..., 3]


def same(one, other):
    return all(np.array_equal(a, b) for a, b in zip(seen(one), seen(other), strict=True))


def collection(*features):
    features = [{"type": "Feature", "properties": properties, "geometry": shape} for shape, properties in features]
    return json.dumps({"type": "FeatureCollection", "features": features})


def square(west, south, east, north):
    corners = [[west, south], [east, south], [east, north], [west, north], [west, south]]
    return {"type": "Polygon", "coordinates": [corners]}


@pytest.fixture
def field(tmp_path):
    """A square in degrees, in the middle of the hills, and a point in it."""
    path = tmp_path / "field.geojson"
    spot = {"type": "Point", "coordinates": [3.019, 44.9955, 12.5]}
    inside = square(3.012, 44.993, 3.026, 44.998)
    path.write_text(collection((inside, {"name": "North", "trees": 12, "yield": 3.5}), (spot, {"name": "Well"})))
    return path


def test_a_vector_file_says_what_it_holds(field, hills):
    fields = geotiffy.open_vector(field)
    assert (fields.path, fields.format) == (str(field), "GeoJSON")
    assert fields.crs.epsg == 4326
    assert tuple(fields.bounds) == (3.012, 44.993, 3.026, 44.998)
    assert (fields.feature_count, fields.with_points, fields.with_lines, fields.with_polygons) == (2, 1, 0, 1)
    assert (fields.without_place, fields.corner_count, fields.heights) == (0, 6, (12.5, 12.5))
    columns = [(column.name, column.kind) for column in fields.columns]
    assert columns == [("name", "text"), ("trees", "whole number"), ("yield", "number")]
    assert "2 features" in repr(fields)

    with pytest.raises(geotiffy.Error, match=r"gone\.geojson"):
        geotiffy.open_vector(field.with_name("gone.geojson"))
    field.write_text("{")
    with pytest.raises(geotiffy.Error, match=r"field\.geojson"):
        geotiffy.open_vector(field)
    with pytest.raises(geotiffy.Error, match=r"hills\.tif"):
        geotiffy.open_vector(hills)


def test_a_vector_file_is_drawn_whole_in_the_look_it_is_given(field, tmp_path):
    fields = geotiffy.open_vector(field)
    picture = fields.picture(280)
    # Fourteen to five, in a margin of 4 pixels that holds the outer half of the outline.
    assert picture.shape == (105, 280, 4)
    # The fill lets what is below through, the point in it and the outline hide more.
    red, green, blue, opacity = picture[20, 60]
    assert (red, green, blue) == RED and 40 < opacity < 90
    assert picture[52, 140, 3] > 200 and picture[52, 2:7, 3].max() > opacity
    # Nothing is cut: the edge of the picture is empty.
    assert not picture[0, :, 3].any() and not picture[:, 0, 3].any() and not picture[-1, :, 3].any()

    blue = geotiffy.VectorStyle("#0082C8", line_width=0, point_size=0, fill=1)
    picture = fields.picture((50, 20), blue)
    assert picture.shape == (20, 50, 4)
    assert (picture == (0, 130, 200, 255)).all()

    fields.save_picture(tmp_path / "field.png", 280)
    assert np.array_equal(geotiffy.open(tmp_path / "field.png").picture(280), fields.picture(280))
    with pytest.raises(geotiffy.Error, match="exists already"):
        fields.save_picture(tmp_path / "field.png")
    with pytest.raises(geotiffy.Error):
        fields.save_picture(field, overwrite=True)
    assert field.read_text().startswith('{"type"')
    with pytest.raises(TypeError, match="VectorStyle"):
        fields.picture(style={"geotiffy_style": 1})


def test_a_look_that_makes_no_sense_is_refused():
    for wrong in [{"colour": "red"}, {"colour": "#12345"}, {"colour": 5}, {"line_width": 101}, {"point_size": -1}]:
        with pytest.raises(ValueError):
            geotiffy.VectorStyle(**wrong)
    with pytest.raises(ValueError, match="fill"):
        geotiffy.VectorStyle(fill=float("nan"))


def test_a_project_shows_vector_layers_on_its_rasters_and_keeps_them(field, hills, tmp_path):
    alone = geotiffy.Project([geotiffy.Layer(hills)]).picture(300)
    look = geotiffy.VectorStyle("#0082c8", line_width=2, point_size=0, fill=1)
    project = geotiffy.Project([geotiffy.Layer(field, style=look, opacity=0.5), geotiffy.Layer(hills)])
    both = project.picture(300)
    assert both.shape == alone.shape == (100, 300, 4)
    # The square lies in the middle of the hills, which are in metres, and nowhere else.
    changed = (seen(both)[0] != seen(alone)[0]).any(axis=2)
    columns = np.nonzero(changed)[1]
    assert changed[50, 150] and not changed[5, 5] and not changed[95, 295]
    assert 80 < columns.min() < 110 and 190 < columns.max() < 220
    assert both[50, 150, 2] > alone[50, 150, 2]

    project.save(tmp_path / "site.geotiffy")
    kept = json.loads((tmp_path / "site.geotiffy").read_text())
    assert kept["geotiffy_project"] == 3
    assert kept["layers"][0]["vector"] == {"colour": "#0082c8", "line_width": 2.0, "point_size": 0.0, "fill": 1.0}
    again = geotiffy.open_project(tmp_path / "site.geotiffy")
    layer = again.layers[0]
    assert (layer.file, layer.style, layer.opacity, layer.crs) == (str(field), look, 0.5, None)
    assert np.array_equal(again.picture(300), both)

    # Without a look, each such layer has another colour.
    usual = geotiffy.Project([geotiffy.Layer(field), geotiffy.Layer(field), geotiffy.Layer(hills)])
    usual.save(tmp_path / "usual.geotiffy")
    colours = [layer.style.colour for layer in geotiffy.open_project(tmp_path / "usual.geotiffy").layers[:2]]
    assert colours == ["#e6194b", "#0082c8"]


def test_a_file_without_a_coordinate_system_lies_where_its_layer_says(hills, tmp_path):
    lines = tmp_path / "lines.dxf"
    geotiffy.open(hills).contours(lines, 100)
    assert geotiffy.open_vector(lines).crs is None
    degrees = {"crs": 4326, "view": (3.0, 44.98, 3.04, 45.0)}
    alone = geotiffy.Project([geotiffy.Layer(hills)], **degrees).picture(200)
    placed = geotiffy.Project([geotiffy.Layer(lines, crs=32631), geotiffy.Layer(hills)], **degrees)
    assert not same(placed.picture(200), alone)
    # Taken to be in degrees, as the map is, its metres are nowhere near.
    lost = geotiffy.Project([geotiffy.Layer(lines), geotiffy.Layer(hills)], **degrees)
    assert same(lost.picture(200), alone)

    placed.save(tmp_path / "placed.geotiffy")
    again = geotiffy.open_project(tmp_path / "placed.geotiffy")
    assert again.layers[0].crs.epsg == 32631
    assert np.array_equal(again.picture(200), placed.picture(200))


def test_looks_and_files_of_the_wrong_kind_are_refused(field, hills):
    raster_style = geotiffy.open(hills).style()
    for layer in [
        geotiffy.Layer(field, style=raster_style),
        geotiffy.Layer(hills, style=geotiffy.VectorStyle()),
        geotiffy.Layer(hills, crs=4326),
    ]:
        with pytest.raises(geotiffy.Error, match="points, lines and polygons"):
            geotiffy.Project([layer]).picture(50)
    with pytest.raises(ValueError, match="basemap"):
        geotiffy.Layer(basemap="openstreetmap", crs=4326)
    with pytest.raises(geotiffy.Error, match=r"gone\.geojson"):
        geotiffy.Project([geotiffy.Layer(field.with_name("gone.geojson"))]).picture(50)


def test_a_vector_file_is_known_by_its_name_and_found_again_from_another_folder(field, tmp_path, monkeypatch):
    other = field.with_suffix(".txt")
    other.write_text(field.read_text())
    with pytest.raises(geotiffy.Error, match=r"field\.txt: .* is known by its name"):
        geotiffy.open_vector(other)

    monkeypatch.chdir(tmp_path)
    fields = geotiffy.open_vector("field.geojson")
    assert os.path.isabs(fields.path) and os.path.samefile(fields.path, field)
    before = fields.picture(100)
    (tmp_path / "elsewhere").mkdir()
    monkeypatch.chdir(tmp_path / "elsewhere")
    assert np.array_equal(fields.picture(100), before)


def test_a_look_comes_back_from_a_project_as_it_was_given(field, tmp_path):
    look = geotiffy.VectorStyle(colour="#0082C8", line_width=1.1, point_size=7.3, fill=0.3)
    assert look.colour == "#0082c8"
    geotiffy.Project([geotiffy.Layer(field, style=look)]).save(tmp_path / "site.geotiffy")
    assert geotiffy.open_project(tmp_path / "site.geotiffy").layers[0].style == look

    # A project is no way around the name either.
    renamed = (tmp_path / "site.geotiffy").read_text().replace("field.geojson", "field.txt")
    (tmp_path / "renamed.geotiffy").write_text(renamed)
    with pytest.raises(geotiffy.Error, match="its file is not named as one"):
        geotiffy.open_project(tmp_path / "renamed.geotiffy")


def test_a_picture_of_a_file_names_it_when_it_holds_nothing_to_draw(tmp_path):
    empty = tmp_path / "empty.geojson"
    empty.write_text(collection((None, {"name": "nowhere"})))
    nothing = geotiffy.open_vector(empty)
    assert (nothing.feature_count, nothing.without_place, nothing.bounds) == (1, 1, None)
    with pytest.raises(geotiffy.Error, match=r"empty\.geojson: it holds no points, lines or polygons"):
        nothing.picture(100)
