"""Edits with undo."""

from __future__ import annotations

import math
import operator
import os
import warnings
import weakref
from collections.abc import Iterable, Mapping
from dataclasses import dataclass
from types import TracebackType
from typing import TYPE_CHECKING, Any, TypedDict, Unpack

import numpy as np

from . import _engine
from ._basics import UNSET, Path, Progress, Unset, to_bounds, to_corners, to_count, to_path, to_whole
from ._crs import AnyCrs, definition

if TYPE_CHECKING:
    from ._raster import Raster


class UnsavedEdits(UserWarning):
    """Edits were given up at the end of `with`, and neither `save` nor `save_as` had written them."""


class LossySave(UserWarning):
    """Saving took something from the file besides the edits."""


class Where(TypedDict, total=False):
    """Which pixels an edit changes. One of the first six has to be given.

    polygons: a GeoJSON file or a Shapefile. The pixels whose middle lies inside its polygons.
    outline: the corners of one polygon instead, each with its x and y.
    area: the west, south, east and north of a rectangle. The pixels that touch it.
    line: the corners of a line that a brush follows, or one point. The pixels whose middle lies at most `brush` pixels from
        it, which is the radius of the brush.
    pixel: the column and row of one pixel.
    everywhere: True for all pixels.
    crs: the coordinate system of the outline, the area or the line. Without it, that of the file.
    bands: those to change, counted from 1. Without it, all but the one that says how opaque pixels are.
    progress: called with the part that is done, from 0 to 1. An error that it raises stops the work, and nothing is changed.
    """

    polygons: Path | None
    outline: Iterable[tuple[float, float]] | None
    area: tuple[float, float, float, float] | None
    line: Iterable[tuple[float, float]] | None
    brush: float | None
    pixel: tuple[int, int] | None
    everywhere: bool
    crs: AnyCrs | None
    bands: int | Iterable[int] | None
    progress: Progress | None


@dataclass(frozen=True)
class Edited:
    """What an edit did."""

    pixels: int
    """Those that were to change. Some may have had the new value before."""
    is_different: bool
    """Whether anything is different now. If not, there is nothing new to undo."""
    values: list[float]
    """What the pixels mean now, for each band that was set. Rounding can make it differ from what was asked for."""
    cut_off: int
    """Values worked out that the file could not hold. They became the lowest or the highest that it can."""
    out_of_reach: int
    """Pixels to be filled that had no data near enough. They stay as they were."""
    new_nodata: float | None
    """The value that marks pixels without data from now on, when the file had no way to say so. No pixel had it."""
    has_new_mask: bool
    """The same when a mask does that, since every value was in use or the file holds JPEG."""


