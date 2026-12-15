"""View, edit and analyse GeoTIFF files."""

import numpy as np

from ._engine import Error, engine_version
from ._engine import Raster as _Raster

__all__ = ["Error", "Raster", "engine_version", "open"]


class Raster:
    """An open raster file."""

    def __init__(self, path):
        self._raster = _Raster(path)

    @property
    def width(self):
        return self._raster.width

    @property
    def height(self):
        return self._raster.height

    def read(self, band=1, window=None):
        """The values of a band, counted from 1. The window is (column, row, width, height)."""
        x, y, width, height = window or (0, 0, self.width, self.height)
        values = self._raster.read(band, x, y, width, height)
        return np.frombuffer(values, dtype=np.float64).reshape(height, width)

    def convert(self, result, *, epsg=None):
        self._raster.convert(result, epsg)


def open(path):
    """Opens a raster file. Reads its description, not its pixels."""
    return Raster(path)
