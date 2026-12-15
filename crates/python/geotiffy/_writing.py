from __future__ import annotations

import os
from collections.abc import Iterable, Mapping
from types import TracebackType
from typing import Any, Final, Literal, TypeAlias, TypedDict, Unpack

import numpy as np
import numpy.typing as npt

from . import _engine
from ._crs import AnyCrs, definition
from ._raster import DTYPES, PIXELS_AT_ONCE, Path, Progress, Raster, Window, to_bounds, to_window

Compression: TypeAlias = Literal["none", "lzw", "deflate", "zstd", "jpeg", "lerc"]
Layout: TypeAlias = Literal["tiles", "strips", "cog"]

KINDS: Final = {dtype: kind for kind, dtype in DTYPES.items()}


class Unset:
    """In place of a value, since `None` has a meaning of its own."""

    def __repr__(self) -> str:
        return "as in `like`"


UNSET: Final = Unset()


class NewRaster:
    """A new file that is given its pixels in parts. See `create`."""

    def __init__(self, path: Path, wanted: dict[str, Any], dtype: np.dtype[Any], progress: Progress | None) -> None:
        self._engine = _engine.NewRaster(os.fspath(path), wanted)
        self._shape = (len(wanted["bands"]), wanted["height"], wanted["width"])
        self._nodata: float | None = wanted["nodata"]
        self._dtype = dtype
        self._progress = progress

    def write(
        self,
        pixels: npt.ArrayLike,
        band: int | None = None,
        window: tuple[int, int, int, int] | None = None,
    ) -> None:
        """Gives a part its pixels: rows and columns for one band, or bands, rows and columns for all.

        band: counted from 1. Not needed when there is only one, or for all of them.
        window: the column, row, width and height of the part. Without it, everything.
        """
        array = to_pixels(pixels, self._nodata)
        bands, height, width = self._shape
        part = Window(0, 0, width, height) if window is None else to_window(window)
        if band is None and array.ndim == 2 and bands > 1:
            raise ValueError(f"the file has {bands} bands: say which one these pixels are for, or give all")
        if band is not None and array.ndim != 2:
            raise ValueError("the pixels of one band have rows and columns only")
        if array.ndim == 2:
            array = array[np.newaxis]
        expected = (bands if band is None else 1, part.height, part.width)
        if array.shape != expected or 0 in expected:
            raise ValueError(f"the pixels have the shape {array.shape}, and the part to write has {expected}")
        if array.dtype != self._dtype:
            raise ValueError(
                f"the file holds {self._dtype}, and these pixels are {array.dtype}: convert them with astype first"
            )
        # Whole tiles at a time.
        rows = max(PIXELS_AT_ONCE // part.width // 256 * 256, 256)
        for index, layer in enumerate(array):
            number = index + 1 if band is None else band
            for first in range(0, part.height, rows):
                step = layer[first : first + rows]
                place = (part.column, part.row + first, part.width, len(step))
                self._engine.write(number, place, step.tobytes())

    def finish(self) -> None:
        """Stores and checks the file, and gives it its name. `with` does this at its end."""
        self._engine.finish(self._progress)

    def give_up(self) -> None:
        """Nothing stays of the file. `with` does this when an error leaves it."""
        self._engine.give_up()

    def __enter__(self) -> NewRaster:
        return self

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        if kind is None:
            self.finish()
        else:
            self.give_up()


def create(
    path: Path,
    *,
    dtype: npt.DTypeLike,
    bands: int = 1,
    width: int | None = None,
    height: int | None = None,
    like: Raster | None = None,
    window: tuple[int, int, int, int] | None = None,
    crs: AnyCrs | None = None,
    bounds: tuple[float, float, float, float] | None = None,
    geotransform: tuple[float, float, float, float, float, float] | None = None,
    nodata: float | Unset | None = UNSET,
    names: Iterable[str] | None = None,
    units: str | Iterable[str] | None = None,
    scale: float = 1.0,
    offset: float = 0.0,
    metadata: Mapping[str, str] | None = None,
    opacity: bool = False,
    compression: Compression = "deflate",
    quality: int = 90,
    tolerance: float | None = None,
    layout: Layout = "tiles",
    overwrite: bool = False,
    progress: Progress | None = None,
) -> NewRaster:
    """Begins a GeoTIFF file that is given its pixels in parts, so that it can be larger than the memory.

        with geotiffy.create("new.tif", dtype="float32", like=dsm) as new:
            new.write(part, window=(0, 0, 512, 512))

    The file gets its name at the end of `with`, after every pixel was checked. When an error ends it, nothing stays of it.
    Pixels that are never written hold no data, or 0 when the file has no nodata value.

    like: the file has the size, the position, the coordinate system and the nodata value of this raster, unless they are
        given. Names, units, scales and metadata are not taken over, since they are about other values.
    window: the column, row, width and height of the part of `like` that the file covers.
    bounds: the west, south, east and north of the file. Or `geotransform`, six numbers in GDAL's order.
    nodata: marks pixels without data. Without it and `like`, or when the kind of number cannot hold that of `like`, it is
        NaN for fractions and nothing for whole numbers. `None` for nothing. NaN among the pixels is stored as this value.
    names, units: of the bands.
    scale, offset: the pixels stand for themselves times the scale plus the offset.
    opacity: the last band says how opaque pixels are.
    compression: `quality`, from 1 to 100, is for "jpeg", and `tolerance`, the most that a value may change, for "lerc".
    layout: "tiles", "strips", or "cog" for a cloud-optimized file.
    """
    kind = np.dtype(dtype).newbyteorder("=")
    if kind not in KINDS:
        raise ValueError(f"no file holds numbers of the kind {kind}: {advice(kind)}")
    if bands < 1:
        raise ValueError("a file has at least one band")
    if window is not None and like is None:
        raise ValueError("a window is a part of the raster given as like")
    position = geotransform
    if like is not None:
        part = like.window if window is None else to_window(window)
        if (width, height) not in ((None, None), (part.width, part.height)):
            raise ValueError(f"like has {part.width} x {part.height} pixels there, and not {width} x {height}")
        width, height = part.width, part.height
        crs = like.crs if crs is None else crs
        if position is None and bounds is None:
            position = like._engine.position_of(part)
    if width is None or height is None:
        raise ValueError("the width and height are missing: give them, or a raster as like")
    if width < 1 or height < 1:
        raise ValueError("a file has at least one pixel")
    if bounds is not None:
        if geotransform is not None:
            raise ValueError("bounds and geotransform say the same: give one of them")
        west, south, east, north = to_bounds(bounds)
        position = (west, (east - west) / width, 0.0, north, 0.0, (south - north) / height)
    if position is not None and len(position) != 6:
        raise ValueError(f"a geotransform has 6 numbers, and not {len(position)}")
    if (tolerance is None) == (compression == "lerc"):
        raise ValueError('a tolerance, the most that a value may change, belongs to the compression "lerc"')
    labels = [""] * bands if names is None else list(names)
    measures = [units or ""] * bands if units is None or isinstance(units, str) else list(units)
    if len(labels) != bands or len(measures) != bands:
        raise ValueError(f"the file has {bands} bands, and needs as many names and units")
    wanted = {
        "width": int(width),
        "height": int(height),
        "kind": KINDS[kind],
        "crs": definition(crs),
        "geotransform": None if position is None else tuple(float(number) for number in position),
        "nodata": choose_nodata(nodata, like, kind),
        "bands": [(name, unit, float(scale), float(offset)) for name, unit in zip(labels, measures, strict=True)],
        "metadata": [(str(key), str(value)) for key, value in (metadata or {}).items()],
        "opacity": opacity,
        "compression": compression,
        "quality": quality,
        "tolerance": 0.0 if tolerance is None else float(tolerance),
        "layout": layout,
        "overwrite": overwrite,
        "sources": [] if like is None else [like.path],
    }
    return NewRaster(path, wanted, kind, progress)


class Options(TypedDict, total=False):
    """What `write` takes, apart from what the array says itself. See `create`."""

    like: Raster | None
    window: tuple[int, int, int, int] | None
    crs: AnyCrs | None
    bounds: tuple[float, float, float, float] | None
    geotransform: tuple[float, float, float, float, float, float] | None
    nodata: float | Unset | None
    names: Iterable[str] | None
    units: str | Iterable[str] | None
    scale: float
    offset: float
    metadata: Mapping[str, str] | None
    opacity: bool
    compression: Compression
    quality: int
    tolerance: float | None
    layout: Layout
    overwrite: bool
    progress: Progress | None


def write(path: Path, pixels: npt.ArrayLike, **options: Unpack[Options]) -> None:
    """Saves an array as a GeoTIFF file.

        geotiffy.write("slope.tif", slope, like=dsm)
        geotiffy.write("new.tif", pixels, crs=25832, bounds=(500000, 5400000, 500100, 5400050))

    pixels: rows and columns, or bands, rows and columns.
    options: those of `create`. The size, the number of bands and the kind of number are those of the array.
    """
    array = np.asanyarray(pixels)
    check_shape(array)
    for own in ("width", "height", "bands", "dtype"):
        if own in options:
            raise TypeError(f"{own} is that of the array")
    *bands, height, width = array.shape
    if bands and bands[0] > 4 >= width:
        raise ValueError(
            f"an array of the shape {array.shape} looks as if its bands came last: use np.moveaxis(pixels, -1, 0)"
        )
    count = bands[0] if bands else 1
    with create(path, dtype=array.dtype, bands=count, width=width, height=height, **options) as new:
        new.write(array)


def choose_nodata(nodata: float | Unset | None, like: Raster | None, kind: np.dtype[Any]) -> float | None:
    if not isinstance(nodata, Unset):
        return None if nodata is None else float(nodata)
    own = None if like is None else like.bands[0].nodata
    if own is not None and can_hold(kind, own):
        return own
    return float("nan") if kind.kind == "f" else None


def can_hold(kind: np.dtype[Any], value: float) -> bool:
    if kind.kind == "f":
        return not np.isfinite(value) or abs(value) <= float(np.finfo(kind).max)
    limits = np.iinfo(kind)
    return bool(np.isfinite(value)) and value == int(value) and limits.min <= value <= limits.max


def check_shape(array: npt.NDArray[Any]) -> None:
    if array.ndim not in (2, 3):
        raise ValueError(f"pixels have rows and columns, or bands, rows and columns, and not {array.ndim} dimensions")
    if 0 in array.shape:
        raise ValueError(f"an array of the shape {array.shape} holds no pixels")


def to_pixels(pixels: npt.ArrayLike, nodata: float | None) -> npt.NDArray[Any]:
    array = np.asanyarray(pixels)
    check_shape(array)
    if isinstance(array, np.ma.MaskedArray):
        if np.ma.is_masked(array):
            if nodata is None:
                raise ValueError("some pixels are masked, and the file has no nodata value to mark them with")
            array = array.filled(nodata)
        else:
            array = array.data
    # In the byte order of this machine.
    return np.asarray(array, array.dtype.newbyteorder("="))


def advice(kind: np.dtype[Any]) -> str:
    if kind.kind == "b":
        return 'use astype("uint8")'
    if kind == np.float16:
        return 'use astype("float32")'
    return "they are whole numbers of 8 to 64 bits, or fractions of 32 or 64"
