"""Files of points, lines and polygons."""

from __future__ import annotations

import os
from dataclasses import dataclass

import numpy as np
import numpy.typing as npt

from . import _engine
from ._basics import Bounds, Path, to_path
from ._crs import Crs
from ._looks import Basemap, VectorStyle
from ._projects import Layer, Project


@dataclass(frozen=True)
class Column:
    """What a file knows about each of its features, beside its shape."""

    name: str
    kind: str
    """What it holds: "text", "whole number" or "number"."""


class Vector:
    """What a GeoJSON, Shapefile or DXF file holds, as it was when `geotiffy.open_vector` read it.

    fields = geotiffy.open_vector("fields.geojson")
    print(fields.feature_count, fields.crs, fields.bounds)
    fields.save_picture("fields.png", 2000)
    """

    def __init__(self, path: Path) -> None:
        about = _engine.describe_vector(to_path(path))
        self.path: str = os.fspath(about["path"])
        self.format: str = about["format"]
        """The kind of file, such as "GeoJSON" or "Shapefile"."""
        self.file_size: int = about["file_size"]
        """In bytes, with the files that belong to it."""
        self.crs: Crs | None = None if about["crs"] is None else Crs(*about["crs"])
        self.bounds: Bounds | None = None if about["bounds"] is None else Bounds(*about["bounds"])
        """Where its features lie, in its own coordinates. `None` when it has none."""
        self.feature_count: int = about["features"]
        self.with_points: int = about["points"]
        """How many features have points. One can have points, lines and polygons at once."""
        self.with_lines: int = about["lines"]
        self.with_polygons: int = about["polygons"]
        self.without_place: int = about["without_place"]
        """How many features have no place on a map."""
        self.corner_count: int = about["corners"]
        """All points, and all corners of lines and polygons."""
        self.heights: tuple[float, float] | None = about["heights"]
        """The lowest and the highest, when its points and corners have heights."""
        self.columns: tuple[Column, ...] = tuple(Column(*column) for column in about["columns"])

    def picture(
        self,
        size: int | tuple[int, int] = 1024,
        style: VectorStyle | None = None,
        basemap: Basemap | str | None = None,
    ) -> npt.NDArray[np.uint8]:
        """Draws all of it, in its own coordinate system. The result has rows, columns, and red, green, blue and opacity.

        The file is read again, as it is on the disk now.

        size: the longer side in pixels, or the width and height.
        style: without it, the first of the usual colours.
        basemap: map tiles to draw under it, as for `Raster.picture`.
        """
        return self._alone(style, basemap).picture(size)

    def save_picture(
        self,
        path: Path,
        size: int | tuple[int, int] = 1024,
        style: VectorStyle | None = None,
        basemap: Basemap | str | None = None,
        *,
        overwrite: bool = False,
    ) -> None:
        """Writes what `picture` draws to a PNG file."""
        self._alone(style, basemap).save_picture(path, size, overwrite=overwrite)

    def __repr__(self) -> str:
        return f"<geotiffy.Vector {self.path!r}: {self.format}, {self.feature_count} features, {self.crs}>"

    def _alone(self, style: VectorStyle | None, basemap: Basemap | str | None) -> Project:
        """A map of this file, and of what lies under it."""
        if style is not None and not isinstance(style, VectorStyle):
            raise TypeError(f"points, lines and polygons take a VectorStyle, and not {type(style).__name__}")
        below = [] if basemap is None else [Layer(basemap=basemap)]
        return Project([Layer(self.path, style=style), *below])


def open_vector(path: Path) -> Vector:
    """Reads a GeoJSON, Shapefile or DXF file whole, and says what it holds. The file is known by the ending of its name. One
    that would take more than 1 GB of memory is an error."""
    return Vector(path)
