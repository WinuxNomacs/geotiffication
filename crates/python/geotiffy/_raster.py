from __future__ import annotations

import operator
import os
import warnings
from collections.abc import Callable, Iterable
from dataclasses import dataclass
from types import TracebackType
from typing import Any, NamedTuple, TypeAlias

import numpy as np
import numpy.typing as npt

from . import _engine
from ._crs import AnyCrs, Crs, definition

Path: TypeAlias = "str | os.PathLike[str]"
Progress: TypeAlias = Callable[[float], object]
"""Called during long work with the part that is done, from 0 to 1. An error that it raises stops the work."""

DTYPES: dict[str, np.dtype[Any]] = {
    "Byte": np.dtype(np.uint8),
    "Int8": np.dtype(np.int8),
    "UInt16": np.dtype(np.uint16),
    "Int16": np.dtype(np.int16),
    "UInt32": np.dtype(np.uint32),
    "Int32": np.dtype(np.int32),
    "UInt64": np.dtype(np.uint64),
    "Int64": np.dtype(np.int64),
    "Float32": np.dtype(np.float32),
    "Float64": np.dtype(np.float64),
}
"""What numpy calls the kinds of number that files hold."""

MOST_BYTES = 4 * 1024**3
"""The largest array that `read` makes without being told to."""

PIXELS_AT_ONCE = 4 * 1024 * 1024
"""Read and written in one step. Between them Ctrl+C works."""


class RoughPicture(UserWarning):
    """A picture was drawn from samples, since the file is large and has no overviews."""


class Window(NamedTuple):
    """A rectangle of pixels."""

    column: int
    row: int
    width: int
    height: int


class Bounds(NamedTuple):
    """A rectangle in the coordinates of a map."""

    west: float
    south: float
    east: float
    north: float


@dataclass(frozen=True)
class Band:
    """What a file says about one of its bands."""

    kind: str
    """The kind of number, such as "Float32" or "Byte"."""
    name: str | None
    role: str | None
    """Such as "Red" or "Alpha"."""
    unit: str | None
    nodata: float | None
    """The value that marks pixels without data."""
    scale: float
    """A stored value stands for itself times this, plus the offset. `Raster.read` has done that already."""
    offset: float
    block_size: tuple[int, int]
    overviews: int
    palette: list[tuple[int, int, int, int]] | None
    """Red, green, blue and opacity for each value from 0 on."""

    @property
    def dtype(self) -> np.dtype[Any] | None:
        """The kind of number as numpy knows it. `None` for numbers with an imaginary part, which cannot be read."""
        return DTYPES.get(self.kind)


@dataclass(frozen=True)
class Pixel:
    """One pixel."""

    column: int
    row: int
    values: list[float | None]
    """What it means in each band, with the scale and offset applied. `None` without data."""
    stored: list[int | float | complex]
    """What the file holds."""


