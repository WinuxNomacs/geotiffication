"""View, edit and analyse GeoTIFF files.

    import geotiffy

    with geotiffy.open("dsm.tif") as dsm:
        print(dsm.crs, dsm.bounds)
        heights = dsm.read()                       # a numpy array, with NaN where there is no data
        geotiffy.write("doubled.tif", heights * 2, like=dsm)

Coordinates are the easting and then the northing, or the longitude and then the latitude. Columns and rows are counted from 0,
from the top left corner. Bands are counted from 1.
"""

from ._crs import Crs
from ._engine import Error, engine_version
from ._raster import Band, Bounds, Pixel, Raster, RoughPicture, Window, open
from ._writing import NewRaster, create, write

__all__ = [
    "Band",
    "Bounds",
    "Crs",
    "Error",
    "NewRaster",
    "Pixel",
    "Raster",
    "RoughPicture",
    "Window",
    "create",
    "engine_version",
    "open",
    "write",
]
