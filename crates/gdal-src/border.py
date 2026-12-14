# /// script
# requires-python = ">=3.12"
# dependencies = ["geopandas==1.1.2", "rasterio==1.5.2", "shapely==2.1.2"]
# ///
"""Writes border.txt. Only needed when the American NAD27 grids change.

usage: uv run crates/gdal-src/border.py <borders.zip>

The borders are Natural Earth's countries at 1:10 million (public domain), ne_10m_admin_0_countries.zip.
"""

import sys
from pathlib import Path

import geopandas
import numpy as np
import rasterio
import shapely

here = Path(__file__).parent
countries = geopandas.read_file(sys.argv[1], columns=["ADM0_A3"]).set_index("ADM0_A3").geometry
# Converting back starts from a place up to about 100 m away.
usa = countries["USA"].buffer(0.005)
canada = countries["CAN"]
shapely.prepare(usa)
shapely.prepare(canada)

lines = []
for part in ["conus", "alaska"]:
    with rasterio.open(here / f"../../third_party/grids/us_noaa_nadcon5_nad27_nad83_1986_{part}.tif") as grid:
        place, (rows, columns) = grid.transform, grid.shape
    x = place.c + place.a * (np.arange(columns) + 0.5)
    y = place.f + place.e * (np.arange(rows) + 0.5)
    x, y = np.meshgrid(np.where(x > 180, x - 360, x), y)
    half_x, half_y = place.a / 2, -place.e / 2
    nearest = shapely.intersects(usa, shapely.box(x - half_x, y - half_y, x + half_x, y + half_y))

    # PROJ reads the 3 x 3 nodes around the nearest one, or those next to it at the edge of the grid.
    row, column = np.nonzero(nearest)
    row, column = np.clip(row, 1, rows - 2), np.clip(column, 1, columns - 2)
    needed = np.zeros_like(nearest)
    for down in (-1, 0, 1):
        for right in (-1, 0, 1):
            needed[row + down, column + right] = True

    removed = shapely.contains_xy(canada, x, y) & ~needed
    for number, values in enumerate(removed):
        edges = np.flatnonzero(np.diff(np.r_[False, values, False])).reshape(-1, 2)
        if len(edges):
            lines.append(f"{part} {number}: " + " ".join(f"{first}-{end - 1}" for first, end in edges))

target = here / "border.txt"
header = [line for line in target.read_text().splitlines() if line.startswith("#")]
target.write_text("\n".join(header + lines) + "\n", newline="\n")