class Raster:
    """An open raster file. Threads can share it, and take turns."""

    def __init__(self, path: Path) -> None:
        self._engine = _engine.Raster(os.fspath(path))
        about = self._engine.info()
        self._about = about
        self._bands = tuple(Band(**band) for band in about["bands"])
        self._crs = None if about["crs"] is None else Crs(*about["crs"])
        self._bounds = None if about["bounds"] is None else Bounds(*about["bounds"])

    @property
    def path(self) -> str:
        return str(self._about["path"])

    @property
    def format(self) -> str:
        """Such as "GeoTIFF"."""
        return str(self._about["format"])

    @property
    def file_size(self) -> int:
        return int(self._about["file_size"])

    @property
    def width(self) -> int:
        return int(self._about["width"])

    @property
    def height(self) -> int:
        return int(self._about["height"])

    @property
    def window(self) -> Window:
        """All of its pixels."""
        return Window(0, 0, self.width, self.height)

    @property
    def bands(self) -> tuple[Band, ...]:
        """The first one is `bands[0]`, although it is called band 1 everywhere else."""
        return self._bands

    @property
    def crs(self) -> Crs | None:
        return self._crs

    @property
    def bounds(self) -> Bounds | None:
        """Where it lies, in its own coordinate system. `None` when the file does not say."""
        return self._bounds

    @property
    def pixel_size(self) -> tuple[float, float] | None:
        """The width and height of a pixel, in the units of the coordinate system."""
        size: tuple[float, float] | None = self._about["pixel_size"]
        return size

    @property
    def geotransform(self) -> tuple[float, float, float, float, float, float] | None:
        """Six numbers in GDAL's order. The top left corner of the pixel at a column and row lies at
        `g[0] + column * g[1] + row * g[2]` and `g[3] + column * g[4] + row * g[5]`.
        """
        numbers: tuple[float, float, float, float, float, float] | None = self._about["geotransform"]
        return numbers

    @property
    def compression(self) -> str | None:
        name: str | None = self._about["compression"]
        return name

    @property
    def opacity_band(self) -> int | None:
        """The band that says how opaque pixels are, counted from 1."""
        band: int | None = self._about["opacity_band"]
        return band

    @property
    def has_mask(self) -> bool:
        """Whether the file says for each pixel if it counts, apart from its bands."""
        return bool(self._about["has_mask"])

    @property
    def metadata(self) -> dict[str, str]:
        return dict(self._about["metadata"])

    def read(
        self,
        band: int | Iterable[int] | None = 1,
        window: tuple[int, int, int, int] | None = None,
        size: tuple[int, int] | None = None,
        *,
        raw: bool = False,
        limit: int = MOST_BYTES,
    ) -> npt.NDArray[Any]:
        """Reads pixels.

        They are what the file means: the scale and offset of the band are applied, and pixels without data, or hidden by
        the file's mask or opacity band, are NaN. The numbers have 32 bits when that holds them exactly, and 64 otherwise.
        With `raw`, they are the numbers that the file holds, and nothing is marked.

        band: counted from 1. One gives an array of rows and columns. Several, or `None` for all, give one of bands, rows
            and columns.
        window: the column, row, width and height of the part to read. Without it, everything.
        size: the width and height of the result. When it differs from the window, each pixel is the nearest one, which is
            quick for large files that have overviews.
        limit: a larger result, in bytes, is refused.
        """
        bands = self._numbers(band)
        part = self.window if window is None else to_window(window)
        width, height = (part.width, part.height) if size is None else to_size(size)
        dtypes = [self._dtype(number, raw) for number in bands]
        dtype = dtypes[0]
        if any(other != dtype for other in dtypes):
            if raw:
                raise ValueError("the bands hold different kinds of number: read them one at a time")
            dtype = np.dtype(np.float64)
        needed = len(bands) * width * height * dtype.itemsize
        if needed > limit:
            raise _engine.Error(
                f"{len(bands)} x {height} x {width} pixels take {needed:,} bytes, and the limit is {limit:,}: "
                "read a window, ask for a smaller size, or give a higher limit"
            )
        pixels = np.empty((len(bands), height, width), dtype)
        is_resized = (width, height) != (part.width, part.height)
        for index, number in enumerate(bands):
            # Samples are spread over the whole window, so they are read at once.
            steps = [(0, height)] if is_resized else self._steps(number, part)
            for first, rows in steps:
                step = part if is_resized else Window(part.column, part.row + first, part.width, rows)
                if raw:
                    data = self._engine.read_stored(number, step, (width, rows))
                else:
                    data = self._engine.read_data(number, step, (width, rows), dtype == np.float64)
                pixels[index, first : first + rows] = np.frombuffer(data, dtype).reshape(rows, width)
        return pixels[0] if isinstance(band, (int, np.integer)) else pixels

    def at(self, x: float, y: float, crs: AnyCrs | None = None) -> Pixel | None:
        """The pixel at a place, given in the coordinates of the file, or in those of `crs`. `None` beside the raster."""
        found = self._engine.at((x, y), definition(crs))
        if found is None:
            return None
        column, row, stored, values = found
        return Pixel(column, row, values, stored)

    def picture(
        self,
        size: int | tuple[int, int] = 1024,
        area: tuple[float, float, float, float] | None = None,
        crs: AnyCrs | None = None,
        style: Path | None = None,
    ) -> npt.NDArray[np.uint8]:
        """Draws it as the window shows it. The result has rows, columns, and red, green, blue and opacity.

        size: the longer side in pixels, or the width and height. The longer side of the whole raster is never finer than
            the file.
        area: the west, south, east and north of the part to draw, in the coordinates of `crs`. Without it, everything.
        crs: the coordinate system of the map. Without it, that of the file.
        style: a file saved by the window. Without it, the one kept beside the raster, or else the first look.
        """
        width, height, pixels, is_rough = self._engine.draw(*drawing(size, area, crs, style))
        warn_if_rough(is_rough)
        # A copy, since bytes cannot be changed.
        return np.frombuffer(pixels, np.uint8).reshape(height, width, 4).copy()

    def save_picture(
        self,
        path: Path,
        size: int | tuple[int, int] = 1024,
        area: tuple[float, float, float, float] | None = None,
        crs: AnyCrs | None = None,
        style: Path | None = None,
        *,
        overwrite: bool = False,
    ) -> None:
        """Writes what `picture` draws to a PNG file."""
        warn_if_rough(self._engine.save_picture(os.fspath(path), *drawing(size, area, crs, style), overwrite))

    def convert(
        self,
        path: Path,
        *,
        crs: AnyCrs | None = None,
        overwrite: bool = False,
        progress: Progress | None = None,
    ) -> None:
        """Writes it to a new GeoTIFF file."""
        self._engine.convert(os.fspath(path), definition(crs), overwrite, progress)

    def close(self) -> None:
        """Lets go of the file. What it says about itself can still be asked for."""
        self._engine.close()

    def __enter__(self) -> Raster:
        return self

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        self.close()

    def __reduce__(self) -> tuple[Any, ...]:
        # Another process opens the file itself.
        return (open, (self.path,))

    def __repr__(self) -> str:
        kinds = ", ".join(dict.fromkeys(band.kind for band in self.bands))
        return f"<geotiffy.Raster {self.path!r}: {self.width} x {self.height}, {len(self.bands)} x {kinds}>"

    def _numbers(self, band: int | Iterable[int] | None) -> list[int]:
        if band is None:
            return list(range(1, len(self.bands) + 1))
        numbers = [operator.index(it) for it in ([band] if isinstance(band, (int, np.integer)) else band)]
        if not numbers:
            raise ValueError("no band is asked for")
        for number in numbers:
            if not 1 <= number <= len(self.bands):
                raise ValueError(f"there is no band {number}: the file has {len(self.bands)}, counted from 1")
        return numbers

    def _dtype(self, number: int, raw: bool) -> np.dtype[Any]:
        band = self.bands[number - 1]
        if band.dtype is None:
            raise _engine.Error(f"its numbers, {band.kind}, cannot be read")
        if raw:
            return band.dtype
        is_exact = np.can_cast(band.dtype, np.float32) and (band.scale, band.offset) == (1.0, 0.0)
        return np.dtype(np.float32 if is_exact else np.float64)

    def _steps(self, number: int, part: Window) -> list[tuple[int, int]]:
        """The first row and the number of rows to read at a time. They end where blocks do, so that few are decoded twice."""
        block = self.bands[number - 1].block_size[1]
        rows = max(PIXELS_AT_ONCE // max(part.width, 1), 1)
        first = rows
        if rows >= block:
            rows -= rows % block
            first = rows - part.row % block
        starts = [0, *range(first, part.height, rows)]
        return [(start, end - start) for start, end in zip(starts, [*starts[1:], part.height], strict=True)]


def open(path: Path) -> Raster:
    """Opens a GeoTIFF, PNG, JPEG, ERDAS Imagine or ASCII grid file, whatever its name is. Reads its description, not its
    pixels.
    """
    return Raster(path)


def drawing(
    size: int | tuple[int, int],
    area: tuple[float, float, float, float] | None,
    crs: AnyCrs | None,
    style: Path | None,
) -> tuple[int | tuple[int, int], Bounds | None, str | None, str | None]:
    """What the engine needs to draw."""
    sides = operator.index(size) if isinstance(size, (int, np.integer)) else to_size(size)
    if min(sides if isinstance(sides, tuple) else (sides,)) < 1:
        raise ValueError("a picture has at least one pixel")
    corners = None if area is None else to_bounds(area)
    return sides, corners, definition(crs), None if style is None else os.fspath(style)


def warn_if_rough(is_rough: bool) -> None:
    if is_rough:
        message = "drawn roughly, from samples, since the file is large and has no overviews"
        warnings.warn(message, RoughPicture, stacklevel=3)


def to_whole(numbers: Iterable[int], count: int, what: str) -> list[int]:
    whole = [operator.index(number) for number in numbers]
    if len(whole) != count:
        raise ValueError(f"{what} has {count} numbers, and not {len(whole)}")
    if any(number < 0 for number in whole):
        raise ValueError(f"{what} has no negative numbers")
    return whole


def to_size(size: Iterable[int]) -> tuple[int, int]:
    width, height = to_whole(size, 2, "a size")
    return width, height


def to_window(window: Iterable[int]) -> Window:
    return Window(*to_whole(window, 4, "a window"))


def to_bounds(bounds: Iterable[float]) -> Bounds:
    corners = [float(corner) for corner in bounds]
    if len(corners) != 4:
        raise ValueError(f"an area is its west, south, east and north, and not {len(corners)} numbers")
    area = Bounds(*corners)
    if not (area.west < area.east and area.south < area.north):
        raise ValueError("an area is its west, south, east and north, in this order")
    return area