class Editing:
    """Edits to a file, which can be undone. `Raster.edit` starts them. The file is as it was until `save`."""

    def __init__(self, raster: Raster) -> None:
        self._raster = raster
        self._engine = _engine.Editing(raster._engine)
        self._views: weakref.WeakSet[Raster] = weakref.WeakSet()
        # Whether `save_as` has written what was changed last.
        self._is_kept = False
        # Also at the end of the script, so that no temporary files stay.
        self._finish = weakref.finalize(self, give_up, self._engine, self._views)

    def set(self, value: float | Iterable[float] | None, **where: Unpack[Where]) -> Edited:
        """Gives pixels a value: one for all bands, or one for each. `None` or NaN takes their data away.

            edit.set(312.5, polygons="lake.geojson")
            edit.set((255, 0, 0), pixel=(120, 45))

        The scale and offset of the band are applied, as `Raster.read` does. A value that the file cannot hold is an error,
        and whole numbers are rounded.
        """
        values = None if value is None else to_values(value)
        if values is not None and any(math.isnan(it) for it in values):
            if not all(math.isnan(it) for it in values):
                raise ValueError("either all values are missing or none: edit the bands one after the other")
            values = None
        return self._edit(self._engine.set, "set", where, values)

    def fill(
        self,
        *,
        distance: int | None = None,
        only_gaps: bool = False,
        smooth: int | None = None,
        **where: Unpack[Where],
    ) -> Edited:
        """Gives pixels values from the data around them, so that an object drawn around is gone. Classes get the nearest value.

        distance: how far away that data may lie, from 1 to 1000 pixels. Without it, far enough to reach the middle of the
            pixels, or 100 for gaps.
        only_gaps: fill only those without data. With `everywhere` it is always so.
        smooth: what was filled then gets the mean of the pixels at most this many away, from 1 to 50.
        """
        return self._edit(
            self._engine.fill,
            "fill",
            where,
            None if distance is None else to_count(distance),
            bool(only_gaps),
            None if smooth is None else to_count(smooth),
        )

    def add(self, value: float | Iterable[float], **where: Unpack[Where]) -> Edited:
        """Adds to what pixels mean: one value for all bands, or one for each. Pixels without data stay so.

        Values that the file cannot hold become its lowest or highest, and the result says how many.
        """
        return self._edit(self._engine.add, "add", where, to_values(value))

    def multiply(self, factor: float | Iterable[float], **where: Unpack[Where]) -> Edited:
        """Multiplies what pixels mean, as `add` adds to it."""
        return self._edit(self._engine.multiply, "multiply", where, to_values(factor))

    def smooth(self, radius: int, **where: Unpack[Where]) -> Edited:
        """Gives each pixel the mean of those with data at most `radius` pixels away, from 1 to 50, the nearer counting more.
        Pixels without data stay so. Classes are refused.
        """
        return self._edit(self._engine.smooth, "smooth", where, to_count(radius))

    def describe(
        self,
        *,
        crs: AnyCrs | None = None,
        nodata: float | Unset | None = UNSET,
        replace_nodata: bool = False,
        names: Iterable[str | None] | None = None,
        units: str | Iterable[str | None] | None = None,
        scale: float | Iterable[float | None] | None = None,
        offset: float | Iterable[float | None] | None = None,
        metadata: Mapping[str, str | None] | None = None,
        progress: Progress | None = None,
    ) -> bool:
        """Changes what the file says about itself. What is not given stays. Returns whether anything is different.

        crs: the system that the coordinates are in, when the file names a wrong one or none. The pixels stay where they are:
            `Raster.convert` converts them.
        nodata: the value that marks pixels without data. `None` for none.
        replace_nodata: whether pixels that have the old value get the new one. If not, they count as data from now on.
        names: of the bands, with `None` for those that stay.
        units, scale, offset: one for all bands, or one for each, with `None` for those that stay.
        metadata: entries to add or change. Those that are `None` are taken away.
        """
        if replace_nodata and (nodata is None or isinstance(nodata, Unset)):
            raise ValueError("replace_nodata needs a nodata value that pixels can get")
        count = len(self._raster.bands)
        said = {
            "crs": definition(crs),
            "nodata": None if isinstance(nodata, Unset) else (None if nodata is None else float(nodata),),
            "names": for_bands("names", None if isinstance(names, str) else names, count, str),
            "units": for_bands("units", units, count, str),
            "scales": for_bands("scale", scale, count, float),
            "offsets": for_bands("offset", offset, count, float),
            "metadata": [
                (str(name), None if text is None else str(text)) for name, text in dict(metadata or {}).items()
            ],
        }
        if isinstance(names, str):
            raise TypeError("the names are a list with one for each band")
        is_different = self._engine.describe(said, bool(replace_nodata), progress)
        self._is_kept &= not is_different
        return is_different

    def undo(self) -> bool:
        """Takes the last edit back. Returns whether there was one."""
        return self._moved(self._engine.undo())

    def redo(self) -> bool:
        """Makes the edit again that was taken back last. Returns whether there was one."""
        return self._moved(self._engine.redo())

    @property
    def can_undo(self) -> bool:
        return self._engine.state()[0]

    @property
    def can_redo(self) -> bool:
        return self._engine.state()[1]

    @property
    def has_unsaved(self) -> bool:
        """Whether `save` would change the file."""
        return self._engine.state()[2]

    def view(self) -> Raster:
        """The raster as it is with the edits so far, to read it, draw it and use all its tools before anything is saved.

        It stays as it is when more edits follow, and is closed when the edits are saved into the file or given up.
        """
        view = type(self._raster)._of_edits(self._engine.view())
        self._views.add(view)
        return view

    def save(self, *, keep_old: bool = False, progress: Progress | None = None) -> str | None:
        """Writes the edits into the file. They can still be undone, and saved again.

        The new file is written beside the old one and checked, and then takes its place in one step. On Windows that fails
        while something else has the file open, also another `geotiffy.open` of the same file. The raster that the edits were
        started from shows the new file afterwards.

        keep_old: keep the old file beside it, as in `dsm.old.tif`. Its path is returned.
        """
        if not self.has_unsaved:
            return None
        is_lossy, loses_layout = self._engine.losses()
        copy = self._engine.prepare_save(progress)
        for view in list(self._views):
            view.close()
        old = self._engine.finish_save(copy, self._raster._engine, bool(keep_old))
        self._raster._refresh()
        warn_about_losses("the file", is_lossy, loses_layout)
        return None if old is None else os.fspath(old)

    def save_as(self, path: Path, *, overwrite: bool = False, progress: Progress | None = None) -> None:
        """Writes the raster with its edits to a new GeoTIFF file. The old file stays as it is, and keeps its unsaved edits."""
        is_lossy, loses_layout = self._engine.losses()
        self._engine.save_as(to_path(path), bool(overwrite), progress)
        self._is_kept = True
        warn_about_losses("the new file", is_lossy and self.has_unsaved, loses_layout)

    def close(self) -> None:
        """Gives up the edits that are not saved. `with` does this at its end."""
        self._finish()

    def __enter__(self) -> Editing:
        return self

    def __exit__(
        self, kind: type[BaseException] | None, error: BaseException | None, trace: TracebackType | None
    ) -> None:
        # What is closed has nothing unsaved any more.
        is_lost = kind is None and self._finish.alive and not self._is_kept and self.has_unsaved
        self.close()
        if is_lost:
            message = f"the edits to {self._raster.path} are given up: save() or save_as() keeps them"
            warnings.warn(message, UnsavedEdits, stacklevel=2)

    def _edit(self, work: Any, tool: str, where: Where, *values: Any) -> Edited:
        place, progress = to_place(tool, where)
        edited = Edited(**work(place, *values, progress))
        self._is_kept &= not edited.is_different
        return edited

    def _moved(self, has_moved: bool) -> bool:
        self._is_kept &= not has_moved
        return has_moved


