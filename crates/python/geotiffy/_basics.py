"""Names and checks that the other files share."""

from __future__ import annotations

import operator
import os
import warnings
from collections.abc import Callable, Iterable
from typing import Any, Final, NamedTuple, TypeAlias

import numpy as np

Path: TypeAlias = "str | os.PathLike[str]"
Progress: TypeAlias = Callable[[float], object]
"""Called during long work with the part that is done, from 0 to 1. An error that it raises stops the work. It
cannot use the raster that is being worked on."""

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

KINDS = {dtype: kind for kind, dtype in DTYPES.items()}

MOST_BYTES = 4 * 1024**3
"""The largest array that `read` makes without being told to."""

PIXELS_AT_ONCE = 4 * 1024 * 1024
"""Read and written in one step. Between them Ctrl+C works."""


class InexactConversion(UserWarning):
    """Places in a new file can be off, since no exact way leads from one coordinate system to the other."""


class Unset:
    """In place of a value, since `None` has a meaning of its own."""

    def __repr__(self) -> str:
        return "..."


UNSET: Final = Unset()


def tell(note: str | None) -> None:
    """Called by what the script calls."""
    if note is not None:
        warnings.warn(note, InexactConversion, stacklevel=3)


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


def to_range(ends: Iterable[float]) -> tuple[float, float]:
    numbers = [float(end) for end in ends]
    if len(numbers) != 2:
        raise ValueError(f"a range is two numbers, and not {len(numbers)}")
    return numbers[0], numbers[1]


def to_count(number: int) -> int:
    count = operator.index(number)
    if count < 1:
        raise ValueError(f"{count} is not a number from 1 on")
    return count


def to_corners(corners: Iterable[tuple[float, float]], least: int) -> list[tuple[float, float]]:
    places = [(float(x), float(y)) for x, y in corners]
    if len(places) < least:
        raise ValueError(f"it takes {least} corners or more, and there are {len(places)}")
    if not np.isfinite(places).all():
        raise ValueError("the corners are not all numbers")
    return places


def to_path(path: Path) -> str:
    """As text. The engine makes it whole, so that it still names the same file when the script goes to another folder."""
    return os.fspath(path)


def to_kind(dtype: Any) -> str:
    """What the engine calls a kind of number."""
    kind = np.dtype(dtype).newbyteorder("=")
    if kind not in KINDS:
        raise ValueError(f"no file holds numbers of the kind {kind}: {advice(kind)}")
    return KINDS[kind]


def advice(kind: np.dtype[Any]) -> str:
    if kind.kind == "b":
        return 'use "uint8"'
    if kind == np.float16:
        return 'use "float32"'
    return "they are whole numbers of 8 to 64 bits, or fractions of 32 or 64"
