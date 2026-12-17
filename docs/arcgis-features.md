# ArcGIS features: what Geotiffy takes up, in its own way

**Themes chosen by the user, 2026-12-16:** 1, 2, 3, 4 and 5 below. Each is a phase, planned in detail with the user before it is built, so the
contents here are proposals. The order in which they are built is in [upcoming-changes.md](../upcoming-changes.md).

Features of ArcGIS Pro, its extensions and Drone2Map that the [list from QGIS](qgis-raster-features.md) lacks, or has as "Later".
QGIS often has a plugin for them. What Geotiffy adds is that they are built in, work together, need no setup, and give the same result
in the window, the command line and Python.

How this was researched (2026-12-16): four areas read in Esri's, QGIS's and GDAL's documentation, and each finding checked a second time
against documentation and our code. Rows marked * had no second check. No ArcGIS tool and no plugin was run. Forums could hardly be read, so
the order rests on fit and effort, not on measured demand. ArcGIS's help does not always name the licence that a feature needs.

Work: S small, M medium, L large.

## 1. What changed between two surveys

| Feature | In ArcGIS | In QGIS | Ours | Work |
|---|---|---|---|---|
| Swipe and flicker | [Compare group](https://doc.esri.com/en/arcgis-pro/latest/help/data/imagery/raster-display-ribbon.html) | Plugins, such as [MapSwipe](https://plugins.qgis.org/plugins/mapswipetool_plugin/) and View Swipe | Any two layers, the same colours on both sides, both values and their difference at the pointer, also in the saved picture. Flicker only while a key is held: fast flashing can harm people | M |
| Compare two files | [Raster Compare](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/data-management/raster-compare.html), every licence | No tool found in the core | `geotiffy compare`: a plain sentence, a tolerance, and an exit code for scripts | M |
| Change map | [Cut Fill](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/3d-analyst/cut-fill.html), an extension | Volume of one surface in the core; several plugins compare two | Numbered areas of cut and fill, a table that goes to each, and "Ignore changes smaller than". Always shows the volume left out, and names a sideways shift as a cause of false change | M |
| Line up with another layer | [Automatic georeferencing](https://doc.esri.com/en/arcgis-pro/latest/help/data/imagery/georeferencing-a-raster-automatically-to-another-raster.html) | By hand in the core | Shift only, for repeated flights, with a matcher of our own (see "Not planned") | M |

Builds on `sheets.rs`, `volumes.rs`, `compute.rs`, and `tiles.rs` and `canvas.rs` in the app. Numbering areas is new: `patches.rs` only counts and removes.

## 2. Can I trust this surface, and hand it over

| Feature | In ArcGIS | In QGIS | Ours | Work |
|---|---|---|---|---|
| Check against surveyed points | [Drone2Map's report](https://doc.esri.com/en/arcgis-drone2map/latest/help/processing-report.html), for its own projects only | No plugin found in two searches | Any raster and a CSV file: error of each point, mean offset, RMSE, and hints at a wrong height system | M |
| Stockpile report | [Drone2Map](https://doc.esri.com/en/arcgis-drone2map/latest/help/measure.html) | Plugins, such as Volume Calculation Tool and EarthWorkQ | Density, several bases side by side, a picture and section of each pile, as HTML. Names from files are escaped | M |
| Cross-sections along a line * | [Transects](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/data-management/generate-transects-along-lines.html), then [Stack Profile](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/3d-analyst/stack-profile.html) (3D Analyst) | [Advanced Profile Tool](https://plugins.qgis.org/plugins/advanced_profile_tool/) | "Every 20 m, 30 m wide", all surveys in one chart, cut and fill area of each section, CSV and DXF | M |
| How a file was made | [Geoprocessing history](https://doc.esri.com/en/arcgis-pro/latest/help/analysis/geoprocessing/basics/geoprocessing-history.html), also in the metadata | [History](https://docs.qgis.org/4.4/en/docs/user_manual/processing/history.html) of the program | Inside each result, with file names but no folders or user names. "Run again" later | M |
| Area of each class in each zone * | [Tabulate Area](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/spatial-analyst/tabulate-area.html), Spatial Analyst | Zonal histogram: pixels, not areas | Hectares and percent in "Zones" | S |

Needs a reader for points and their drawing on the map, which would be the first piece of viewing vector layers.

## 3. See it while you change it

| Feature | In ArcGIS | In QGIS | Ours | Work |
|---|---|---|---|---|
| Histogram to drag | [Histogram](https://doc.esri.com/en/arcgis-pro/latest/help/data/imagery/histogram-stretching.html) | In the core, by buttons | Handles in "Style", and the map follows | S |
| Light from several sides | [Hillshade function](https://doc.esri.com/en/arcgis-pro/latest/help/analysis/raster-functions/hillshade-function.html) | In the core | As GDAL computes it, so that it can be checked | S |
| Values between two limits | [Mask function](https://doc.esri.com/en/arcgis-pro/latest/help/analysis/raster-functions/mask-function.html) | Transparency table | A slider, with the area and volume of what is shown | M |
| Band combinations and indices | [Indices gallery](https://doc.esri.com/en/arcgis-pro/latest/help/data/imagery/indices-gallery.html) | Plugins, such as [CropSense](https://plugins.qgis.org/plugins/CropSense/) and EnMAP-Box | Finds the bands by role, wavelength or name, asks once, and remembers. First as presets of the calculator | M |
| Shade with a height layer | [Blending](https://doc.esri.com/en/arcgis-pro/latest/help/mapping/layer-properties/apply-visual-effects.html) | Blending modes | One choice in place of blending modes | M |
| Live layers | [Raster functions](https://doc.esri.com/en/arcgis-pro/latest/help/analysis/raster-functions/raster-functions.html) | Virtual layers for formulas | A formula or slope on the map without a file, and "Make a file" for the same in full | L |
| Contour lines as a style | [Contour function](https://doc.esri.com/en/arcgis-pro/latest/help/analysis/raster-functions/contour-function.html) | In the core | An interval that follows the view | M |

Only live layers need a new kind of layer: today each is a file or a basemap.

## 4. From raw surface to clean ground

| Feature | In ArcGIS | In QGIS | Ours | Work |
|---|---|---|---|---|
| Level to the ground around, find spikes | [Pixel Editor](https://doc.esri.com/en/arcgis-pro/latest/help/analysis/image-analyst/editing-elevation-pixels.html), Image Analyst | Plugin [Serval](https://plugins.qgis.org/plugins/Serval/), in part | In "Edit", with undo. For large buildings and slopes, where filling falls short | S |
| Copy from another layer | Pixel Editor | Not looked into | In "Edit" | M |
| Smoothing that keeps edges | [Feature Preserving Smoothing](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/spatial-analyst/feature-preserving-smoothing.html), Spatial Analyst | In the core since 4.0 | A limit on the total change of height, where ArcGIS limits each round | M |
| Slope and curvature at a chosen scale | [Surface Parameters](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/spatial-analyst/surface-parameters.html), an extension | GRASS | "Over a distance of ... metres" | M |
| Neighbourhood statistics * | [Focal Statistics](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/spatial-analyst/focal-statistics.html), an extension | GRASS, sized in cells | A circle in metres: mean, median, lowest, highest, range, spread | S |
| Index contours without tiny rings | [Contour with Barriers](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/3d-analyst/contour-with-barriers.html), an extension | Not in the core tool | Every fifth line on its own layer in DXF, and a shortest ring | S |
| Suggest what is not ground | Pixel Editor's terrain filter | In the core | A mask that the user corrects. Last, and by itself | L |

## 5. Water and sight

Theme 6 in the question to the user.

| Feature | In ArcGIS | In QGIS | Ours | Work |
|---|---|---|---|---|
| Fill with water | [Storage Capacity](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/spatial-analyst/storage-capacity.html), Spatial Analyst | Plugins in part; GRASS `r.lake` | Click a hollow: area, depth, volume, and the height at which it spills over. Not a flood model, and says so | M |
| Viewshed at the pointer | [Geodesic Viewshed](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/spatial-analyst/viewshed-2.html), an extension | In the core, one observer | Follows the pointer, and shows how high something must be to be seen. GDAL computes it | M |
| Watershed from a click | [Derive Continuous Flow](https://doc.esri.com/en/arcgis-pro/latest/tool-reference/spatial-analyst/derive-continuous-flow.html), Spatial Analyst | In the core since 4.4 | Two plain questions and no filling first. A later part | L |

Needs one rule for large files: first on the overview, then in a limited area at full detail.

## Beside the themes

- **A folder of tiles as one layer** (L) *: ArcGIS has [mosaic datasets](https://doc.esri.com/en/arcgis-pro/latest/help/data/imagery/mosaic-datasets.html).
  Best planned with remote files, since both change how sources are read. Keep our own list of files: opening GDAL's VRT or tile index files from others would
  let one file name any other.
- **Small additions for any phase:** statistics across several layers, and `--like` to give a result the grid of another file.

## Not planned

| Feature | Why |
|---|---|
| A web page file to share | The user, 2026-12-16: Geotiffy itself is easy for sharing |
| Suitability modelling, saved recipes | Close to fuzzy membership and the model builder, which are "Out" in the list from QGIS |
| Classes from colours, and their accuracy | Shadow, water and dark soil mix in drone pictures. Free QGIS plugins do it |
| GDAL's automatic point matching | Based on SURF. Google Patents shows [US 8,165,401](https://patents.google.com/patent/US8165401B2/en) as active until 2029. Whether it applies is a legal question, so don't call `GDALComputeMatchingPoints` |
| Two-way scatter plot, landforms, walking time, moving shadows | Much work for narrow use |
| Flood simulation, deep learning, orthophotos from photos | Each is a program of its own |

## To decide when a phase is planned

- **Theme 1:** the exit code of `compare` for "the files differ". 0, 1, 2 and 130 are taken. Proposed: 3.
- **Theme 2:** whether the record of how a file was made is on by default. Proposed: yes, with a switch.
- **Theme 5:** "Hypsometric curves" are "Out". A curve of height, area and volume inside "Fill with water" comes close. Proposed: only there.
- **Reading point clouds** (LAS, LAZ) into a raster would fit drone work, but opens a new kind of data. Not chosen, only noted.
