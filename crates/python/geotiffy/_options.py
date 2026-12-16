from __future__ import annotations

from typing import Any, Literal, TypeAlias, TypedDict

import numpy.typing as npt

from ._basics import Path, Progress, to_bounds, to_kind, to_path
from ._crs import AnyCrs, definition

Compression: TypeAlias = Literal["none", "lzw", "deflate", "zstd", "jpeg", "lerc"]
Layout: TypeAlias = Literal["tiles", "strips", "cog"]
Resampling: TypeAlias = Literal["nearest", "bilinear", "cubic", "average", "most-common"]
Fit: TypeAlias = Literal["refuse", "cut-off", "stretch"]


class Place(TypedDict, total=False):
    """Where the pixels of a result lie.

    area: the west, south, east and north of the part to keep, in the coordinates of the file or of `area_crs`. Whole pixels
        are kept. In a file without a position, pixels have a side of 1 and y counts down from 0 at the top.
    polygons: a GeoJSON file or a Shapefile. Pixels whose middle lies outside its polygons hold no data.
    crs: the coordinate system to convert to.
    pixel_size: the side of a pixel, in the units of the coordinate system of the result.
    resampling: how new pixels are found. Without it, "nearest" for classes and palettes, "average" when pixels become much
        larger, and "bilinear" otherwise.
    overwrite: whether an existing result may be replaced.
    progress: called with the part that is done, from 0 to 1. An error that it raises stops the work.
    """

    area: tuple[float, float, float, float] | None
    area_crs: AnyCrs | None
    polygons: Path | None
    crs: AnyCrs | None
    pixel_size: float | None
    resampling: Resampling | None
    overwrite: bool
    progress: Progress | None


class Changes(Place, total=False):
    """What every tool that makes a raster takes, apart from the options of its own. See `Place` for the first ones.

    dtype: the kind of number to store. Fractions are rounded for whole numbers.
    fit: what happens to values that this kind cannot hold: "refuse" fails and says how many there are, "cut-off" stores the
        nearest one that fits, and "stretch" spreads `range`, or all values, over what it holds. The file then says how to get
        the old values back, and `Raster.read` does it.
    range: the lowest and the highest value to stretch.
    compression: "deflate" unless told otherwise. `quality`, from 1 to 100 and usually 90, is for "jpeg", and `tolerance`, the
        most that a value may change, for "lerc".
    layout: "tiles", "strips", or "cog" for a cloud-optimized file.
    """

    dtype: npt.DTypeLike | None
    fit: Fit
    range: tuple[float, float] | None
    compression: Compression
    quality: int | None
    tolerance: float | None
    layout: Layout


def storing(
    compression: str, quality: int | None, tolerance: float | None, layout: str, overwrite: bool
) -> dict[str, Any]:
    """How to store pixels, as the engine takes it."""
    if quality is not None and compression != "jpeg":
        raise ValueError('a quality belongs to the compression "jpeg"')
    if (tolerance is None) == (compression == "lerc"):
        raise ValueError('a tolerance, the most that a value may change, belongs to the compression "lerc"')
    if quality is not None and not 1 <= quality <= 100:
        raise ValueError("the quality goes from 1 to 100")
    return {
        "compression": compression,
        "quality": 90 if quality is None else int(quality),
        "tolerance": 0.0 if tolerance is None else float(tolerance),
        "layout": layout,
        "overwrite": bool(overwrite),
    }


def wanted(
    tool: str, options: Changes | Place, bands: list[int] | None = None
) -> tuple[dict[str, Any], Progress | None]:
    """What the engine is to make, and the function that is told about the progress."""
    given: dict[str, Any] = dict(options)
    known = (Place if tool == "contours" else Changes).__annotations__
    for name in given:
        if name not in known:
            raise TypeError(f"{tool}() got an unexpected keyword argument '{name}'")
    area, polygons, area_crs = given.get("area"), given.get("polygons"), given.get("area_crs")
    if area is not None and polygons is not None:
        raise ValueError("an area and polygons both say what to keep: give one of them")
    if area_crs is not None and area is None:
        raise ValueError("area_crs is the coordinate system of an area, and there is none")
    fit, values, size, dtype = (
        given.get("fit", "refuse"),
        given.get("range"),
        given.get("pixel_size"),
        given.get("dtype"),
    )
    if values is not None and fit != "stretch":
        raise ValueError('a range belongs to the fit "stretch"')
    request = {
        "area": None if area is None else to_bounds(area),
        "area_crs": definition(area_crs),
        "polygons": None if polygons is None else to_path(polygons),
        "crs": definition(given.get("crs")),
        "pixel_size": None if size is None else float(size),
        "resampling": given.get("resampling"),
        "bands": bands or [],
        "kind": None if dtype is None else to_kind(dtype),
        "fit": fit,
        "range": None if values is None else tuple(float(value) for value in values),
        **storing(
            given.get("compression", "deflate"),
            given.get("quality"),
            given.get("tolerance"),
            given.get("layout", "tiles"),
            given.get("overwrite", False),
        ),
    }
    return request, given.get("progress")