def give_up(engine: _engine.Editing, views: weakref.WeakSet[Raster]) -> None:
    for view in list(views):
        view.close()
    engine.close()


def warn_about_losses(file: str, is_lossy: bool, loses_layout: bool) -> None:
    """For the line that called the method that calls this."""
    if is_lossy:
        message = f"{file} is a JPEG inside, so a little detail is lost where pixels changed"
        warnings.warn(message, LossySave, stacklevel=3)
    if loses_layout:
        message = f'{file} is not cloud-optimized any more: convert(..., layout="cog") makes one that is'
        warnings.warn(message, LossySave, stacklevel=3)


def to_values(value: float | Iterable[float]) -> list[float]:
    if isinstance(value, (str, bytes)):
        raise TypeError("a value is a number, and not a text")
    if isinstance(value, np.ndarray):
        value = value.reshape(-1) if value.ndim < 2 else value
    values = [float(it) for it in (value if isinstance(value, Iterable) else [value])]
    if not values:
        raise ValueError("no value is given")
    return values


def to_place(tool: str, where: Where) -> tuple[dict[str, Any], Progress | None]:
    """The pixels as the engine takes them, and the function that is told about the progress."""
    given: dict[str, Any] = dict(where)
    for name in given:
        if name not in Where.__annotations__:
            raise TypeError(f"{tool}() got an unexpected keyword argument '{name}'")
    polygons, outline, area, line, pixel = (
        given.get(name) for name in ("polygons", "outline", "area", "line", "pixel")
    )
    everywhere, crs, brush = given.get("everywhere", False), given.get("crs"), given.get("brush")
    places = [it is not None for it in (polygons, outline, area, line, pixel)] + [bool(everywhere)]
    if places.count(True) != 1:
        raise ValueError("say which pixels: one of polygons, outline, area, line, pixel and everywhere=True")
    if (brush is None) != (line is None):
        raise ValueError("a line and a brush, whose radius is in pixels, belong together")
    if crs is not None and outline is None and area is None and line is None:
        raise ValueError("crs is the coordinate system of an outline, an area or a line, and there is none")
    bands = given.get("bands")
    numbers = [] if bands is None else to_bands(bands)
    place = {
        "polygons": None if polygons is None else to_path(polygons),
        "outline": None if outline is None else to_corners(outline, 3),
        "area": None if area is None else to_bounds(area),
        "line": None if line is None else to_corners(line, 1),
        "brush": 0.0 if brush is None else float(brush),
        "pixel": None if pixel is None else tuple(to_whole(pixel, 2, "a pixel")),
        "crs": definition(crs),
        "bands": numbers,
    }
    return place, given.get("progress")


def to_bands(bands: int | Iterable[int]) -> list[int]:
    numbers = [operator.index(it) for it in ([bands] if isinstance(bands, (int, np.integer)) else bands)]
    if not numbers:
        raise ValueError("no band is asked for")
    if any(number < 1 for number in numbers):
        raise ValueError("bands are counted from 1")
    return numbers


def for_bands(what: str, given: Any, count: int, kind: type) -> list[Any]:
    """One for each band, or `None` for what stays."""
    if given is None or isinstance(given, str) or not isinstance(given, Iterable):
        return [None if given is None else kind(given)] * count
    values = [None if value is None else kind(value) for value in given]
    if len(values) != count:
        raise ValueError(f"{what} has {len(values)} entries, and the file has {count} bands")
    return values
