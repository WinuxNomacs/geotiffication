from __future__ import annotations

import contextlib
import json
import math
import operator
import os
import warnings
from collections.abc import Iterable, Mapping, Sequence
from dataclasses import dataclass
from types import TracebackType
from typing import Any, Literal, TypeAlias, Unpack

import numpy as np
import numpy.typing as npt

from . import _engine
from ._basics import (
    DTYPES,
    MOST_BYTES,
    PIXELS_AT_ONCE,
    Bounds,
    Path,
    Progress,
    Window,
    tell,
    to_bounds,
    to_corners,
    to_count,
    to_path,
    to_range,
    to_size,
    to_window,
)
from ._crs import AnyCrs, Crs, definition
from ._editing import Editing
from ._looks import Basemap, Style, to_look, to_service, warn_of
from ._options import Changes, Place, wanted
from ._results import (
    BandComparison,
    Check,
    Comparison,
    Contours,
    Damage,
    Histogram,
    LargestDifference,
    Profile,
    Stats,
    ValueCounts,
    Volume,
    Zone,
    arrays,
)

Terrain: TypeAlias = Literal["slope", "aspect", "hillshade", "ruggedness", "roughness", "position"]
Base: TypeAlias = Literal["plane", "lowest", "mean"]
Rows: TypeAlias = (
    Mapping[float, float | None]
    | Mapping[int, float | None]
    | Iterable[tuple[float | None, float | None, float | None]]
    | npt.NDArray[Any]
)
"""Old values and their new ones: as in {1: 10, 2: None}, or as rows of a lower limit, an upper limit and a new value."""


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
        self._engine = _engine.Raster(to_path(path))
        self._shows_edits = False
        self._look()

    @classmethod
    def _of_edits(cls, engine: _engine.Raster) -> Raster:
        raster = cls.__new__(cls)
        raster._engine = engine
        raster._shows_edits = True
        raster._look()
        return raster

    def _look(self) -> None:
        about = self._engine.info()
        self._about = about
        self._bands = tuple(Band(**band) for band in about["bands"])
        self._crs = None if about["crs"] is None else Crs(*about["crs"])
        self._bounds = None if about["bounds"] is None else Bounds(*about["bounds"])

    @property
    def path(self) -> str:
        """Whole, also when it was opened by a shorter one."""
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
        style: Style | None = None,
        basemap: Basemap | str | None = None,
    ) -> npt.NDArray[np.uint8]:
        """Draws it as the window shows it. The result has rows, columns, and red, green, blue and opacity.

        size: the longer side in pixels, or the width and height. The longer side of the whole raster is never finer than
            the file.
        area: the west, south, east and north of the part to draw, in the coordinates of `crs`. Without it, everything.
        crs: the coordinate system of the map. Without it, that of the file.
        style: a file saved by the window, or a dictionary as `style` gives it. Without it, the one kept beside the raster, or
            else the first look.
        basemap: map tiles to draw under it, which are downloaded: "openstreetmap", "sentinel-2-cloudless", the address of
            another service, or a `Basemap`. Show the credit of the service wherever you show the picture.
        """
        width, height, pixels, is_rough, notes = self._engine.draw(*drawing(size, area, crs, style, basemap))
        warn_of(is_rough, notes)
        return to_pixels(width, height, pixels)

    def style(self, style: Style | None = None) -> dict[str, Any]:
        """How it is drawn, as a style file says it: to change it, and to give it to `picture`, `colours` or a `Layer`.

            style = dsm.style()
            style["show"]["ramp"]["colours"] = "viridis"
            dsm.save_picture("dsm.png", style=style)

        style: another one, whose ranges are then found for this raster. Without it, the one kept beside the raster, or else
            the first look.
        """
        found: dict[str, Any] = json.loads(self._engine.style(to_look(style)))
        return found

    def save_picture(
        self,
        path: Path,
        size: int | tuple[int, int] = 1024,
        area: tuple[float, float, float, float] | None = None,
        crs: AnyCrs | None = None,
        style: Style | None = None,
        basemap: Basemap | str | None = None,
        *,
        overwrite: bool = False,
    ) -> None:
        """Writes what `picture` draws to a PNG file, with the credit of its basemap as its copyright."""
        warn_of(*self._engine.save_picture(to_path(path), *drawing(size, area, crs, style, basemap), overwrite))

    def convert(self, path: Path, *, bands: Iterable[int] | None = None, **options: Unpack[Changes]) -> None:
        """Makes a new GeoTIFF file of it. Without options, a copy with Deflate compression.

            dsm.convert("small.tif", pixel_size=0.5, compression="zstd")
            dsm.convert("field.tif", polygons="field.geojson", crs=25832)

        All changes happen in one go, so that pixels are resampled once at most. The file gets its name after it was checked.

        bands: those to keep, counted from 1, in their new order.
        options: see `Changes`.
        """
        request, progress = wanted("convert", options, self._some(bands))
        tell(_engine.convert(self._engine, to_path(path), request, None, progress))

    def fill(
        self,
        path: Path,
        *,
        distance: int = 100,
        smooth: int | None = None,
        bands: Iterable[int] | None = None,
        **options: Unpack[Changes],
    ) -> None:
        """Makes a new file in which pixels without data get a value from those around them.

        distance: how far away those may lie, in pixels of the result, from 1 to 1000. Gaps that are farther from data stay.
        smooth: each filled pixel gets the mean of those at most this many pixels away, from 1 to 50. It evens out the seams
            in large gaps.
        options: see `Changes`.
        """
        request, progress = wanted("fill", options, self._some(bands))
        filling = (to_count(distance), None if smooth is None else to_count(smooth))
        tell(_engine.convert(self._engine, to_path(path), request, filling, progress))

    def reclassify(
        self,
        path: Path,
        rows: Path | Rows,
        *,
        others: Literal["keep", "nodata"] = "keep",
        band: int = 1,
        **options: Unpack[Changes],
    ) -> None:
        """Makes a new file in which the values of a band become others.

            heights.reclassify("classes.tif", [(None, 100, 1), (100, 200, 2), (200, None, 3)])
            classes.reclassify("fewer.tif", {4: 3, 5: 3, 9: None})

        rows: for each the lowest value, the value that they end before, and the new one. `None` is no limit, or no data for the
            new value. Where both limits are the same, the row is about that value alone. Or a dictionary from old values to
            new ones, or a CSV file with such rows.
        others: what happens to values that no row is about.
        options: see `Changes`. Without `dtype`, the smallest kind of number that holds the new values, and the old ones too
            where others are kept.
        """
        if others not in ("keep", "nodata"):
            raise ValueError(f'others are "keep" or "nodata", and not "{others}"')
        table = to_path(rows) if isinstance(rows, (str, os.PathLike)) else to_rows(rows)
        request, progress = wanted("reclassify", options)
        keeps = others == "keep"
        tell(_engine.reclassify(self._engine, to_path(path), table, keeps, self._one(band), request, progress))

    def sieve(
        self, path: Path, smallest: int, *, corners: bool = False, band: int = 1, **options: Unpack[Changes]
    ) -> None:
        """Makes a new file without small patches of equal values. Each gets the value of the largest patch beside it.

        smallest: patches with fewer pixels than this go.
        corners: pixels that share only a corner belong to one patch too.
        options: see `Changes`.
        """
        request, progress = wanted("sieve", options)
        size = to_count(smallest)
        tell(_engine.sieve(self._engine, to_path(path), size, bool(corners), self._one(band), request, progress))

    def terrain(
        self,
        what: Terrain,
        path: Path,
        *,
        percent: bool = False,
        direction: float | None = None,
        height: float | None = None,
        exaggeration: float | None = None,
        band: int = 1,
        **options: Unpack[Changes],
    ) -> None:
        """Makes a new file with the shape of the ground, from the heights in a band.

        what: "slope", how steep it is in degrees, or in `percent`; "aspect", the direction in which it falls, in degrees
            clockwise from the top of the map; "hillshade", light and shadow from 1 to 255; "ruggedness", how much the heights
            around a pixel differ from its own (Riley, 1999); "roughness", the highest of the nine heights less the lowest; or
            "position", how much higher a pixel lies than the mean of those around it.
        direction, height, exaggeration: for "hillshade". Where the light comes from (315 degrees, the top left), how high it
            stands above the horizon (45 degrees), and how many times higher the ground is made (1).
        options: see `Changes`.
        """
        if percent and what != "slope":
            raise ValueError('percent belongs to "slope"')
        if what != "hillshade" and (direction, height, exaggeration) != (None, None, None):
            raise ValueError('direction, height and exaggeration belong to "hillshade"')
        light = (
            315.0 if direction is None else float(direction),
            45.0 if height is None else float(height),
            1.0 if exaggeration is None else float(exaggeration),
        )
        request, progress = wanted("terrain", options)
        result = to_path(path)
        tell(_engine.terrain(self._engine, what, result, percent, light, self._one(band), request, progress))

    def colours(self, path: Path, style: Style | None = None, **options: Unpack[Changes]) -> None:
        """Makes a new file that holds it as it looks on the map, in red, green and blue, with every pixel that it has.

        style: as for `picture`.
        options: see `Changes`.
        """
        request, progress = wanted("colours", options)
        tell(_engine.colours(self._engine, to_path(path), to_look(style), request, progress))

    def contours(
        self,
        path: Path,
        interval: float | None = None,
        *,
        base: float = 0.0,
        at: Iterable[float] | None = None,
        band: int = 1,
        **options: Unpack[Place],
    ) -> Contours:
        """Draws lines of equal height into a new file: GeoJSON (.geojson), a Shapefile (.shp) or a drawing (.dxf).

        interval: the height from one line to the next.
        base: a height that has a line, from which the others are counted.
        at: lines at these heights alone, in place of an interval.
        options: see `Place`. A larger `pixel_size` gives smoother and fewer lines.
        """
        if (interval is None) == (at is None):
            raise ValueError("give either an interval or the heights of the lines")
        request, progress = wanted("contours", options)
        step = None if interval is None else float(interval)
        heights = [float(it) for it in at or ()]
        number = self._one(band)
        drawn = _engine.contours(self._engine, to_path(path), number, step, float(base), heights, request, progress)
        if drawn["has_lost_degrees"]:
            message = (
                "the drawing is in degrees, which nothing in a DXF file says: crs= chooses another coordinate system"
            )
            warnings.warn(message, UserWarning, stacklevel=2)
        tell(drawn["note"])
        return Contours(drawn["lines"], drawn["lowest"], drawn["highest"])

    def edit(self) -> Editing:
        """Starts to change its pixels, or what it says about itself. Nothing is written into the file until the edits are saved.

            with dsm.edit() as edit:
                edit.set(312.5, polygons="lake.geojson")
                edit.fill(polygons="cars.geojson", smooth=5)
                edit.save()

        This raster shows the file, and so none of the edits before they are saved. `Editing.view` gives one that does.
        """
        self._check_is_file("edited")
        return Editing(self)

    def build_overviews(self, *, overwrite: bool = False, progress: Progress | None = None) -> None:
        """Keeps smaller copies beside the file, with `.ovr` added to its name, so that programs show it quickly at every size.
        The file itself is not changed.

        overwrite: whether those that are beside it already may be replaced.
        """
        self._check_is_file("given overviews")
        _engine.build_overviews(self._engine, overwrite, progress)
        self._look()

    def stats(self, band: int = 1, *, raw: bool = False, progress: Progress | None = None) -> Stats:
        """Reads a whole band, part by part, and sums up its values. Pixels without data do not count.

        raw: the numbers as the file holds them, without the scale and offset of the band.
        """
        return Stats(**_engine.stats(self._engine, self._one(band), raw, progress))

    def histogram(
        self,
        steps: int = 256,
        band: int = 1,
        *,
        range: tuple[float, float] | None = None,
        raw: bool = False,
        progress: Progress | None = None,
    ) -> Histogram | None:
        """Counts the pixels in equal steps. `None` when there is no data.

        steps: at most 65,536.
        range: the lowest and the highest value to count. Without it, those of the band, which takes reading it twice.
        raw: as for `stats`.
        """
        ends = None if range is None else to_range(range)
        found = _engine.histogram(self._engine, self._one(band), to_count(steps), ends, raw, progress)
        if found is None:
            return None
        edges, pixels = found
        return Histogram(np.array(edges, np.float64), np.array(pixels, np.uint64))

    def count_values(self, band: int = 1, *, raw: bool = False, progress: Progress | None = None) -> ValueCounts:
        """Counts the pixels of each value, and the ground that they cover. At most 100,000 different values.

        raw: as for `stats`.
        """
        return ValueCounts(**arrays(_engine.count_values(self._engine, self._one(band), raw, progress)))

    def profile(self, line: Iterable[tuple[float, float]], crs: AnyCrs | None = None, *, band: int = 1) -> Profile:
        """The values along a line.

            along = dsm.profile([(500000, 4980000), (501000, 4981000)])
            plt.plot(along.distances, along.values)

        line: its corners, each with its x and y, in the coordinates of the file or in those of `crs`.
        """
        corners = to_corners(line, 2)
        return Profile(**arrays(_engine.profile(self._engine, corners, definition(crs), self._one(band))))

    def zones(
        self,
        polygons: Path | None = None,
        *,
        name: str | None = None,
        zones: Raster | Path | None = None,
        zones_band: int | None = None,
        band: int = 1,
        progress: Progress | None = None,
    ) -> list[Zone]:
        """Sums up the values inside each of several zones.

            for zone in dsm.zones("fields.geojson", name="field"):
                print(zone.name, zone.mean, zone.area)

        polygons: a GeoJSON file or a Shapefile. Each of its polygons is a zone, and a pixel belongs to it when its middle lies
            inside. `name` is the column that names them. Without it they are called "1", "2" and so on.
        zones: or a raster in which the pixels of a zone have the same value, in `zones_band`, which is the first without it.
        """
        if (polygons is None) == (zones is None):
            raise ValueError("give either a file with polygons or a raster whose values are the zones")
        if name is not None and polygons is None:
            raise ValueError("a name is a column of the file with polygons")
        if zones_band is not None and zones is None:
            raise ValueError("zones_band is a band of the raster whose values are the zones, and there is none")
        outlines = None if polygons is None else to_path(polygons)
        other = None if zones is None else to_source(zones)
        number = self._one(band)
        its_band = 1 if zones_band is None else to_count(zones_band)
        found = _engine.zones(self._engine, number, outlines, name, other, its_band, progress)
        return [Zone(**zone) for zone in found]

    def volume(
        self,
        level: float | None = None,
        *,
        base: Base | None = None,
        against: Raster | Path | None = None,
        against_band: int | None = None,
        outline: Iterable[tuple[float, float]] | None = None,
        outline_crs: AnyCrs | None = None,
        band: int = 1,
        progress: Progress | None = None,
    ) -> Volume:
        """How much lies above a base and how much is missing below it, in cubic metres. The base is one of:

        level: the same height everywhere, in the unit of the surface.
        base: from the heights along the outline. "plane" is the tilted plane that comes closest to them, "lowest" the lowest of
            them, and "mean" their mean.
        against: another surface, such as the ground or an earlier survey. `against_band` is its band, the first without it.

        outline: the corners of the part to measure, each with its x and y, in the coordinates of the file or in those of
            `outline_crs`. Without it, everything.
        """
        if outline is None and base is not None:
            raise ValueError("this base follows from the heights along an outline, and there is none")
        if outline is None and outline_crs is not None:
            raise ValueError("outline_crs is the coordinate system of an outline, and there is none")
        place = None if outline is None else (to_corners(outline, 3), definition(outline_crs))
        compared = to_base(level, base, against, against_band)
        [found] = _engine.volumes(self._engine, self._one(band), compared, None, place, progress)
        return Volume(**{**found, "name": None})

    def volumes(
        self,
        polygons: Path,
        level: float | None = None,
        *,
        name: str | None = None,
        base: Base | None = None,
        against: Raster | Path | None = None,
        against_band: int | None = None,
        band: int = 1,
        progress: Progress | None = None,
    ) -> list[Volume]:
        """The same as `volume`, for each polygon of a GeoJSON file or a Shapefile on its own.

        name: the column that names the polygons. Without it they are called "1", "2" and so on.
        """
        compared = to_base(level, base, against, against_band)
        place = (to_path(polygons), name)
        found = _engine.volumes(self._engine, self._one(band), compared, place, None, progress)
        return [Volume(**volume) for volume in found]

    def compare(self, other: Raster | Path, tolerance: float = 0.0, *, progress: Progress | None = None) -> Comparison:
        """Whether another file holds the same, and by how much its values differ from those of this one.

            found = geotiffy.open("old.tif").compare("new.tif", 0.02)
            if not found.same:
                print(found.bands[0].largest)

        Files on other grids are compared where they overlap. How the files store their values does not count.

        tolerance: how far values may lie apart and still be the same.
        """
        found = _engine.compare(self._engine, to_source(other), float(tolerance), progress)
        bands = [
            BandComparison(**{**band, "largest": band["largest"] and LargestDifference(**band["largest"])})
            for band in found["bands"]
        ]
        return Comparison(**{**found, "bands": bands})

    def validate(self, *, progress: Progress | None = None) -> Check:
        """Reads every block of the file, its overviews and its mask, and lists the damaged ones.

        With Deflate compression and in PNG files nearly any change is found, through checksums. Other kinds have none, so
        that a changed pixel can go unnoticed.
        """
        self._check_is_file("checked")
        blocks, damaged, damage = _engine.validate(self._engine, progress)
        return Check(blocks, damaged, [Damage(**{**it, "window": Window(*it["window"])}) for it in damage])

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
        self._check_is_file("sent to another process")
        # Which opens the file itself.
        return (open, (self.path,))

    def __repr__(self) -> str:
        kinds = ", ".join(dict.fromkeys(band.kind for band in self.bands))
        edits = " with edits" if self._shows_edits else ""
        return f"<geotiffy.Raster {self.path!r}{edits}: {self.width} x {self.height}, {len(self.bands)} x {kinds}>"

    def _refresh(self) -> None:
        """After another file has taken the place of the old one. Nothing is to be done when it is closed."""
        with contextlib.suppress(_engine.Error):
            self._look()

    def _check_is_file(self, done: str) -> None:
        if self._shows_edits:
            raise _engine.Error(f"unsaved edits cannot be {done}: save them first, and use the file")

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

    def _one(self, band: int) -> int:
        [number] = self._numbers(operator.index(band))
        return number

    def _some(self, bands: Iterable[int] | None) -> list[int]:
        return [] if bands is None else self._numbers(bands)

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
    style: Style | None,
    basemap: Basemap | str | None,
) -> tuple[int | tuple[int, int], Bounds | None, str | None, tuple[str | None, str | None], dict[str, Any] | None]:
    """What the engine needs to draw."""
    corners = None if area is None else to_bounds(area)
    return to_sides(size), corners, definition(crs), to_look(style), to_service(basemap)


