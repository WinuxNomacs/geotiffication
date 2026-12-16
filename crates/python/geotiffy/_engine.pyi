# What the compiled part offers to the Python code beside it. Scripts use `geotiffy` itself.
from collections.abc import Callable
from typing import Any, final

__all__ = [
    "Error",
    "NewRaster",
    "Raster",
    "build_overviews",
    "calculate",
    "colours",
    "contours",
    "convert",
    "count_values",
    "crs_from_epsg",
    "crs_from_json",
    "engine_version",
    "histogram",
    "join",
    "profile",
    "reclassify",
    "sieve",
    "stats",
    "terrain",
    "validate",
    "volumes",
    "zones",
]

_Window = tuple[int, int, int, int]
_Area = tuple[float, float, float, float]
_Position = tuple[float, float, float, float, float, float]
_Size = int | tuple[int, int]
_Progress = Callable[[float], object]
_Options = dict[str, Any]
_Row = tuple[float | None, float | None, float | None]

class Error(Exception):
    """What went wrong, in words meant for people."""

@final
class Raster:
    def __new__(cls, path: str) -> Raster: ...
    def close(self) -> bool: ...
    def info(self) -> dict[str, Any]: ...
    def read_stored(self, band: int, window: _Window, size: tuple[int, int]) -> bytearray: ...
    def read_data(self, band: int, window: _Window, size: tuple[int, int], is_double: bool) -> bytearray: ...
    def position_of(self, window: _Window) -> _Position | None: ...
    def at(
        self, place: tuple[float, float], crs: str | None
    ) -> tuple[int, int, list[int | float | complex], list[float | None]] | None: ...
    def draw(
        self, size: _Size, area: _Area | None, crs: str | None, style: str | None
    ) -> tuple[int, int, bytes, bool]: ...
    def save_picture(
        self,
        result: str,
        size: _Size,
        area: _Area | None,
        crs: str | None,
        style: str | None,
        overwrite: bool,
    ) -> bool: ...

@final
class NewRaster:
    def __new__(cls, path: str, wanted: dict[str, Any]) -> NewRaster: ...
    def write(self, band: int, window: _Window, pixels: bytes) -> None: ...
    def finish(self, progress: _Progress | None) -> None: ...
    def give_up(self) -> bool: ...

def crs_from_epsg(code: int) -> tuple[str, int | None, str | None]: ...
def crs_from_json(definition: str) -> tuple[str, int | None, str | None]: ...
def engine_version() -> str: ...

# Those that make a raster return a sentence when places in it can be off.
def convert(
    raster: Raster,
    result: str,
    options: _Options,
    fill: tuple[int, int | None] | None,
    progress: _Progress | None,
) -> str | None: ...
def join(
    sources: list[str], as_bands: bool, result: str, options: _Options, progress: _Progress | None
) -> str | None: ...
def calculate(
    formula: str, files: list[tuple[str, str]], result: str, options: _Options, progress: _Progress | None
) -> str | None: ...
def reclassify(
    raster: Raster,
    result: str,
    rows: str | list[_Row],
    keeps_others: bool,
    band: int,
    options: _Options,
    progress: _Progress | None,
) -> str | None: ...
def sieve(
    raster: Raster,
    result: str,
    smallest: int,
    with_corners: bool,
    band: int,
    options: _Options,
    progress: _Progress | None,
) -> str | None: ...
def terrain(
    raster: Raster,
    what: str,
    result: str,
    in_percent: bool,
    light: tuple[float, float, float],
    band: int,
    options: _Options,
    progress: _Progress | None,
) -> str | None: ...
def colours(
    raster: Raster, result: str, style: str | None, options: _Options, progress: _Progress | None
) -> str | None: ...
def contours(
    raster: Raster,
    result: str,
    band: int,
    interval: float | None,
    base: float,
    at: list[float],
    options: _Options,
    progress: _Progress | None,
) -> dict[str, Any]: ...
def build_overviews(raster: Raster, overwrite: bool, progress: _Progress | None) -> None: ...
def stats(raster: Raster, band: int, raw: bool, progress: _Progress | None) -> dict[str, Any]: ...
def histogram(
    raster: Raster,
    band: int,
    steps: int,
    range: tuple[float, float] | None,
    raw: bool,
    progress: _Progress | None,
) -> tuple[list[float], list[int]] | None: ...
def count_values(raster: Raster, band: int, raw: bool, progress: _Progress | None) -> dict[str, Any]: ...
def profile(raster: Raster, line: list[tuple[float, float]], crs: str | None, band: int) -> dict[str, Any]: ...
def zones(
    raster: Raster,
    band: int,
    polygons: str | None,
    column: str | None,
    values: str | None,
    values_band: int,
    progress: _Progress | None,
) -> list[dict[str, Any]]: ...
def volumes(
    raster: Raster,
    band: int,
    against: float | str | tuple[str, int],
    polygons: tuple[str, str | None] | None,
    outline: tuple[list[tuple[float, float]], str | None] | None,
    progress: _Progress | None,
) -> list[dict[str, Any]]: ...
def validate(raster: Raster, progress: _Progress | None) -> tuple[int, int, list[dict[str, Any]]]: ...
