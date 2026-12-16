from __future__ import annotations

from dataclasses import dataclass
from typing import Any, Protocol, TypeAlias, runtime_checkable

import numpy as np

from . import _engine


@runtime_checkable
class HasJson(Protocol):
    """Something that describes a coordinate system as PROJJSON, such as `pyproj.CRS`."""

    def to_json(self) -> str: ...


@dataclass(frozen=True)
class Crs:
    """A coordinate system."""

    name: str
    epsg: int | None
    """The EPSG code, when the file names one."""
    definition: str | None
    """All of it, as PROJJSON. `None` when the file describes a system that cannot be written down whole."""

    @classmethod
    def from_epsg(cls, code: int) -> Crs:
        if code <= 0:
            raise ValueError(f"{code} is not an EPSG code")
        return cls(*_engine.crs_from_epsg(code))

    def to_json(self) -> str:
        """As PROJJSON, which `pyproj.CRS.from_json` reads."""
        if self.definition is None:
            raise _engine.Error(f"the coordinate system {self.name} is incomplete")
        return self.definition

    def __str__(self) -> str:
        return self.name if self.epsg is None else f"{self.name} (EPSG:{self.epsg})"

    def __repr__(self) -> str:
        return f"<geotiffy.Crs {self}>"


AnyCrs: TypeAlias = Crs | int | str | HasJson
"""A `Crs`, an EPSG code as a number or as in "EPSG:25832", or a `pyproj.CRS`."""


def to_crs(crs: Any) -> Crs:
    if isinstance(crs, Crs):
        return crs
    if isinstance(crs, (int, np.integer)) and not isinstance(crs, bool):
        return Crs.from_epsg(int(crs))
    if isinstance(crs, str):
        register, _, code = crs.partition(":")
        if register.strip().upper() == "EPSG" and code.strip().isdecimal():
            return Crs.from_epsg(int(code))
        raise ValueError(f'"{crs}" is not a coordinate system: give its EPSG code, as in "EPSG:25832"')
    if isinstance(crs, HasJson):
        return Crs(*_engine.crs_from_json(crs.to_json()))
    raise TypeError(f"a coordinate system is an EPSG code, a Crs or a pyproj.CRS, and not {type(crs).__name__}")


def definition(crs: Any) -> str | None:
    return None if crs is None else to_crs(crs).to_json()