def to_sides(size: int | tuple[int, int]) -> int | tuple[int, int]:
    sides = operator.index(size) if isinstance(size, (int, np.integer)) else to_size(size)
    if min(sides if isinstance(sides, tuple) else (sides,)) < 1:
        raise ValueError("a picture has at least one pixel")
    return sides


def to_pixels(width: int, height: int, pixels: bytes) -> npt.NDArray[np.uint8]:
    """A copy, since bytes cannot be changed."""
    return np.frombuffer(pixels, np.uint8).reshape(height, width, 4).copy()


def to_source(source: Raster | Path) -> str | _engine.Raster:
    """The engine opens it again, so that no thread waits for another that has it."""
    if not isinstance(source, Raster):
        return to_path(source)
    return source._engine if source._shows_edits else source.path


def to_rows(rows: Rows) -> list[tuple[float | None, float | None, float | None]]:
    def number(value: float | None, none: float = math.nan) -> float | None:
        return None if value is None or value != value or value == none else float(value)

    if isinstance(rows, Mapping):
        if any(old is None or old != old for old in rows):
            raise ValueError("an old value is a number")
        return [(number(old), number(old), number(new)) for old, new in rows.items()]
    triples = [*rows]
    if any(not isinstance(row, (Sequence, np.ndarray)) or len(row) != 3 for row in triples):
        raise ValueError("a row has a lower limit, an upper limit and a new value")
    return [(number(low, -math.inf), number(high, math.inf), number(new)) for low, high, new in triples]


def to_base(
    level: float | None, base: Base | None, against: Raster | Path | None, against_band: int | None
) -> float | str | tuple[str | _engine.Raster, int]:
    if [level, base, against].count(None) != 2:
        raise ValueError("give one of level, base and against")
    if against is not None:
        return to_source(against), 1 if against_band is None else to_count(against_band)
    if against_band is not None:
        raise ValueError("against_band is a band of the surface to compare with, and there is none")
    return float(level) if level is not None else str(base)
