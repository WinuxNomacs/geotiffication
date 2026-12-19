"""Maps of several layers, and the files that keep them."""

from __future__ import annotations

import json
import os
from collections.abc import Iterable
from pathlib import PurePath
from typing import Any

import numpy as np
import numpy.typing as npt

from . import _engine
from ._basics import Bounds, Path, to_bounds, to_path
from ._crs import AnyCrs, Crs, definition, to_crs
from ._looks import Basemap, Style, VectorStyle, to_basemap, to_look, to_service, warn_of
from ._raster import Raster, to_pixels, to_sides


class Layer:
    """A raster, a file of points, lines and polygons, or a basemap on a map.

    geotiffy.Layer("dsm.tif", opacity=0.5)
    geotiffy.Layer("fields.geojson", style=geotiffy.VectorStyle("#0082c8"))
    geotiffy.Layer(basemap="openstreetmap")
    """

    def __init__(
        self,
        file: Path | Raster | None = None,
        *,
        name: str | None = None,
        visible: bool = True,
        opacity: float = 1.0,
        style: Style | VectorStyle | None = None,
        basemap: Basemap | str | None = None,
        crs: AnyCrs | None = None,
    ) -> None:
        """
        file: the file that it shows, as it is on the disk when a picture is drawn: a raster, or a GeoJSON, Shapefile or DXF
            file, which is known by its name.
        name: without it, that of the file or the basemap.
        opacity: from 0, which is see-through, to 1.
        style: of a raster, without it the one kept beside the file, or else the first look. Points, lines and polygons take
            a `VectorStyle`, and without it each such layer of a project has another colour.
        basemap: as for `Raster.picture`, in place of a file.
        crs: what the numbers of a GeoJSON, Shapefile or DXF file are in when the file names no coordinate system. Without
            it, they are taken to be in that of the map.
        """
        if (file is None) == (basemap is None):
            raise ValueError("a layer is either a file or a basemap")
        if basemap is not None and style is not None:
            raise ValueError("a style is for a file, and a basemap has none")
        if basemap is not None and crs is not None:
            raise ValueError(
                "a coordinate system is for a file of points, lines and polygons, and a basemap has its own"
            )
        self._file = None if file is None else to_file(file)
        self._basemap = None if basemap is None else to_basemap(basemap)
        self.name = name if name is not None else self._usual_name()
        self.visible = visible
        self.opacity = opacity
        self.style = style
        self.crs = None if crs is None else to_crs(crs)

    @property
    def file(self) -> str | None:
        """Whole. `None` for a basemap."""
        return self._file

    @property
    def basemap(self) -> Basemap | None:
        return self._basemap

    def __repr__(self) -> str:
        shows = repr(self.file) if self.basemap is None else f"basemap={self.basemap.name!r}"
        hidden = "" if self.visible else ", visible=False"
        return f"geotiffy.Layer({shows}, name={self.name!r}, opacity={self.opacity}{hidden})"

    def _usual_name(self) -> str:
        return self._basemap.name if self._basemap is not None else PurePath(self._file or "").stem

    def _given(self) -> dict[str, Any]:
        opacity = float(self.opacity)
        if not 0 <= opacity <= 1:
            raise ValueError(f"an opacity goes from 0 to 1, and is not {opacity}")
        style = self.style
        vector = style._given() if isinstance(style, VectorStyle) else None
        return {
            "name": str(self.name),
            "visible": bool(self.visible),
            "opacity": opacity,
            "file": self._file,
            "style": to_look(None if isinstance(style, VectorStyle) else style),
            "basemap": to_service(self._basemap),
            "vector": vector,
            "assumed": None if self.crs is None else definition(to_crs(self.crs)),
        }


