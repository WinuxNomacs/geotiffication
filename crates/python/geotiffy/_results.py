"""What the tools that find numbers return."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any

import numpy as np
import numpy.typing as npt

from ._basics import Window


@dataclass(frozen=True)
class Stats:
    """What the values of a band amount to. The last four are `None` without any data."""

    pixels: int
    pixels_with_data: int
    lowest: float | None
    highest: float | None
    mean: float | None
    standard_deviation: float | None
    """Of the values as they are: divided by their number, as numpy does it."""


@dataclass(frozen=True, eq=False)
class Histogram:
    """How many pixels have values in each of some equal steps."""

    edges: npt.NDArray[np.float64]
    """One more than there are steps. A value on an edge counts for the step that begins there, and the last one for the last."""
    pixels: npt.NDArray[np.uint64]


@dataclass(frozen=True, eq=False)
class ValueCounts:
    """Every value that occurs, in rising order."""

    values: npt.NDArray[np.float64]
    pixels: npt.NDArray[np.uint64]
    areas: npt.NDArray[np.float64]
    """What these pixels cover."""
    in_metres: bool
    """Whether areas are in square metres on the ground. If not, they are in square units of the file."""


@dataclass(frozen=True, eq=False)
class Profile:
    """Places along a line, one for each pixel that it passes and for each of its corners."""

    distances: npt.NDArray[np.float64]
    """From the start, along the line."""
    xs: npt.NDArray[np.float64]
    ys: npt.NDArray[np.float64]
    values: npt.NDArray[np.float64]
    """Of the nearest pixel. NaN where there is no data, and beside the raster."""
    unit: str | None
    in_metres: bool
    """Whether distances are in metres on the ground. If not, they are in units of the file."""


@dataclass(frozen=True)
class Zone:
    """What the values inside a zone amount to. Those from `mean` on are `None` without any data."""

    name: str | float
    """What the file with polygons calls it, or the value that its pixels have in the other raster."""
    pixels: int
    """Those with data."""
    area: float
    area_without_data: float
    """Also where a polygon lies beside the raster."""
    sum: float
    mean: float | None
    lowest: float | None
    highest: float | None
    standard_deviation: float | None
    most_common: float | None
    """Of whole numbers, and the lowest one when there are several."""
    in_metres: bool
    """Whether areas are in square metres on the ground. If not, they are in square units of the file."""


@dataclass(frozen=True)
class Volume:
    """What lies between a surface and its base."""

    name: str | None
    """What the file with polygons calls the outline."""
    above: float
    below: float
    """What is missing where the surface lies below the base. Not negative."""
    net: float
    """The first without the second."""
    area: float
    area_without_data: float
    base: tuple[float, float] | None
    """The lowest and the highest place of the base, in the unit of the surface."""
    outline_with_data: float | None
    """How much of the outline, from 0 to 1, has the heights that the base follows from."""
    in_metres: bool
    """Whether volumes are in cubic metres and areas in square metres on the ground. If not, they are in units of the file."""


@dataclass(frozen=True)
class LargestDifference:
    """The difference furthest from zero, and the pixel of the first file where it is."""

    difference: float
    column: int
    row: int
    x: float | None
    """The middle of the pixel that was compared, in the coordinates of the first file. It is smaller if the other is finer."""
    y: float | None


@dataclass(frozen=True)
class BandComparison:
    """One band of two files, where both lie. Differences are the second file less the first."""

    same: bool
    pixels: int
    """Those with data in both."""
    different: int
    """Those of them whose values lie further apart than the tolerance."""
    only_first: int
    """Those with data in the first file alone."""
    only_second: int
    mean: float | None
    """Of the differences. `None` when no pixel has data in both."""
    root_mean_square: float | None
    largest: LargestDifference | None
    """`None` when there is no difference at all."""


@dataclass(frozen=True)
class Comparison:
    """Whether two files hold the same."""

    same: bool
    """The same grid, coordinate system and number of bands, with all values within the tolerance."""
    same_size: bool
    same_place: bool
    same_crs: bool
    same_number_of_bands: bool
    obstacle: str | None
    """Why there are no values to compare, such as files that do not overlap."""
    resampled: bool
    """Whether the pixels of one file had to be brought onto those of the other."""
    bands: list[BandComparison]

    def __bool__(self) -> bool:
        raise TypeError("a comparison is neither true nor false: ask for `same`")


@dataclass(frozen=True)
class Contours:
    """The lines that were drawn."""

    lines: int
    lowest: float
    highest: float


@dataclass(frozen=True)
class Damage:
    """A block that cannot be read, or whose checksum is wrong."""

    band: int | None
    """Counted from 1. `None` when the block holds all bands."""
    overview: int
    """0 for the band itself, 1 for its first overview, and so on."""
    in_mask: bool
    window: Window
    """Its pixels, in the band or the overview."""
    message: str


@dataclass(frozen=True)
class Check:
    """What reading every block of a file showed."""

    blocks: int
    damaged: int
    damage: list[Damage]
    """The first 100 damaged blocks."""


def arrays(found: dict[str, Any]) -> dict[str, Any]:
    """With lists as arrays."""
    kinds = {"pixels": np.uint64}
    return {
        name: np.array(value, kinds.get(name, np.float64)) if isinstance(value, list) else value
        for name, value in found.items()
    }
