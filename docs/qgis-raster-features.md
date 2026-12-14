# QGIS raster features: what geotiffy will cover

**Agreed by the user, 2026-12-12.**

- **First:** in the first release.
- **Later:** after it, many of them together with vector layers.
- **Out:** not planned.

"Work" says who does the raster work:

- **GDAL:** a GDAL tool does it, already compiled into our program. We add the window, the command and the tests.
- **GDAL+:** the same, but it needs something our build leaves out, named in the note.
- **Ours:** we write it.

Sources: the QGIS user manual and the QGIS 4.4.0 source, and the source of the GDAL 3.13.4 we build. Small variants share
a row. Plugins are not counted, except where a note says so. The GDAL tools were found in our built library but not run
yet, and the Rust `gdal` crate does not offer them: reaching them takes a small binding of our own.

## 1. Look at a raster

| Feature | Release | Work | Note |
|---|---|---|---|
| Pan, zoom, zoom to layer, actual size, previous and next view | First | Ours | |
| Build overviews (pyramids) | First | GDAL | Needed for large files without them |
| Layer list: order, show or hide, opacity, rename | First | Ours | Holds any kind of layer, for vectors later |
| Show layers with different CRSs together | First | GDAL | Reprojects while drawing |
| Coordinates, scale and CRS under the cursor | First | Ours | |
| Identify: the value of every band at a click | First | GDAL | |
| Measure length and area | First | Ours | On the ellipsoid, as QGIS does |
| Layer information: size, type, CRS, bands, metadata | First | GDAL | `info` does this already |
| Histogram | First | Ours | |
| Elevation profile along a line | First | Ours | |
| Save the view as an image | First | Ours | |
| Measure bearings and angles | Later | Ours | |
| Layer groups, map themes | Later | Ours | |
| Bookmarks, overview panel | Later | Ours | |
| Several map views side by side | Later | Ours | |
| Scale bar, north arrow, grid, title on the map | Later | Ours | |
| Show or hide a layer by scale | Later | Ours | |
| Web basemap from map tiles (XYZ) under the data | First | Ours | Off until the user turns it on: the tile service sees which area is viewed. Needs a network library, and credit to the map's source on screen |
| Other web map services (WMS, WMTS) | Later | Ours | |
| 3D view | Later | Ours | Large |
| Print layouts | Later | Ours | Large: a page designer with legends and PDF output |
| Time and elevation controllers, animation | Out | Ours | |
| Browser panel for files and databases | Out | Ours | The system's file dialog and double-click replace it |

## 2. Style a raster

| Feature | Release | Work | Note |
|---|---|---|---|
| Multiband colour: choose the red, green and blue bands | First | Ours | |
| Single band grey | First | Ours | |
| Single band with a colour ramp, and classes | First | Ours | Continuous, equal interval, quantile |
| Palette and unique values | First | Ours | Uses the file's own palette when it has one |
| Hillshade as a style | First | Ours | Computed while drawing, no new file |
| Minimum and maximum: from the data, percentile cut, standard deviations, current view | First | Ours | |
| Nodata, extra transparent values | First | Ours | |
| Smoothing when zoomed in or out (nearest, bilinear, cubic) | First | Ours | |
| Brightness, contrast, gamma, saturation | First | Ours | |
| Legend with the colours and values | First | Ours | |
| Copy a style to another layer, save and load it | First | Ours | In our own format |
| Blending modes (multiply and others) | Later | Ours | |
| Contour lines as a style | Later | Ours | |
| Raster attribute tables | Later | GDAL | |
| Read QGIS style files (`.qml`) | Later | Ours | Helps people moving from QGIS |
| Single colour, arrows for direction data | Out | Ours | |
| Cell labels, map tips, opacity from expressions | Out | Ours | |

## 3. Edit and convert

| Feature | Release | Work | Note |
|---|---|---|---|
| Change pixel values, with undo | First | Ours | Not in QGIS itself: needs its Serval plugin |
| Change CRS, nodata, metadata, scale and offset | First | GDAL | GDAL edits the file in place, so ours must work on a copy |
| Save as: compression, tiles, pixel type | First | GDAL | |
| Save as a cloud-optimized GeoTIFF | First | GDAL | |
| Reproject | First | GDAL | With the common datum grids built in |
| Resize or change the resolution | First | GDAL | |
| Clip to a rectangle | First | GDAL | |
| Clip to a polygon from a file | First | GDAL | Reads GeoJSON and Shapefile already |
| Merge several files into one | First | GDAL | |
| Pick, reorder and stack bands | First | GDAL | |
| Fill nodata gaps | First | GDAL | |
| Align rasters to one grid | Later | GDAL | |
| Virtual raster (VRT) | Later | GDAL | |
| Remove black or white borders | Later | GDAL | |
| Convert between RGB and palette | Later | GDAL | |
| Georeferencer: place a scanned map with control points | Later | GDAL | GDAL does the warping; the point editor is ours, and large |
| Open other formats that need no extra library (PNG, JPEG, ERDAS Imagine, ASCII grid and others) | First | GDAL+ | PNG, JPEG, ERDAS Imagine and ASCII grid are done. Each other one has to be switched on in the build |
| Open formats that need a library (JPEG 2000, WebP, JPEG XL) | Later | GDAL+ | Each library is checked before it is added |
| Save as other formats | Later | GDAL+ | |
| Map tiles (XYZ folders, MBTiles) | Later | GDAL+ | Needs PNG output, and SQLite for MBTiles |
| Split into tiles, tile index | Later | GDAL | |
| Export to XYZ text | Later | Ours | |

## 4. Analyse

