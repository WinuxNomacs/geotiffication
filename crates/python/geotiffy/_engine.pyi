# What the compiled part offers to the Python code beside it. Scripts use `geotiffy` itself.
import os
from collections.abc import Callable
from typing import Any, TypeAlias, final

__all__ = [
    "Editing",
    "Error",
    "NewRaster",
    "Raster",
    "SavedCopy",
    "basemap",
    "basemaps",
    "build_overviews",
    "calculate",
    "colours",
    "compare",
    "contours",
    "convert",
    "count_values",
    "crs_from_epsg",
    "crs_from_json",
    "describe_vector",
    "draw_project",
    "engine_version",
    "histogram",
    "join",
    "licences",
    "load_project",
    "profile",
    "reclassify",
    "save_project",
    "save_project_picture",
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
_Place = dict[str, Any]
# A view of edits as it is, and every other raster by its path.
_Source: TypeAlias = "str | Raster"
# The name of a file with a style, or the text of one.
_Look = tuple[str | None, str | None]
_Service = dict[str, Any]
_Project = dict[str, Any]
# The width, the height, the pixels, whether they are rough, and what is missing.
_Shown = tuple[int, int, bytes, bool, list[str]]
_Row = tuple[float | None, float | None, float | None]

class Error(Exception):
    """What went wrong, in words meant for people."""

@final
class Raster:
    def __new__(cls, path: str) -> Raster: ...
    def close(self) -> None: ...
    def info(self) -> dict[str, Any]: ...
    def read_stored(self, band: int, window: _Window, size: tuple[int, int]) -> bytearray: ...
    def read_data(self, band: int, window: _Window, size: tuple[int, int], is_double: bool) -> bytearray: ...
    def position_of(self, window: _Window) -> _Position | None: ...
    def at(
        self, place: tuple[float, float], crs: str | None
    ) -> tuple[int, int, list[int | float | complex], list[float | None]] | None: ...
    def style(self, look: _Look) -> str: ...
    def draw(
        self, size: _Size, area: _Area | None, crs: str | None, look: _Look, basemap: _Service | None
    ) -> _Shown: ...
    def save_picture(
        self,
        result: str,
        size: _Size,
        area: _Area | None,
        crs: str | None,
        look: _Look,
        basemap: _Service | None,
        overwrite: bool,
    ) -> tuple[bool, list[str]]: ...

@final
class NewRaster:
    def __new__(cls, path: str, wanted: dict[str, Any]) -> NewRaster: ...
    def write(self, band: int, window: _Window, pixels: bytes) -> None: ...
    def finish(self, progress: _Progress | None) -> None: ...
    def give_up(self) -> None: ...

@final
class Editing:
    def __new__(cls, raster: Raster) -> Editing: ...
    def set(self, place: _Place, values: list[float] | None, progress: _Progress | None) -> dict[str, Any]: ...
    def fill(
        self,
        place: _Place,
        distance: int | None,
        only_gaps: bool,
        smoothing: int | None,
        progress: _Progress | None,
    ) -> dict[str, Any]: ...
    def add(self, place: _Place, values: list[float], progress: _Progress | None) -> dict[str, Any]: ...
    def multiply(self, place: _Place, factors: list[float], progress: _Progress | None) -> dict[str, Any]: ...
    def smooth(self, place: _Place, radius: int, progress: _Progress | None) -> dict[str, Any]: ...
    def describe(self, said: dict[str, Any], replaces_nodata: bool, progress: _Progress | None) -> bool: ...
    def undo(self) -> bool: ...
    def redo(self) -> bool: ...
    def state(self) -> tuple[bool, bool, bool]: ...
    def view(self) -> Raster: ...
    def losses(self) -> tuple[bool, bool]: ...
    def prepare_save(self, progress: _Progress | None) -> SavedCopy: ...
    def finish_save(self, copy: SavedCopy, raster: Raster, keeps_old: bool) -> os.PathLike[str] | None: ...
    def save_as(self, result: str, overwrite: bool, progress: _Progress | None) -> None: ...
    def close(self) -> None: ...

@final
class SavedCopy: ...

def crs_from_epsg(code: int) -> tuple[str, int | None, str | None]: ...
def crs_from_json(definition: str) -> tuple[str, int | None, str | None]: ...
def engine_version() -> str: ...
def licences() -> str: ...
def basemap(name: str, url: str, finest_level: int, credit: str) -> _Service: ...
def basemaps() -> list[_Service]: ...
def describe_vector(file: str) -> dict[str, Any]: ...
def load_project(file: str) -> tuple[_Project, list[str]]: ...
def save_project(project: _Project, file: str, overwrite: bool) -> None: ...
def draw_project(project: _Project, size: _Size) -> _Shown: ...
def save_project_picture(project: _Project, file: str, size: _Size, overwrite: bool) -> tuple[bool, list[str]]: ...

# Those that make a raster return a sentence when places in it can be off.
def convert(
    raster: Raster,
    result: str,
    options: _Options,
    fill: tuple[int, int | None] | None,
    progress: _Progress | None,
) -> str | None: ...
def join(
    sources: list[_Source], as_bands: bool, result: str, options: _Options, progress: _Progress | None
) -> str | None: ...
def calculate(
    formula: str, files: list[tuple[str, _Source]], result: str, options: _Options, progress: _Progress | None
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
def colours(raster: Raster, result: str, look: _Look, options: _Options, progress: _Progress | None) -> str | None: ...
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
    values: _Source | None,
    values_band: int,
    progress: _Progress | None,
) -> list[dict[str, Any]]: ...
def volumes(
    raster: Raster,
    band: int,
    against: float | str | tuple[_Source, int],
    polygons: tuple[str, str | None] | None,
    outline: tuple[list[tuple[float, float]], str | None] | None,
    progress: _Progress | None,
) -> list[dict[str, Any]]: ...
def compare(raster: Raster, other: _Source, tolerance: float, progress: _Progress | None) -> dict[str, Any]: ...
def validate(raster: Raster, progress: _Progress | None) -> tuple[int, int, list[dict[str, Any]]]: ...
