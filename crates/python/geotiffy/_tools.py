"""The tools that take several files."""

from __future__ import annotations

import os
from collections.abc import Iterable, Mapping
from typing import Unpack

from . import _engine
from ._basics import Path, tell, to_path, to_whole
from ._options import Changes, wanted
from ._raster import Raster, to_source


def merge(
    sources: Iterable[Raster | Path], path: Path, *, bands: Iterable[int] | None = None, **options: Unpack[Changes]
) -> None:
    """Makes one file of several. Each lies over those before it, which show through where it holds no data.

        geotiffy.merge(["west.tif", "east.tif"], "both.tif")

    The result has the coordinate system of the first file and the pixels of the one with the smallest, unless the options say
    otherwise. The files need the same number of bands and the same kind of number.

    bands: those to keep, counted from 1, in their new order.
    options: see `Changes`.
    """
    request, progress = wanted("merge", options, to_bands(bands))
    tell(_engine.join(to_sources(sources), False, to_path(path), request, progress))


def stack(
    sources: Iterable[Raster | Path], path: Path, *, bands: Iterable[int] | None = None, **options: Unpack[Changes]
) -> None:
    """Makes the bands of several files the bands of one, in the order of the files.

    bands: those to keep, counted from 1 through all files, in their new order.
    options: see `Changes`.
    """
    request, progress = wanted("stack", options, to_bands(bands))
    tell(_engine.join(to_sources(sources), True, to_path(path), request, progress))


def calculate(
    formula: str,
    sources: Iterable[Raster | Path] | Mapping[str, Raster | Path],
    path: Path,
    **options: Unpack[Changes],
) -> None:
    """Works out a formula for every pixel, and writes the results to a new file with one band.

        geotiffy.calculate("A - B", ["surface.tif", "ground.tif"], "height.tif")
        geotiffy.calculate("surface - ground", {"surface": dsm, "ground": dtm}, "height.tif")
        geotiffy.calculate("(A@4 - A@1) / (A@4 + A@1)", [photo], "ndvi.tif")

    Where one of the values is missing, the result is missing too. All signs and functions are described in
    https://github.com/WinuxNomacs/geotiffy/blob/main/docs/command-line.md#calculate.

    sources: A is the first file, B the second, and A@2 the second band of the first. A file also goes by its name without the
        ending, or by the name that a dictionary gives it. Names that are not only letters, digits and _ are put in quotes.
    options: see `Changes`. Without `dtype`, fractions, or whole numbers of 8 bits for a formula that ends in a comparison.
    """
    if isinstance(sources, Mapping):
        files = [(name, to_source(source)) for name, source in sources.items()]
        for index, (name, _) in enumerate(files):
            if len(name) == 1 and name.isascii() and name.isalpha() and ord(name.upper()) - ord("A") != index:
                raise ValueError(
                    f'a single letter is a file by its order, so "{name}" cannot be the name of another one'
                )
    else:
        files = [(to_name(source), to_source(source)) for source in to_list(sources)]
    request, progress = wanted("calculate", options)
    tell(_engine.calculate(formula, files, to_path(path), request, progress))


def to_list(sources: Iterable[Raster | Path]) -> list[Raster | Path]:
    if isinstance(sources, (str, os.PathLike, Raster)):
        raise TypeError("the sources are a list of files, also when there is only one")
    return [*sources]


def to_sources(sources: Iterable[Raster | Path]) -> list[str | _engine.Raster]:
    return [to_source(source) for source in to_list(sources)]


def to_name(source: Raster | Path) -> str:
    path = source.path if isinstance(source, Raster) else to_path(source)
    return os.path.splitext(os.path.basename(path))[0]


def to_bands(bands: Iterable[int] | None) -> list[int]:
    if bands is None:
        return []
    numbers = [*bands]
    if not numbers:
        raise ValueError("no band is asked for")
    return to_whole(numbers, len(numbers), "a list of bands")