class Project:
    """A map: layers over each other. The window opens what `save` writes, and saves what `geotiffy.open_project` reads.

    project = geotiffy.Project([geotiffy.Layer("trees.tif", opacity=0.5), geotiffy.Layer("dsm.tif")])
    project.save_picture("site.png", 2000)
    project.save("site.geotiffy")
    """

    def __init__(
        self,
        layers: Iterable[Layer] = (),
        *,
        crs: AnyCrs | None = None,
        view: tuple[float, float, float, float] | None = None,
    ) -> None:
        """
        layers: from the top down.
        crs: the coordinate system of the map. Without it, that of the lowest raster that has one, or else of the lowest file
            of points, lines and polygons.
        view: the west, south, east and north of the part that it shows, in the coordinates of the map. Without it, all that the
            rasters and the points, lines and polygons cover.
        """
        self.layers = list(layers)
        self._crs = None if crs is None else to_crs(crs)
        self._view = None if view is None else to_bounds(view)

    @property
    def crs(self) -> Crs | None:
        return self._crs

    @crs.setter
    def crs(self, crs: AnyCrs | None) -> None:
        self._crs = None if crs is None else to_crs(crs)

    @property
    def view(self) -> Bounds | None:
        return self._view

    @view.setter
    def view(self, view: tuple[float, float, float, float] | None) -> None:
        self._view = None if view is None else to_bounds(view)

    def picture(self, size: int | tuple[int, int] = 1024) -> npt.NDArray[np.uint8]:
        """Draws the shown layers over each other. The result has rows, columns, and red, green, blue and opacity.

        size: the longer side in pixels, or the width and height. The longer side is never finer than the finest layer.
        """
        width, height, pixels, is_rough, notes = _engine.draw_project(self._given(), to_sides(size))
        warn_of(is_rough, notes)
        return to_pixels(width, height, pixels)

    def save_picture(self, path: Path, size: int | tuple[int, int] = 1024, *, overwrite: bool = False) -> None:
        """Writes what `picture` draws to a PNG file, with the credits of its basemaps as its copyright."""
        warn_of(*_engine.save_project_picture(self._given(), to_path(path), to_sides(size), overwrite))

    def save(self, path: Path, *, overwrite: bool = False) -> None:
        """Writes the project to a file, whose name ends in `.geotiffy`. It holds the styles, and the names of the files."""
        _engine.save_project(self._given(), to_path(path), overwrite)

    def __repr__(self) -> str:
        return f"<geotiffy.Project: {len(self.layers)} layers, {self.crs}>"

    def _given(self) -> dict[str, Any]:
        layers = list(self.layers)
        for layer in layers:
            if not isinstance(layer, Layer):
                raise TypeError(f"a project has layers, and not {type(layer).__name__}: make one with geotiffy.Layer")
        return {"crs": definition(self.crs), "view": self.view, "layers": [layer._given() for layer in layers]}


def open_project(path: Path, *, other_computers: bool = False) -> Project:
    """Reads a project that was saved by the window, or by `Project.save`. Its files can be missing until they are drawn.

    other_computers: whether its files may lie on other computers than the project. Opening such a file connects to that
        computer, and Windows offers it your login.
    """
    loaded, computers = _engine.load_project(to_path(path))
    if computers and not other_computers:
        raise _engine.Error(
            f"the project names files on other computers: {', '.join(computers)}. If you trust it, open it with "
            "other_computers=True"
        )
    project = Project(view=loaded["view"])
    project._crs = None if loaded["crs"] is None else Crs(*loaded["crs"])
    project.layers = [to_layer(about) for about in loaded["layers"]]
    return project


def to_layer(about: dict[str, Any]) -> Layer:
    basemap = about["basemap"]
    style: Style | VectorStyle | None = None if about["style"] is None else json.loads(about["style"])
    if about["vector"] is not None:
        style = VectorStyle(*about["vector"])
    layer = Layer(
        about["file"],
        name=about["name"],
        visible=about["visible"],
        opacity=about["opacity"],
        style=style,
        basemap=None if basemap is None else Basemap._of(basemap),
    )
    layer.crs = None if about["assumed"] is None else Crs(*about["assumed"])
    return layer


def to_file(file: Path | Raster) -> str:
    """Whole, for a script that goes to another folder."""
    if isinstance(file, Raster):
        file._check_is_file("shown in a project")
        return file.path
    return os.path.abspath(to_path(file))
