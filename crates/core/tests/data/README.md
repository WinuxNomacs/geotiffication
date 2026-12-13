# Test data

Small pieces of real files, for what generated ones don't show. The only real rasters in this repo: see the test data
rule in [CLAUDE.md](../../../../CLAUDE.md).

## aukerman

Three 512 x 512 pixel pieces (about 26 x 26 m) of one drone survey: `orthophoto.tif` (red, green, blue and opacity),
`dsm.tif` (heights of the surface, trees included) and `dtm.tif` (heights of the ground). They show trees, a road and a
corner without data.

Their grids do not match, as delivered by WebODM: the DSM and DTM are offset by a part of a pixel, and the orthophoto's
pixels are slightly smaller.

- **Source:** the [Aukerman dataset](https://github.com/OpenDroneMap/odm_data_aukerman) of OpenDroneMap, released
  under CC0-1.0: aerial photos of a public park, taken in 2016.
- **Made** on 2026-12-12 by processing the photos in WebODM (ODX 3.8.7) with the DSM and DTM options on, then cutting
  the same area out of each result with rasterio 1.5.2. The pixels are unchanged; overviews were left out.