| Feature | Release | Work | Note |
|---|---|---|---|
| Raster calculator | First | Ours | With our own formula reader, see below |
| Statistics, unique values with counts and areas | First | Ours | |
| Hillshade, slope, aspect | First | Ours | From the code of the relief style, which knows the size of a pixel on the ground in each row |
| Ruggedness, roughness, topographic position | First | Ours | |
| Colour relief | First | Ours | The style of a layer, written as a file |
| Contour lines to a file | First | Ours | GeoJSON, Shapefile and DXF, each written by GDAL but for the lines of a DXF. Shown on the map once vector layers exist |
| Zonal statistics, zones from a raster or polygon file | First | Ours | Counting partly covered cells exactly would need GEOS |
| Reclassify by table, rescale, round | First | Ours | Rescaling and rounding through the calculator |
| Volume above or below a level | First | Ours | Common in drone work. Also against the heights along an outline, or a second raster |
| Remove small patches (sieve) | First | GDAL | |
| Distance to cells (proximity) | Later | GDAL | |
| Raster to polygons | Later | GDAL | |
| Viewshed | Later | GDAL | |
| Pansharpening | Later | GDAL | |
| Blur and other neighbourhood filters | Later | GDAL | |
| Sample values at points from a file | Later | Ours | |
| Zonal histogram | Later | Ours | |
| Statistics across several rasters, cell by cell | Later | Ours | |
| Total curvature | Later | Ours | |
| Hydrology: fill sinks, flow direction, channels, basins, stream order | Later | Ours | GDAL has no tool for it. Large |
| Interpolate points to a raster (IDW, TIN, splines) | Later | Ours | GDAL covers some methods. Needs vector layers |
| Heatmap, line density | Later | Ours | Needs vector layers |
| Ground filter and smoothing for elevation models | Later | Ours | |
| Hypsometric curves | Out | Ours | |
| Fuzzy membership, rank, percentile and frequency across rasters | Out | Ours | The calculator covers part of it |
| Random and constant rasters, cell index | Out | Ours | |

## 5. Work with the program

| Feature | Release | Work | Note |
|---|---|---|---|
| Open files by double-click and drag and drop | First | Ours | |
| Projects: layers, order, styles and view in one file | First | Ours | |
| Every tool also as a command | First | Ours | Takes the place of QGIS's batch window |
| Progress and cancel for long work | First | Ours | |
| Undo and redo | First | Ours | |
| Recent files, remembered settings | First | Ours | |
| Python scripting | First | Ours | As the Python SDK |
| History of the tools run, to run again | Later | Ours | |
| Interface in other languages | Later | Ours | |
| Open QGIS projects (`.qgs`, `.qgz`) | Later | Ours | Raster layers only at first |
| Graphical model builder | Out | Ours | Scripts and commands replace it |
| Python plugins inside the program | Out | Ours | Would mean shipping Python |
| QGIS Server settings | Out | Ours | |

## Decisions

Made by the user, 2026-12-12:

1. **Other raster formats:** yes, where they fit the design. Read as: first the formats GDAL opens by itself, then those
   that need another library.
2. **Basemaps:** sooner than the remote files phase. Read as: one map tile layer in the first release, other services later.
3. **Formula reader for the raster calculator:** our own, in Rust, with muparser as the fallback.

Made on 2026-12-14: `min`, `max` and all other functions of the calculator give no data when one of their values is missing, as in
QGIS. `ifmissing` replaces missing values.

### Formula readers, checked and measured 2026-12-12

Measured on one thread on the development machine, 400,000 to 4 million pixels held in memory. The last column is for
`(A-B)/(A+B)`. Reading and writing the file comes on top, and is the same for all.

| Candidate | Licence, state | Findings | Million pixels/s |
|---|---|---|---|
| Our own (a 36-line prototype, since deleted) | Ours | Works on blocks of 1,024 values. Refuses overlong and deeply nested formulas | 691 |
| muparser 2.3.5 and 2.4.0-rc1 | BSD-2-Clause, active, effectively one maintainer, no advisory found, fuzzed by OSS-Fuzz | Correct, and refuses hostile formulas. GDAL's calculator supports it. C++ | 93 to 107 |
| TinyExpr | Zlib, active, C | **Crashes** on a very long formula. `-2^2` gives 4 | 62 |
| `exmex` 0.22.0 | Apache-2.0, active, 51 stars | No comparisons for plain numbers, does not read `1e3`, `-2^2` gives 4 | 45 |
| `rhai` 1.27.0 | MIT or Apache-2.0, very active | A whole scripting language. `5/2` gives 2 | 5 |

Not measured: `evalexpr` (AGPL-3.0, does not fit our licence), `fasteval` (last release 2020), `meval` (2018), ExprTk
(a 1.7 MB C++ header, no commits in 12 months, and GDAL's calculator has no option for it) and `cel` (made for rules,
not for arithmetic on many values). Whitebox Tools, a raster program in Rust, uses `evalexpr` 10 and `fasteval`.

Why our own:

- QGIS writes `"layer@1" * 2`, with `AND`, `OR` and `if()`. No candidate reads that, so following QGIS means writing
  the reading part anyway.
- It is memory-safe. Formulas arrive in project files from other people.
- The same code can show a formula's result live in the viewer.

What it costs: we also read the input in blocks and write the output, which safe editing and volumes need anyway.

Found by comparing 1,200 random formulas with muparser: 4 differed. The two examined came from `min` and `max`, where
Rust skips a missing value (NaN) and muparser returns it. Decided since: ours returns it too.

If muparser is used after all, 2.3.5 will do. Its one wrong result seen here is `0.5&&1` giving 0, fixed in 2.4.0.
