# Control images

GeoTIFFs with known contents to check the engine against. The repo's own tests generate their data, and the files below
are downloaded to `data/` (ignored). Only three small pieces of the Aukerman survey are committed, see section 5.

Checked 2026-12-12 by opening each file with rasterio 1.5.2 (GDAL 3.12.2). Checksums are GDAL's band checksums
(`GDALChecksumImage`). "Decoded" means every pixel was read; "opened" means only the header was.

## 1. GDAL's own test files: start here

[gdalautotest-3.13.4.zip](https://download.osgeo.org/gdal/3.13.4/gdalautotest-3.13.4.zip), 23 MB, SHA-256
`186b31463e836aa2cb39499cf722e8ec1d1b2429132fbb17b58656a5ef866fe4`. It matches the GDAL release we build.

`gcore/data/` holds 373 small GeoTIFFs, most named after what they test. GDAL's expected checksums are in
`gcore/tiff_read.py`. In the reference, 323 decode, 40 give an error, and 10 declare sizes too large to read whole
(not read).

| To check | Files in `gcore/data/` |
|---|---|
| Compression, strips and tiles, band layout | `gtiff/byte_*.tif`, `gtiff/rgbsmall_*.tif` |
| Pixel types, all with checksum 4672 | `byte`, `int16`, `uint16`, `int32`, `uint32`, `float16`, `float32`, `float64` (`.tif`) |
| Predictors and byte order | `gtiff/*_predictor_*.tif`, `gtiff/*_big_endian.tif` |
| BigTIFF | `bigtiff_*.tif` |
| CRS keys | `epsg*_geotiff1_1.tif`, `gtiff/epsg_*.tif`, `vertcs_user_defined.tif` |
| Pixel is area or point, control points | `byte_point.tif`, `byte_gcp.tif`, `byte_gcp_pixelispoint.tif` |
| Nodata, masks, overviews | `nan32_nodata.tif`, `test3_with_mask_*.tif`, `byte_with_ovr.tif` |
| Truncated or corrupted: error, no crash | `byte_truncated.tif`, `byte_zstd_corrupted.tif`, `gtiff/lzw_corrupted.tif`, `tiled_bad_offset.tif` |
| Absurd dimensions: refused on opening | `image_width_above_32bit.tif`, `hugeblocksize.tif`, `toomanyblocks.tif` |
| Tiny files that open but declare gigabytes: no large allocation | `huge4GB.tif`, `tiff_dos_strip_chop.tif` |

Our build leaves out JPEG XL, WebP and LZMA, so those files must give a clear "not supported" error.

GDAL's licence file says nothing specific about its test data.

## 2. Small real files

All decoded, except `corrupt.tif`, which is meant to fail. JPEG checksums (`cogeo.tif`) may differ slightly between JPEG
libraries.

| File | Size | What it adds | Checksums | Licence |
|---|---|---|---|---|
| [Brighton Beach orthophoto](https://hub.dronedb.app/orgs/odm/ds/brighton-beach/download?path=odm_orthophoto/odm_orthophoto.tif) | 8.5 MB | Drone output: RGBA, 22% transparent, Deflate, no overviews, EPSG:32615 | 493, 45766, 30035, 18533 | Photos BSD-2-Clause; orthophoto not stated |
| [Brighton Beach surface model](https://raw.githubusercontent.com/pierotofy/drone_dataset_brighton_beach/9506a9bf09c9678b7d0b80b014af5b606c8a7255/dsm.tif) | 15.4 MB | Same place as the orthophoto, but in EPSG:32610, far outside that zone: the two line up only if layers are reprojected. Float32, 59% nodata (-9999), uncompressed, range 155.70 to 171.18 | 22270 | BSD-2-Clause |
| [swissALTI3D tile](https://data.geo.admin.ch/ch.swisstopo.swissalti3d/swissalti3d_2019_2485-1109/swissalti3d_2019_2485-1109_0.5_2056_5728.tif) | 2.7 MB | Elevation: float32 COG, 86% nodata (-9999), EPSG:2056, range 332.605 to 401.526 | 10869 | Free with credit: ©swisstopo |
| [Bremen sea ice](https://raw.githubusercontent.com/GeoTIFF/test-data/8506204783ff26a6c49ed1f721e7e1635b2e43ee/files/bremen_sea_ice_conc_2022_9_9.tif) | 1.9 MB | NaN pixels with no nodata tag, so naive statistics return NaN; polar EPSG:3031 | 23892 | Not stated |
| [Mount Yasur radar](https://raw.githubusercontent.com/GeoTIFF/test-data/8506204783ff26a6c49ed1f721e7e1635b2e43ee/files/umbra_mount_yasur.tiff) | 4.0 MB | Rotated geotransform, EPSG:32759 | 2496 | CC BY 4.0 |
| [No pixel scale or tie points](https://raw.githubusercontent.com/GeoTIFF/test-data/8506204783ff26a6c49ed1f721e7e1635b2e43ee/files/no_pixelscale_or_tiepoints.tiff) | 2.6 MB | Position given only by a transformation matrix; big-endian | 46482 | Not stated |
| [cogeo.tif](https://raw.githubusercontent.com/rasterio/rasterio/616764150c5e918181be948de5bb23f0813cbec1/tests/data/cogeo.tif) | 0.3 MB | JPEG in YCbCr, internal mask, six overviews | 2160, 33467, 58458 | rasterio, BSD-3-Clause |
| [corrupt.tif](https://raw.githubusercontent.com/rasterio/rasterio/616764150c5e918181be948de5bb23f0813cbec1/tests/data/corrupt.tif) | 0.3 MB | Opens normally, then tile (1, 1) fails to read | Must give an error | rasterio, BSD-3-Clause |
| [NAD27 to NAD83 grid](https://cdn.proj.org/us_noaa_conus.tif) | 0.2 MB | Two float32 bands that are not an image, EPSG:4267 | 14118, 38264 | Public domain |

## 3. Large files: windows, overviews and memory

Opened, not decoded. All three allow HTTP range requests, so they also suit the remote files phase.

| File | Download | Uncompressed | What it adds | Licence |
|---|---|---|---|---|
| [Zoo orthophoto](https://hub.dronedb.app/orgs/odm/ds/zoo/download?path=odm_orthophoto/odm_orthophoto.tif) | 824 MB | 3.9 GB | BigTIFF, 39697 x 24278 RGBA with **no overviews**: the hardest case for the viewer | Public domain, as marked on DroneDB |
| [ESA WorldCover tile](https://esa-worldcover.s3.eu-central-1.amazonaws.com/v200/2021/map/ESA_WorldCover_10m_2021_v200_N45E006_Map.tif) | 107 MB | 1.3 GB | 36000 x 36000 with a colour palette and six overviews: classes, so it must not be averaged | CC BY 4.0 |
| [USGS elevation tile](https://prd-tnm.s3.amazonaws.com/StagedProducts/Elevation/1/TIFF/current/n37w113/USGS_1_n37w113.tif) | 53 MB | 52 MB | Float32 COG, LZW with predictor 3, nodata -999999, EPSG:4269. For hillshade and slope | Public domain |

The USGS address is a "current" folder, so its content can change: record a checksum when downloading.

## 4. Projections

[OSGeo's GeoTIFF samples](https://download.osgeo.org/geotiff/samples/), mostly from 2007 or earlier: `intergraph/` and
`pci_eg/` have about one file per projection, each with a `.lgo` listing of its keys and corner coordinates. Only
`intergraph/krovak.tif` was opened: its corners match the listing, but GDAL reports a local CRS because the file leaves
its projection undefined. OSGeo warns that the samples do not all follow the standard and that the listed
latitudes and longitudes are not authoritative; use PROJ for those.

## 5. Aukerman: one survey, three matching rasters

A real WebODM result (ODX 3.8.7, 2026-12-12) from OpenDroneMap's
[Aukerman photos](https://github.com/OpenDroneMap/odm_data_aukerman), CC0-1.0. All decoded.

| File | Size | Contents | Checksums |
|---|---|---|---|
| Orthophoto | 90.6 MB | 7539 x 6317, red, green, blue and opacity, 18% transparent | 1020, 9306, 42026, 32716 |
| Surface model (DSM) | 72.1 MB | 7538 x 6316, float32, 23% nodata (-9999), 223.568 to 267.073 | 46714 |
| Terrain model (DTM) | 65.0 MB | 7538 x 6315, float32, 24% nodata (-9999), 216.395 to 264.062 | 9775 |

All three are cloud-optimized, Deflate, 256 x 256 tiles, five overviews, EPSG:32617. What they are good for:

- **Grids that nearly match:** the DTM is offset from the DSM by 0.6 and 0.7 of a pixel, and the orthophoto's pixels are
  slightly smaller. DSM minus DTM needs resampling, not pixel-by-pixel subtraction.
- **Heights above ground:** compared to the nearest pixel, 35% of the area is more than 2 m above the ground, and 1.3%
  is more than 0.1 m below it, which a surface should not be. Tools must cope with negative heights.

The full files are only on the developer's machine, since anyone else has to process the photos themselves. Pieces of
512 x 512 pixels are in `crates/core/tests/data/aukerman`, used by `crates/core/tests/drone_survey.rs`.

## WebODM's datasets

[webodm.org/datasets](https://webodm.org/datasets/) lists drone photos. Of the GitHub repositories it links to, only
Brighton Beach's was found to hold a GeoTIFF of a finished map, the surface model above. Many of the same datasets have
a finished orthophoto on [DroneDB](https://hub.dronedb.app/r/odm), 25 when checked, from under 1 to 824 MB. None has an
elevation model there. A matching surface model, terrain model and orthophoto need a WebODM run with the DSM and DTM
options on. Licences differ by dataset, and some state
none.

In the same folders, the Brighton Beach `odm_orthophoto_render.tif` has no georeferencing: a useful check that the
app copes with a plain TIFF.
