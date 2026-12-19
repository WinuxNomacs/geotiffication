"""View, edit and analyse GeoTIFF files.

    import geotiffy

    with geotiffy.open("dsm.tif") as dsm:
        print(dsm.crs, dsm.bounds)
        heights = dsm.read()                       # a numpy array, with NaN where there is no data
        geotiffy.write("doubled.tif", heights * 2, like=dsm)
        dsm.contours("lines.shp", 5)               # its tools make files, or return numbers
        with dsm.edit() as edit:                   # edits with undo
            edit.fill(polygons="cars.geojson")
            edit.save()

    geotiffy.calculate("A - B", ["dsm.tif", "dtm.tif"], "height.tif")

Coordinates are the easting and then the northing, or the longitude and then the latitude. Columns and rows are counted from 0,
from the top left corner. Bands are counted from 1.
"""

from ._basics import Bounds, InexactConversion, Window
from ._crs import Crs
from ._editing import Edited, Editing, LossySave, UnsavedEdits, Where
from ._engine import Error, engine_version, licences
from ._looks import Basemap, IncompletePicture, RoughPicture, VectorStyle, basemaps
from ._options import Changes, Place
from ._projects import Layer, Project, open_project
from ._raster import Band, Pixel, Raster, open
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
)
from ._tools import calculate, merge, stack
from ._vector import Column, Vector, open_vector
from ._writing import NewRaster, create, write

__all__ = [
    "Band",
    "BandComparison",
    "Basemap",
    "Bounds",
    "Changes",
    "Check",
    "Column",
    "Comparison",
    "Contours",
    "Crs",
    "Damage",
    "Edited",
    "Editing",
    "Error",
    "Histogram",
    "IncompletePicture",
    "InexactConversion",
    "LargestDifference",
    "Layer",
    "LossySave",
    "NewRaster",
    "Pixel",
    "Place",
    "Profile",
    "Project",
    "Raster",
    "RoughPicture",
    "Stats",
    "UnsavedEdits",
    "ValueCounts",
    "Vector",
    "VectorStyle",
    "Volume",
    "Where",
    "Window",
    "Zone",
    "basemaps",
    "calculate",
    "create",
    "engine_version",
    "licences",
    "merge",
    "open",
    "open_project",
    "open_vector",
    "stack",
    "write",
]
