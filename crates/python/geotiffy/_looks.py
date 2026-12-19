"""Styles and basemaps."""

from __future__ import annotations

import json
import operator
import os
import warnings
from collections.abc import Mapping
from dataclasses import dataclass, field
from typing import Any, TypeAlias

import numpy as np

from . import _engine
from ._basics import Path, to_path

Style: TypeAlias = "Path | Mapping[str, Any]"
"""A file saved by the window, or a dictionary with what such a file holds, as `Raster.style` gives one."""


class RoughPicture(UserWarning):
    """A picture was drawn from samples, since a file is large and has no overviews."""


class IncompletePicture(UserWarning):
    """A picture lacks tiles of a basemap, or all of one."""


@dataclass(frozen=True)
class Basemap:
    """A service of map tiles, to be drawn under rasters.

        town = geotiffy.Basemap("Town map", "https://tiles.example.com/{z}/{x}/{y}.png", credit="Example town")

    Whoever shows a picture with its tiles shows its credit too.
    """

    name: str
    url: str = field(repr=False)
    """The address of a tile, with {z}, {x} and {y} where its level, column and row go. It can hold a key, which is left out of
    messages and projects."""
    finest_level: int = 19
    """From 0 to 22. Finer pictures enlarge its tiles."""
    credit: str = ""
    key: str | None = field(default=None, init=False)
    """The word for a service that Geotiffy knows, such as "openstreetmap"."""
    link: str | None = field(default=None, init=False, repr=False)
    """A page about such a service."""
    terms: str | None = field(default=None, init=False)
    """Limits on the use of such a service."""
    is_from_project: bool = field(default=False, init=False)
    """Whether only a project names it. Pictures leave it out, since opening a project is no reason to connect to any address that
    it holds. A `Basemap` with the same name and address in the layers of the project allows it."""

    def __post_init__(self) -> None:
        level = operator.index(self.finest_level)
        if not 0 <= level <= 22:
            raise ValueError(f"the finest level of a basemap is from 0 to 22, and not {level}")
        self._set(_engine.basemap(str(self.name), str(self.url), level, str(self.credit)))

    @classmethod
    def _of(cls, about: dict[str, Any]) -> Basemap:
        basemap = object.__new__(cls)
        basemap._set(about)
        return basemap

    def _set(self, about: dict[str, Any]) -> None:
        for name, value in about.items():
            object.__setattr__(self, name, value)


@dataclass(frozen=True)
class VectorStyle:
    """How the points, lines and polygons of a layer look. Sizes are in pixels of the picture.

    geotiffy.Layer("fields.geojson", style=geotiffy.VectorStyle("#0082c8", line_width=3, fill=0))
    """

    colour: str = "#e6194b"
    """As "#rrggbb"."""
    line_width: float = 1.5
    """Of lines and outlines, from 0 to 100."""
    point_size: float = 6.0
    """Across a point, from 0 to 100."""
    fill: float = 0.25
    """How much of what lies below a polygon hides, from 0 to 1."""

    def __post_init__(self) -> None:
        colour = self.colour
        digits = colour[1:] if isinstance(colour, str) else ""
        if len(digits) != 6 or colour[0] != "#" or any(digit not in "0123456789abcdefABCDEF" for digit in digits):
            raise ValueError(f"a colour is written as #rrggbb, and not {colour!r}")
        # As a project keeps it, so that a look read from one equals the look that was saved.
        object.__setattr__(self, "colour", colour.lower())
        for name, most in [("line_width", 100.0), ("point_size", 100.0), ("fill", 1.0)]:
            number = float(getattr(self, name))
            if not 0 <= number <= most:
                raise ValueError(f"{name} goes from 0 to {most:g}, and is not {number}")
            object.__setattr__(self, name, number)

    def _given(self) -> tuple[str, float, float, float]:
        return self.colour, self.line_width, self.point_size, self.fill


def basemaps() -> list[Basemap]:
    """The services that Geotiffy knows, with their credits and terms."""
    return [Basemap._of(about) for about in _engine.basemaps()]


def to_basemap(basemap: Basemap | str) -> Basemap:
    if isinstance(basemap, Basemap):
        return basemap
    if not isinstance(basemap, str):
        raise TypeError(f"a basemap is a word, an address or a Basemap, and not {type(basemap).__name__}")
    known = {str(service.key): service for service in basemaps()}
    if basemap in known:
        return known[basemap]
    if "://" not in basemap:
        raise ValueError(
            f"there is no basemap {basemap}: choose {' or '.join(known)}, or give the address of a service"
        )
    return Basemap("the service given", basemap)


def to_service(basemap: Basemap | str | None) -> dict[str, Any] | None:
    """As the engine takes it."""
    return None if basemap is None else dict(vars(to_basemap(basemap)))


def to_look(style: Style | None) -> tuple[str | None, str | None]:
    """The name of a file, or the text of one."""
    if style is None:
        return None, None
    if isinstance(style, (str, os.PathLike)):
        return to_path(style), None
    if not isinstance(style, Mapping):
        raise TypeError(f"a style is a file or a dictionary, and not {type(style).__name__}")
    return None, json.dumps(dict(style), default=to_plain, allow_nan=False)


def to_plain(value: Any) -> Any:
    """Numbers and arrays of numpy."""
    if isinstance(value, (np.generic, np.ndarray)):
        return value.tolist()
    raise TypeError(f"a style has no {type(value).__name__}")


def warn_of(is_rough: bool, notes: list[str]) -> None:
    """Called by what the script calls."""
    for note in notes:
        warnings.warn(note, IncompletePicture, stacklevel=3)
    if is_rough:
        message = "drawn roughly, from samples, since a file is large and has no overviews"
        warnings.warn(message, RoughPicture, stacklevel=3)
