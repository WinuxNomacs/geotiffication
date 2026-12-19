# Upcoming changes

## Phases (current and upcoming)

**Goal (user, 2026-12-12):** cover 90% of what QGIS does, in one program that is easy to run. Rasters first, with a
release, then vector layers: viewing first, editing and analysis later. The agreed raster features, and which of them
are in the first release, are in [docs/qgis-raster-features.md](docs/qgis-raster-features.md).

**Up next**

The user's priorities of 2026-12-17: comparing surveys, seeing while changing, water and sight, and vector viewing, in the order that the design asks for
([why this order](#why-this-order)).

1. Vector layers: viewing, with points from CSV files ([plan](#next-vector-layers-viewing)). Parts 1 and 2 of 8 are done and merged; part 3 (clicks, style,
   colour by column or height) is next, to be planned with the user.
2. See it while you change it: histogram to drag, light from several sides, values between two limits, indices, live layers
3. What changed between two surveys: change map, numbered areas of cut and fill, lining up
4. Water and sight: fill with water, viewshed, watershed

**Before the next release** (the user, 2026-12-17)

- Signed programs for Windows: the user applies to the SignPath Foundation, which takes only projects that have been released. Starts once they accept.

**Later**

5. Can I trust this surface, and hand it over: surveyed points, reports, cross-sections, how a file was made
6. From raw surface to clean ground: repairs, smoothing, slope over a distance
7. Vector layers: editing and analysis
8. Remote files (cloud-optimized GeoTIFF over HTTP), and a folder of tiles as one layer
9. The raster features marked "Later"
10. Background themes
11. Python SDK, concurrent and async: threads that never wait for each other, no extra copies, stopping, `geotiffy.aio` ([plan](#planned-python-sdk-concurrent-and-async))

2 to 6 come from research into ArcGIS: [docs/arcgis-features.md](docs/arcgis-features.md).

**Where to go on** (2026-12-19): macOS is merged into `main`, not released yet. Next: vector layers (1 above). Still to try on the Mac by a
person: the trackpad and light mode.

**Done**

- macOS (2026-12-19): Geotiffy builds, passes its tests and runs on Apple silicon, as `Geotiffy.app` in a signed and notarized disk image made by
  the release workflow, or by hand with the skill `macos-release-by-hand`. Cmd+Q and logging out ask before edits are lost, files open from the
  Finder, the menu bar has the usual items. Not released yet. Code in `crates/geotiffy/src/app/macos` and `app/shutdown`, packaging in
  `crates/xtask/src/package.rs` and `installer/macos`, checks in the skill `check-window`, results [below](#macos-for-the-session-on-the-users-mac).
- Compare two layers (2026-12-17): a line between two layers on the map, the space bar, "Same colours", the command `compare`, "Compare" in the panel
  "Analyse" and `compare` in Python. Not released yet. Code in `comparing.rs` of `crates/core/src` and of `crates/geotiffy/src/app`, and
  `crates/geotiffy/src/compare.rs`, tests in the files named `comparing.rs`, plan and results [below](#done-compare-two-layers).
- Packaging and first release (2026-12-16): version 0.1.0 for Windows and Linux is on
  [GitHub](https://github.com/WinuxNomacs/geotiffy/releases/tag/v0.1.0) and [PyPI](https://pypi.org/project/geotiffy/). Packages are made by
  `crates/xtask/src/package.rs`, `installer` and `.github/workflows`. Design and results [below](#done-packaging-and-first-release).
- Python SDK (2026-12-15): the package `geotiffy` reads, writes, edits, analyses and draws files from Python 3.11 on, and opens and makes projects. Code in
  `crates/python`, tests in `crates/python/tests`, the guide in [docs/python.md](docs/python.md), design and results [below](#done-python-sdk). It goes to PyPI with the
  first release.
- The editor no longer checks the code without end after a change to GDAL's build (2026-12-15, reported by the user): the build unpacks GDAL and
  PROJ without their `.md` and `.toml` files (`unpack` in `crates/gdal-src/build.rs`). rust-analyzer watches the folder they went to, and each
  change there made it start its check, and with it the build of GDAL, again. Shown with rust-analyzer on a copy of the repository and a script in
  the place of the editor: 93 checks in two minutes before, and 4 until GDAL was built after.
- Files written at the same time no longer wait forever (2026-12-15, found by a test that hung): a fault in GDAL, repaired in our build
  (`repair_threads` in `crates/gdal-src/build.rs`), test in `crates/core/tests/converting.rs`. All files that are being written share GDAL's
  threads, and a finished job woke only one of those waiting. It showed when several conversions were stopped, or failed on damaged files, at the
  same moment: the test of files cut short hung in 13 of 40 runs. It matters most for the Python SDK, where scripts run several conversions side by
  side. GDAL's development branch has the fault too (seen on 2026-12-15).
- Smoothing what is filled (2026-12-15, asked for by the user): "Smooth what is filled" with a radius in the panels "Edit" and "Export", and
  `--smooth` for `fill` and `edit --fill`. Off unless asked for. Code in `crates/core/src` (`gaps.rs`, `smooth.rs`), results
  [below](#results-of-smoothing-what-is-filled).
- Basemap, part 2 (2026-12-15): basemaps in the window, from "Add a basemap" in the "..." menu of the panel "Layers", with the user's own
  services, the credit on the map, and a question before a project connects to a service. Code in `crates/geotiffy/src/app` (`basemaps.rs`,
  `downloads.rs`) and `crates/core/src/basemap.rs`, tests beside the code and in `crates/geotiffy/src/app/tests/basemaps.rs`, results
  [below](#results-of-basemap-part-2). With it, the phase is complete.
- Basemap, part 1 (2026-12-15): map tiles of OpenStreetMap, Sentinel-2 cloudless or a service given by its address, drawn in any
  coordinate system, kept on the disk, in `picture --basemap` and in projects. Code in `crates/core/src` (`basemap.rs`, `web.rs`,
  `tile_cache.rs`, `project.rs`, `map_picture.rs`) and `crates/geotiffy/src/picture.rs`, tests beside the code, in
  `crates/core/tests/basemaps.rs`, `crates/core/tests/projects.rs` and `crates/geotiffy/tests/command_line.rs`, with the test server in
  `crates/test-files/src/tile_server.rs`, results [below](#results-of-basemap-part-1).
- Projects and settings, part 3 (2026-12-15): the window remembers its size and place, the panels, the folder of each file dialog
  and the files and projects opened last ("Recent" in the menu "File", and "Opened last:" on the empty map). `GEOTIFFY_SETTINGS`
  names another settings file. Code in `crates/geotiffy/src/app` (`settings.rs`, `open_dialog.rs`, `canvas.rs`), tests in
  `crates/geotiffy/src/app/tests/settings.rs` and beside `open_dialog.rs`, results [below](#results-of-projects-part-3). With it, the
  phase is complete.
- Projects and settings, part 2 (2026-12-14): projects in the window, from a menu "File" that replaces "Open" and "Save picture",
  layers whose file is missing, files on other computers, the questions before changes are lost, the title. Code in
  `crates/geotiffy/src/app` (`projects.rs`, `canvas.rs`, `layers.rs`, `editing/window.rs`) and `crates/core/src/map.rs`, tests in
  `crates/geotiffy/src/app/tests/projects.rs`, results [below](#results-of-projects-part-2).
- Projects and settings, part 1 (2026-12-14): the project file and `geotiffy picture` of a project. Code in `crates/core/src/project.rs`
  (and `crs.rs` for reading a system without file or network access) and `crates/geotiffy/src/picture.rs`, tests beside the code, in
  `crates/core/tests/projects.rs` and `crates/geotiffy/tests/command_line.rs`, results [below](#results-of-projects-part-1).
- Editing with undo, part 3 (2026-12-14): filling from around, raising, multiplying and smoothing, in the panel "Edit" and the command
  `edit`, and a brush on the map. Code in `crates/core/src` (`retouch.rs`, `repaint.rs`, `edit.rs`), `crates/geotiffy/src/edit.rs` and
  `crates/geotiffy/src/app` (`editing.rs`, `editing/`, `canvas.rs`), tests beside them, in `crates/core/tests/editing/retouching.rs`,
  `crates/geotiffy/tests/command_line.rs` and `crates/geotiffy/src/app/tests/editing.rs`, results
  [below](#results-of-editing-part-3). With it, the phase is complete.
- Review of all tests (2026-12-14), asked by the user before part 3: the run takes 22 s instead of 29, tests that repeated each other
  are merged, and tests check what their names say. Results [below](#results-of-the-review-of-the-tests).
- Editing with undo, part 2 (2026-12-14): the panel "Edit", one way for the map and every tool to open the file of a layer with
  its unsaved edits, and the questions before edits are lost. Code in `crates/geotiffy/src/app` (`files.rs`, `editing.rs`,
  `editing/`), tests in `crates/geotiffy/src/app/tests/editing.rs` and beside the code, results [below](#results-of-editing-part-2).
- Editing with undo, part 1 (2026-12-14): the engine for edits, undo and saving, what a file says about itself, and the command `edit`.
  Code in `crates/core/src` (`edit.rs`, `pieces.rs`, `repaint.rs`, `shrink.rs`, `overlay.rs`, `saving.rs`, `description.rs`,
  `new_file.rs`) and `crates/geotiffy/src/edit.rs`, tests beside them, in `crates/core/tests/editing` and in
  `crates/geotiffy/tests/command_line.rs`, results [below](#results-of-editing-part-1).
- Analysis, part 4 (2026-12-14): numbers for each of several zones, and volumes against a level, a base from an outline or another
  surface, in the panel "Analyse" and as the commands `zones` and `volume`. Code in `crates/core/src` (`zones.rs`, `volumes.rs`,
  `within.rs`, `cut.rs`, `task.rs`), `crates/geotiffy/src/zones.rs` and `crates/geotiffy/src/app` (`summing.rs`, `sources.rs`),
  tests in `crates/core/tests` (`zones.rs`, `volumes.rs`), `crates/geotiffy/tests/command_line.rs` and
  `crates/geotiffy/src/app/tests.rs`, results [below](#results-of-analysis-part-4). With it, the phase is complete.
- Analysis, part 3 (2026-12-14): the shape of the ground, contours as GeoJSON, Shapefile and DXF, and colours as a style shows them, in
  the panel "Analyse" and as the commands `terrain`, `contours` and `colours`. Code in `crates/core/src` (`terrain.rs`, `contours.rs`,
  `lines.rs`, `colouring.rs`, `relief.rs`, `compute.rs`, `new_file.rs`), `crates/geotiffy/src/terrain.rs` and
  `crates/geotiffy/src/app` (`computing.rs`, `making.rs`), tests in `crates/core/tests` (`terrain.rs`, `contours.rs`),
  `crates/geotiffy/tests/command_line.rs` and `crates/geotiffy/src/app/tests.rs`, results [below](#results-of-analysis-part-3).
- Analysis, part 2 (2026-12-14): the calculator, tables of new values, and removing small patches, in the panel "Analyse" and as the
  commands `calculate`, `reclassify` and `sieve`. Code in `crates/core/src` (`formula.rs`, `reclassify.rs`, `patches.rs`, `task.rs`,
  `compute.rs`), `crates/geotiffy/src/compute.rs` and `crates/geotiffy/src/app` (`computing.rs`, `making.rs`, which "Export" uses
  too), tests beside them, in `crates/core/tests/computing.rs`, `crates/geotiffy/tests/command_line.rs` and
  `crates/geotiffy/src/app/tests.rs`, results [below](#results-of-analysis-part-2).
- Analysis, part 1 (2026-12-14): histogram, profile, and counted values with their areas, in the panels "Analyse" and "Chart" and in
  the commands `stats` and `profile`. Code in `crates/core/src` (`counting.rs`, `profile.rs`, `areas.rs`, `table.rs`),
  `crates/geotiffy/src/app` (`analysing.rs`, `chart.rs`, `panels.rs`) and `crates/geotiffy/src` (`stats.rs`, `profile.rs`), tests
  beside them, in `crates/core/tests/charts.rs`, `crates/geotiffy/tests/command_line.rs` and `crates/geotiffy/src/app/tests.rs`,
  results [below](#results-of-analysis-part-1).
- A new name (2026-12-14): "geotiffication" became "geotiffy" everywhere. Style files with the old mark still open: code and
  test in `crates/core/src/style_file.rs`. Details [below](#done-a-new-name).
- Convert, part 3 (2026-12-13): `merge`, `stack`, `fill` and `overviews`, the same in the window, and opening PNG, JPEG, ERDAS
  Imagine and ASCII grid files. Code in `crates/core/src` (`sheets.rs`, `gaps.rs`, `compute.rs`, `convert.rs`),
  `crates/gdal-src/build.rs`, `crates/geotiffy/src` (`convert.rs`, `overviews.rs`, `app/exporting.rs`), tests in
  `crates/core/tests` (`joining.rs`, `formats.rs`), `crates/geotiffy/tests/command_line.rs` and
  `crates/geotiffy/src/app/tests.rs`, results [below](#results-of-convert-part-3).
- Convert, part 2 (2026-12-13): the correction grids of eight countries in the program, and how accurate a conversion is in the
  Export panel, `convert` and `info`. Code in `crates/gdal-src` (`build.rs`, `downloads.rs`, `border.*`) and
  `crates/core/src/accuracy.rs`, tests in `crates/core/tests/datums.rs`, `crates/geotiffy/tests/command_line.rs` and
  `crates/geotiffy/src/app/tests.rs`, results [below](#results-of-convert-part-2).
- Convert, part 1 (2026-12-13): the Export panel, and `convert` with an area, polygons, coordinate system, pixel size, bands,
  kind of number, JPEG and LERC. Code in `crates/core/src` (`convert.rs`, `compute.rs`, `cut.rs`, `numbers.rs`,
  `translate.rs`), `crates/geotiffy/src/app/exporting.rs` and `crates/geotiffy/src/convert.rs`, tests beside them, in
  `crates/core/tests/exporting.rs` and in `crates/geotiffy/src/app/tests.rs`, results [below](#results-of-convert-part-1).
- Styling, part 3 (2026-12-13): finishing, styles kept as files, and the command `picture`. Code in `crates/core/src`
  (`finish.rs`, `style_file.rs`, `picture.rs`), `crates/geotiffy/src/app` (`styling.rs`, `saving.rs`) and
  `crates/geotiffy/src/picture.rs`, tests beside them, in `crates/core/tests/finishing.rs` and in
  `crates/geotiffy/tests/command_line.rs`, results [below](#results-of-styling-part-3).
- Styling, part 2 (2026-12-13): classes, unique values and relief. Code in `crates/core/src` (`classes.rs`, `relief.rs`,
  `ranges.rs`, `picture.rs`) and `crates/geotiffy/src/app` (`styling.rs`, `legend.rs`), tests beside them and in
  `crates/core/tests` (`classes.rs`, `relief.rs`), results [below](#results-of-styling-part-2).
- Styling, part 1 (2026-12-13): bands, colour ramps, palettes and ranges, the Style panel and the legend. Code in
  `crates/core/src` (`style.rs`, `ranges.rs`, `ramps.rs`, `picture.rs`) and `crates/geotiffy/src/app` (`styling.rs`,
  `legend.rs`), tests beside them and in `crates/core/tests/styling.rs`, results [below](#results-of-styling-part-1).
- Map view, part 2 (2026-12-13): the status bar, the values at a click, measuring, and saving the map as a picture. Code in
  `crates/core/src` (`identify.rs`, `ruler.rs`, `map_picture.rs`) and `crates/geotiffy/src/app`, tests beside them and
  in `crates/core/tests/map_tools.rs`, results [below](#results-of-part-2).
- Map view, part 1 (2026-12-13): several large rasters on one map, with layers, panels that float or dock, the 3D grid and
  automatic overviews. Code in `crates/core/src` (`map.rs`, `placed.rs`, `picture.rs`, `overviews.rs`) and
  `crates/geotiffy/src/app`, tests beside them and in `crates/core/tests`, results [below](#results-of-part-1).
- Core library and CLI (2026-12-12): `info`, `stats`, `validate` and `convert`, JSON output, and opening a file by its
  name alone. Code in `crates/core/src` and `crates/geotiffy/src`, tests in both `tests` folders, described in
  [docs/command-line.md](docs/command-line.md), results [below](#done-core-library-and-cli).
- Transparent pixels (2026-12-12): an opacity band or a mask in the file hides pixels, in the window and in `info`.
  Code in `crates/core/src/raster.rs` and `picture.rs`, tests in `crates/core/tests`.
- Proof of the stack (2026-12-12): one program, on Windows and Linux, that opens a GeoTIFF with nothing else installed.
  Code in `crates/`, tests in `crates/core/tests` and `crates/geotiffy/tests`, results
  [below](#done-proof-of-the-stack).
- Project setup and stack research (2026-12-12): this file, `CLAUDE.md`, `README.md`.

Each phase is planned with the user before it is built.

## Why this order

Read in the code on 2026-12-17. Two pieces carry the rest, and the order builds each before it is needed, so that nothing is built twice:

- **Vector data on the map.** Today a layer is a raster, a basemap or a missing file (`LayerData` in `crates/core/src/map.rs`). `zones`, `volume`,
  `edit` and `contours` read or write vector files already, but the map cannot show them. The numbered areas of a change map, the shore of a lake, streams,
  contours and surveyed points all need it.
- **Live layers:** rasters that are computed and have no file. The threads that draw (`reader.rs` in the app) open a file for each layer. "Surface minus
  surface" for the change map, and the depth of water, are such layers.

So comparing surveys is in two phases. Swipe and `compare` need neither piece, and come first. The change map comes after both.

## Next: vector layers, viewing

Planned 2026-12-17 with the user, from reading the code and GDAL's source.

**What it is:** points, lines and polygons as layers of the map: styled, labelled, clicked for what they hold, kept in projects, drawn in pictures. Files are only read.

### Design

- **Formats:** GeoJSON, Shapefile and DXF, which GDAL has already in our build. GeoPackage as decided on 2026-12-14, with the SQLite that PROJ brings; whether GDAL
  links with it has to be tried. CSV and TXT points with our own reader, since GDAL's knows no decimal commas.
- **One model in the core** (`Features`), filled from a file or from memory, so that the change map and the shore of a lake can use it later: geometry with its
  height, typed columns, coordinate system. It keeps the original coordinates beside those of the map.
- **Read whole, once,** in a job that can be stopped, with limits on corners, features, columns and text. A file beyond them is refused with the limit named, and never shown in
  part. The limits come from measuring: contours of 20,000 x 20,000 pixels make files of 242 to 372 MB, more than the 256 MB that polygons for cutting may have.
- **Drawn in the core into the same tiles as rasters,** on the threads that draw, so that window, pictures and Python show the same, and order, opacity and comparing work.
  Long lines are indexed in pieces. Vector tiles get a budget of their own, since the shared one would make rasters coarser.
- **Coordinate system of the map:** a vector layer sets it only until the first raster comes, unless the user chose it, since GeoJSON is nearly always in degrees. A file
  that names no system gets that of the map, which can be changed. The project keeps it.
- **Style:** colour, width, size and shape of points, fill with its own opacity, colour by a column or by height, labels from a column or the height.
- **CSV:** a dialog shows the first rows, and guesses separator, decimal mark and columns. Without a header, point-northing-easting and
  point-easting-northing look alike, so it picks the one whose points fall on an open raster, and the command line refuses to guess.
- **Projects** with a vector layer become version 3, which 0.1.0 refuses with a clear message. Others keep their version.
- **Command line and Python:** `info`, `view` and `picture` know vector files, and so do `open_vector` and layers of projects in Python.

### Parts

1. Measurements, reader, limits, `info` (done)
2. Drawing in one colour, coordinate system, window, projects, `picture`, `view`, Python (done, merged 2026-12-19)
3. Clicks, style, colour by column or height
4. Points from CSV
5. Labels, the same in window, pictures and Python
6. GeoPackage
7. KML, KMZ and GPX. To be chosen then, after a look at their state: Expat for GDAL's readers, with KMZ unpacked by us, or a small reader of our own in Rust
8. Polygon layers of the map in the tools

### Results of part 1

2026-12-17. Code in `crates/core/src/features.rs` and `crates/geotiffy/src/info.rs`, tests in `crates/core/tests/features.rs` and
`crates/geotiffy/tests/command_line.rs`.

- **Limits:** 1 GB for a file with those that belong to it, and 1 GB of memory for its features. Measured on Windows with contours of a noisy surface:

  | File | Corners | Time | Most memory |
  |---|---|---|---|
  | Shapefile, 1.0 GB | 38.5 million | 5.8 s | 1.3 GB |
  | DXF, 535 MB | 14.0 million | 11.1 s | 389 MB |
  | GeoJSON, 480 MB | 14.0 million | 33.0 s | 454 MB |

- So the contours of 20,000 x 20,000 pixels of smooth ground (242 to 372 MB) can be opened. GeoJSON is slow because GDAL reads it twice, the first time before it
  gives any sign of progress: until then it cannot be stopped.
- **A fault in GDAL, repaired in our build** (`repair_readers` in `crates/gdal-src/build.rs`): the blocks of a drawing can hold each other many times over, so a DXF of a few
  kilobytes kept it busy without end, with more and more memory. Now more than a million copies are an error.
- **A trap in the `gdal` crate:** a number that a feature does not have is read as 0. Our reader asks first whether it is there.
- GeoJSON can name an address on the web as its coordinate system. GDAL is built without a way to ask there, and a test makes sure of it.

### What can draw them, checked 2026-12-17 from crates.io and GitHub

Our own was chosen at the start of part 2, and its speed holds: in lines with corners close together, the cover of a pixel is best taken from its distance to the
nearest piece, and fills need only a small pass over the rows (`ink.rs`).

### Results of part 2

On the branch `vector-map`, in the worktree `../geotiffy-vector` on the Mac. Not merged.

- **Built and tested (2026-12-19):** features placed on a map and drawn into a tile (`PlacedFeatures` and `VectorStyle` in `crates/core/src/placed_features.rs`, tests beside
  it). The corners are converted to the coordinate system of the map once. A tile finds its shapes in a tree of boxes, and of a ring with more than 256 corners it reads only
  the runs of 16 that lie in it. For a fill, a run outside the tile counts as one side from its first corner to its last, which adds the same to every row. Runs smaller than
  half a pixel are drawn as one piece. What lies far outside is cut off before the numbers are shortened, so that a field of a million kilometres is as exact as a small one.
- **Measured on the Mac (Apple silicon), a tile of 256 pixels, 100 rings of 10,000 corners each:**

  | What the tile shows | As lines | As filled polygons |
  |---|---|---|
  | All of them, a million corners | 10 ms | 27 ms |
  | A tenth of the width | 1.3 ms | 8.9 ms |
  | A hundredth of the width | 0.1 ms | 5.2 ms |

  Placing them takes 5 to 8 ms. The measurement is the ignored test `time_a_million_corners`.
- PROJ gives even the poles a place in Web Mercator. Only a point that no system holds, such as a latitude of 100 degrees, is counted as missing.
- **Built and tested (2026-12-19): a vector layer in the map, in projects and in their pictures.** `LayerData::Vector` in `map.rs`, `Drawn::Vector` in `map_picture.rs`,
  `LayerContent::Vector` in `project.rs`, tests beside them and in `crates/core/tests/projects.rs`.
  - What a vector layer set as the coordinate system of the map, the first raster that has one replaces, until `Map::keep_crs` is called (for when the user chooses it).
  - A layer can carry an assumed coordinate system for a file that names none. Without it, the numbers of the file are those of the map.
  - A project with a vector layer is version 3, with the colour as `#rrggbb`, the width of lines, the size of points and how much a fill hides. Others stay 1 or 2.
  - `Project::draw` reads the vector files whole first, draws all that rasters and features cover when there is no view, and gives a single point a size to be drawn in.
- **A review by several agents (2026-12-19) found five faults in this, each traced by a second one, and they are repaired with a test each:**
  - GDAL lets a GeoJSON polygon pass whose outline does not end where it begins, and its fill ran on to the east. Outlines are closed when read (`add_ring` in `features.rs`).
  - A project could name one large vector file in a thousand layers, and each was read whole. Each file is read and placed once, and all vector layers of a picture together
    may hold 1 GB.
  - A project with a width of 150 or an opacity that is no number was written, and then could not be read. It is refused before anything is written.
  - The window set the coordinate system of the map past the mark of "a vector layer set it", so a raster could replace what the user chose. The system is now private to the
    map, with `crs()` and `set_crs()`, and `set_crs` takes the mark away, also when the user chooses the system the map has.
  - Sorting tens of millions of shapes by their place copied all their boxes twice. Now only their numbers are sorted.
- **Built and tested (2026-12-19): vector layers in the window.** `crates/geotiffy/src/app/vectors.rs`, with tests in `app/tests/vectors.rs`, each seen to fail once with
  its code broken. A vector file opens from "File, Open", by dropping, from the list of files opened last, and with `geotiffy view`. Its features are read and placed by a job
  that can be stopped, and drawn by the threads that draw rasters (`What::Vector` in `reader.rs`), smoothed when a tile is shown larger.
  - Alone, vector layers give the map its view and its tiles (2048 units along their longer side). The first raster takes the tiles over, so its pixels show as they are.
  - A raster that replaces the system a vector layer had set has every vector layer placed again, and the view, the measurement and the drawings follow. A system that the
    user chose stays.
  - The row of a layer says what the file holds, in its colour, and offers "Zoom to layer", moving, "Reload", "Rename" and "Remove". A file that cannot be read again leaves
    what was shown, with the reason. "Style", "Export", "Edit", "Analyse" and "Compare" are not offered: the look is part 3.
  - Projects keep vector layers, also one whose file is missing (`MissingLook` in `map.rs`), which "Find the file" brings back as it looked. This ends the loss that the review
    had found. Saved pictures hold them, and neither a picture, nor a tool, nor "Save as" of edits writes over their files.
  - The lines that "Contours" writes become a layer.
- **The window, seen on macOS (2026-12-19).** With a GeoJSON alone: the polygon with its hole and its see-through fill, the line and the points, sharp on a Retina
  screen, the layer's line under "Layers", WGS 84 at the bottom right, an empty log. With a project of the hills and the shapes: the shapes lie on the hills in the
  raster's system (UTM 31N), in the colour and widths of the project, and under the raster they show through its hole. `check-macos.sh` looked for a window called
  exactly "Geotiffy", and now finds that of a project too ("both - Geotiffy"); both were captured again after the third review's repairs. Not seen: zooming and the trackpad, which need a person.
- **Linux (el9 container on the Mac, 2026-12-19):** after the third review's repairs, 797 of 798 tests pass, and Python's 166. The one that fails,
  `a_desktop_without_a_file_dialog_is_not_taken_for_a_user_who_chose_nothing`, fails the same way on `main` there (the dialog answers with no files and no error), so it
  is not of this branch: to look into on its own branch. Two checkouts must not share the container's cache without touching the sources: cargo took `main`'s newer
  build of the core for the branch's.
- **Built and tested (2026-12-19): `picture`, `view` and Python.** `geotiffy picture areas.geojson map.png` draws a vector file through the drawing of a project
  (`crates/geotiffy/src/picture.rs`), and `view` opens one. In Python, `geotiffy.open_vector` says what a file holds and draws it (`crates/python/geotiffy/_vector.py`),
  `geotiffy.Layer` takes a vector file with a `geotiffy.VectorStyle` and, for a file that names no coordinate system, a `crs`, and projects are read and written with
  them. Tests in `crates/python/tests/test_vectors.py` and `crates/geotiffy/tests/command_line.rs`, each seen to fail once. The guides, README and CHANGELOG say so.
  - A look that makes no sense is now refused when a picture is drawn too, not only when a project is written or read (`VectorStyle::is_possible`).
  - Seen on the way, and left: where a layer above draws nothing, a see-through pixel of the picture gets black as its hidden colour instead of white. Nothing shows.
- **A second review (2026-12-19, 8 agents: four read the window step, four tried to refute them) confirmed these faults. All are repaired, each with a test that
  was seen to fail without the repair** (`app/tests/vectors.rs`, `app/tests/analysing.rs`, and beside `map.rs` and `placed.rs` in the core):
  - A file that names a coordinate system only when read again left the map without one, and a raster that came later left the layer at its degrees. The map now
    follows such a layer (`Map::follow`).
  - Reading a file again and placing it lost each other: a change of the map's system ended a reload without a word, and a failed reload left a layer "being placed" for
    ever. Jobs now say which of the two they are (`VectorJob`).
  - Tiles drawn for the layout of vector layers alone were taken in after a raster changed the layout, and a raster that got its place late, or has no coordinate
    system, never took the layout over. The layout is now given up in the frame a raster first has a place (`lay_tiles_anew`), with new numbers for all tiles.
  - Contours written as DXF lay wrong on a map in another system than the lines. The layer now takes the system they were written in as its assumed one.
  - A project that names no coordinate system counted as changed right after opening when a raster replaced what a vector layer below it had set.
  - "Find the file" with a file of the wrong kind, and stopping it, replaced the name that a missing layer remembered. The layer now stays as it was, with a message.
  - A map of vector layers could be zoomed in only to a millionth of all of them. Now to 20 levels of tiles below the one that shows all, a few millimetres of a country.
  - Points that differ only in their last digits gave a view of no size. One rule in the core now gives such an extent a size (`Area::with_a_size`), for the window
    and for pictures.
  - Lines were between half as wide as asked and as wide, by the zoom, and half as wide again on a screen with two pixels to a point. Widths and sizes are points in
    the window now, and a tile is drawn so that a line is as wide as asked in the middle of the sizes it is shown at: between 0.7 and 1.4 times. Saved pictures follow
    the pixels of the screen too. If the rest shows in the real window, vector layers get levels in smaller steps.
  - "No layers yet." in the panels that work on rasters reads "No raster layers yet.".
  - Tests that could not fail were replaced (tiles are counted only when something was drawn in them; a tool is refused a vector layer's file by that reason), and
    tests were added for a file that cannot be read, a stopped reading in a project, a raster without a system, and a system changed while a file is read.

| | Upkeep | Comes with |
|---|---|---|
| Our own: fills, wide lines and dots with smooth edges | Ours, small | Nothing |
| `tiny-skia` 0.12.0 (2026-02-02), BSD-3-Clause | Linebender, last change 2026-12-13, about a release a year | Few libraries. Not in the window on Windows today |
| `vello_cpu` 0.5.0 (2026-12-07), Apache-2.0 or MIT | Linebender, changes daily, a release that breaks things about every month | Version 0.4.0 is in the window already, through egui, so two versions could end up in the program |

None has an advisory on GitHub.

- **A third review (2026-12-19), of `picture`, Python and the repairs of the second.** Four reviewers, three verifiers: the fourth verifier, of the window, stopped at
  the account's usage limit, so those findings were checked by hand. Repaired, each with a test seen to fail:
  - A picture of everything has a margin for the lines and points at the edge of the vector layers (half their width and a pixel), so they are no longer cut.
    A picture of a vector file is therefore not as its extent to the pixel: 300 x 203 where it was 300 x 200.
  - A vector file that holds nothing with a place is named in the error, as is one that the map's system can show nothing of.
  - `Area::with_a_size` took sides of metres for no size (a millionth of the coordinates): now only below a billionth.
  - Corners farther than 1e15 from the middle have no place: one such corner made the extent endless, which the window's tiles cannot sort.
  - A file is known as a vector file by its name everywhere: `open_vector` and a project's `vector` entry refuse another name, so what opens can be drawn.
  - `Vector.path`, and the path of every `Features`, is whole, as that of a raster: a script that changes folder draws the same file.
  - A `VectorStyle` comes back equal from a project: its colour is kept in small letters, and its numbers come back as the file writes them.
  - A project's memory limit counts each further placement of a file (another assumed system), and a file that names its system is placed once.
  - In the window: a system chosen while a project without one opens is a change; when the last raster goes and vector layers stay, the tiles follow them.
  - Left as it is: the window remembers for the whole session in which system it wrote a drawing of contours, also after the layer is removed, since opening that
    file again by hand then lands on its raster. Not tested: the memory of placements, which needs files of hundreds of megabytes.

### Decided by the user, 2026-12-17

- **KML, KMZ and GPX** come in this phase.
- **A table of all features** comes with editing. Until then clicks and labels show what a feature holds.
- **The tools take polygon layers of the map** too, beside the polygons of a file: "Export", "Edit", and "Zones" and "Volume" in the panel "Analyse". The whole layer
  is used, since features can be selected only with editing.

### What can go wrong (each gets a test)

| What | What happens |
|---|---|
| A damaged or huge file, also a huge `.dbf` beside a small `.shp` | A message that names the limit, no crash |
| A small DXF that repeats a block millions of times | It ends. To be tried before DXF is allowed |
| A GeoJSON that names an address on the web as its coordinate system | Nothing is fetched |
| A single point, or an exactly level line | It is drawn, and "Zoom to" works |
| Points and lines across the edges of tiles | No seams |
| A feature that the map's coordinate system cannot show | The others are drawn, and the layer says how many are missing |
| A project whose vector file is gone | It keeps its place and style, as rasters do |
| Saving a project, or a picture, with a vector layer | The layer is in it. Three places in the window would leave it out without a warning from the compiler |
| Opening a GeoPackage | Its folder and checksum are as before |
| `zones` and `volume`, which read polygons today | They give the same results and accept the same files |

## Planned: Python SDK, concurrent and async

Planned 2026-12-18 with the user. Not begun. The aim: the Python package gets the full speed of the engine, with threads that never wait for each
other's work and an API for asyncio.

### What the code does today

- Long work already lets other Python threads run: `Open::with` in `crates/python/src/lib.rs` uses `py.detach`, and so do `join`, `calculate`,
  `finish` and drawing projects.
- **One raster is one GDAL handle behind a `Mutex`.** Threads that share a `Raster` take turns (`docs/python.md`, "Threads, processes and other
  libraries"). This is what makes them wait.
- **Reading copies twice and crosses into Rust once per block.** `Raster.read` in `_raster.py` calls `read_data` or `read_stored` for each band and
  block of rows. `raster.rs` copies the pixels into a new `bytearray`, and `np.frombuffer` copies them into the result.
- **Writing copies twice too:** `_writing.py` passes `step.tobytes()`, which `PyBackedBytes` receives.
- `job::run` (`crates/python/src/job.rs`) takes the GIL at every step of progress, even with no callback, to check for Ctrl+C.
- Work stops only when the callback raises, or on Ctrl+C. There is no asyncio API.

A GDAL handle is not safe to use from several threads at once, so there is no strict lock-free version. The goal is that **no thread waits for
another's work**: locks stay only for the moment a handle is taken or given back.

### Decided by the user, 2026-12-18

- **Async comes as a module `geotiffy.aio`**, with the same names, all awaitable. The API without async stays as it is.
- **Free-threaded Python:** the module is marked safe without the GIL and tested on a free-threaded Python now. The package for it waits until
  PyO3 and maturin can build abi3t. CPython 3.15 has it ([PEP 803](https://peps.python.org/pep-0803/)); PyO3's support was not confirmed on
  2026-12-18 (web search). No extra packages until then.
- **Our own pool of read handles** for each raster, not GDAL's thread-safe dataset, so that edited views and the rules for forked processes
  stay in one place.

### Parts

1. **Measure first.** A script `crates/python/bench/concurrency.py`, not a test, on a synthetic file of about 8000 x 8000 float32 in tiles:
   - reading it whole with 1, 2, 4 and 8 threads, on one shared `Raster` and on one `Raster` for each thread;
   - `stats` of 4 rasters at once;
   - writing the same size.

   It reports the time and the peak memory. The numbers go here, and every later part is judged against them.
2. **Handles for each thread.**
   - A raster keeps its main handle for work that changes state, and a pool of read handles behind a `Mutex<Vec<_>>` that is held only to
     take or give back one. A read takes an idle handle, or opens a new one with `Source::open`, and never waits. At most about one idle handle
     per CPU is kept.
   - It covers `read_data`, `read_stored`, `at`, `stats`, `histogram`, `count_values`, `profile` and the other measurements that only read.
     Editing and `NewRaster` keep one handle, since their order matters. What `Opened` remembers (`placed`) stays with the main handle.
   - Pooled handles carry the id of the process that opened them, and a forked process refuses them and forgets them, as `Open::drop` does.
   - A progress callback that reads its own raster now gets a pooled handle.
3. **No extra copies, fewer crossings.**
   - `read_data` and `read_stored` write into the numpy array that `_raster.py` makes: a writable buffer, checked for size and layout, with all
     bands and blocks in one call while other threads run. If the core cannot read into a given slice, it gets that ("One engine").
   - `NewRaster.write` takes the array's buffer instead of `tobytes()`.
   - `job::run` takes the GIL at most about every 50 ms.
   - The `limit` of `read` and the checks of sizes stay.
4. **Stopping work from outside.** A token `geotiffy._engine.Cancel`, checked in `job::run` without the GIL. Every function that takes
   `progress` takes `cancel` too. A stopped call raises `geotiffy.Cancelled`, a kind of `geotiffy.Error`, and leaves no file behind
   (`new_file.rs`).
5. **`geotiffy.aio`**, written in Python with no new dependency (pyo3-async-runtimes would bring tokio for work that waits in GDAL anyway).
   - Each call runs the engine in a thread of a `ThreadPoolExecutor` the size of the CPU count, which scripts can replace.
   - Progress reaches the script on the event loop through `call_soon_threadsafe`.
   - A cancelled task stops the engine through the token, and waits for it to stop before it raises `CancelledError`.
   - `async with geotiffy.aio.open(...)` closes the raster in a thread.
6. **Ready for free-threaded Python.**
   - `#[pymodule(gil_used = false)]`, after checking that every `#[pyclass]` is `Sync`.
   - A test run on a free-threaded CPython (`uv python install 3.14t`), here only, without abi3.
   - Check PyO3 for abi3t again. The package for it is a change of its own, and needs the user's yes for the release workflow.

### Files

- `crates/python/src`: `lib.rs`, `raster.rs`, `measuring.rs`, `writing.rs`, `job.rs`.
- `crates/python/geotiffy`: `_raster.py`, `_writing.py`, `__init__.py`, `_engine.pyi`, and a new `aio.py`.
- Perhaps `crates/core/src/raster.rs`, to read into a slice.
- `docs/python.md`, with a new section on asyncio and stopping, `CHANGELOG.md`, and `README.md` if it speaks of threads.

### Tests

- 8 threads reading one shared `Raster` get what one thread gets, at the same time (seen in timestamps, not in the total time).
- A progress callback that reads its own raster works.
- A stopped `calculate` leaves no file and raises `Cancelled`.
- A cancelled asyncio task stops `convert`.
- `aio` gives what the API without async gives.
- A buffer of the wrong size or layout is refused, without a crash.
- A forked process refuses pooled handles (`test_forked.py`).

Each new test is seen to fail once. Then: the whole suite, ruff, mypy, nextest, clippy, and the Python tests in the el9 container. Last, the
script of part 1 again, with the numbers before and after here. A part that brings no gain is dropped.

## Done: compare two layers

Planned 2026-12-17, and begun the same day with the user's go-ahead. Both parts are built.

### Part 1: swipe and flicker in the window

- **Start:** "Compare with" in the "..." menu of a layer in the panel "Layers", which lists the other rasters.
- **The map:** a line to drag, with the name of each layer on its side. The left side shows the map without the right layer, and the right side without the
  left one. All other layers and basemaps stay as they are.
- **A small bar above the map:** upright or level line, swap sides, "Same colours", close. Escape closes it too.
- **Flicker:** each press of the space bar shows one layer whole, and then the other. Nothing flashes by itself or while the key is held down, since fast
  flashing can harm people.
- **"Same colours":** both sides in the style of the left layer, with one range that covers both, so that a difference in colour is one in value. Only for
  layers that show one band, and only while comparing: the layers keep their styles.
- **A click** shows the values of both layers, as now, and their difference when both show one band.
- **"Save picture"** writes the map with its line, since it writes what the map shows.
- **Not kept in projects:** it would need a new version of the format, which 0.1.0 could not open.
- **Code:** `comparing.rs` in the app, a part of the window for each layer in `Tiles::draw` (`tiles.rs`), and `Drawn::Part` in `map_picture.rs` of the core.
  Tests in `crates/geotiffy/src/app/tests/comparing.rs`, beside the code and in `crates/core/tests/map_tools.rs`.

Results: every test was seen failing once. Seen in the real window on Windows with `compare.ps1` of the `check-window` skill, which found two flaws since mended: the
range had 12 digits, and a difference of 120 between heights stored in 32 bits read 119.999998.

### Part 2: `compare`

- **`geotiffy compare old.tif new.tif --tolerance 0.02`** says in a sentence whether the files are the same, and then: size, place, coordinate system, bands
  and value for no data, the share of pixels that differ, the mean and the largest difference with its place, the root mean square, and pixels that only
  one of them has.
- **Same** means the same grid, coordinate system and bands, and all values within the tolerance, which is 0 unless given. Metadata and compression do not count.
- **Files on other grids** are different, and still get their numbers where they overlap, brought onto one grid as `calculate` does.
- **Exit code 3** when they differ, so that a script can tell that from a failure (1).
- **Also** with `--json`, in Python (`old.compare(new)`), and in the window as "Compare" in the panel "Analyse".
- **Code:** one pass in blocks over `sheets.rs`, which already brings files onto one grid.

Code as built: `crates/core/src/comparing.rs`, `crates/geotiffy/src/compare.rs`, "Compare" in `analysing.rs` and `summing.rs` of the app, and `compare` in
`crates/python`. Tests in `crates/core/tests/comparing.rs`, `crates/geotiffy/tests/command_line.rs`, `crates/geotiffy/src/app/tests/comparing.rs` and
`crates/python/tests/test_measuring.py`.

### What the review of both parts found

Three reviewers, and three more that checked their findings. All repaired, each with a test unless it says otherwise:

- **Turned files** whose positions differed only by rounding were resampled, and files that differ were called the same. Now the same place means that no
  corner lies more than a hundredth of a pixel away.
- **Rounding** was forgiven far beyond the tolerance for large numbers. Now by at most a tenth of the tolerance.
- **Many bands with long rows** took any amount of memory. Now a few bands are compared at a time.
- **Text that read the same** for both files did not say what differs ("turned or mirrored", "with other parameters").
- **The line swallowed** clicks, the wheel and the coordinates beneath it. Now only its grip does, and while something is drawn on the map, only the grip moves the line.
- **Smaller ones in the window:** "New" left an empty bar, Escape did nothing while the brush was chosen, a level line could hide beneath the tools, the
  legends did not follow "Same colours", the line in a picture was thin on screens with a high resolution, and the panel did not say which file was subtracted.
- **A second review, of these repairs,** found three more: bands with an offset differed when their values lay exactly the tolerance apart, the map moved when the
  space bar took the line away in mid-drag, and a level line could still lie beneath the tools on a small map.
- **Only written down:** whole numbers of 2^53 or more cannot be told apart, so those right beside such a value for no data can count as no data. An infinity
  counts as no data.

### What can go wrong (each gets a test)

| What | What happens |
|---|---|
| One of the two layers is closed, hidden or replaced while comparing | Comparing ends, and the map is whole again |
| The line is dragged to the edge, or the window gets smaller | The line stays where it can be reached |
| Dragging the line near a tool that draws, or the brush | The line wins only on its grip |
| Layers in other coordinate systems, or half see-through | Both sides are clipped at the same place on the screen, and no tile is drawn twice |
| Space is pressed in a text field | It types a space |
| Files that do not overlap | `compare` says so, and gives no numbers |
| Missing values, also NaN, in one file or in both | Missing in both is the same. Missing in one is counted by itself |

## Stack: Rust or Go

**Decided by the user, 2026-12-12: Rust**, with GDAL and PROJ compiled into the program and egui for the app. The
proof of the stack passed on both systems the same day.

### Why

The deciding requirement is one file that reads real GeoTIFFs correctly. That needs either GDAL linked into the
program, or a native library good enough to replace it.

| What decides it | Rust | Go |
|---|---|---|
| GDAL inside the binary | Supported: the `gdal` crate's `bundled` feature compiles GDAL and PROJ statically, and its CI config builds and tests that on Windows, Linux and macOS | Not provided: `godal` needs GDAL and its headers installed. We would own the static build, through cgo |
| GeoTIFF without GDAL | Several readers and writers, all young or narrow | One small reader (`gden173/geotiff`, 19 stars). `google/tiff` is archived, `chai2010/tiff` was last changed in 2021, and `cogger` depends on GDAL |
| Coordinate systems without PROJ | `proj4rs`: active, 2D only, PROJ.4-era datum handling | `wroge/crs`: active, no dependencies, 6 stars; it replaces the archived `wroge/wgs84` |
| Desktop app | egui 0.38: draws through wgpu, has a test harness (`egui_kittest`) | Fyne 2.8 is healthy, but needs a C compiler, so Go's easy cross-compiling is lost |
| SDK for other languages | C ABI or Python (PyO3 0.30) from the same library | Possible, but the library carries the Go runtime (from general knowledge, not checked) |

Go's real advantages are faster builds and a simpler language. Both shrink once cgo is needed, which GDAL and Fyne
each require.

### Evidence

Checked 2026-12-12 on the GitHub API, crates.io, the Go module proxy and each project's source.

| Project | Version, date | Licence | Commits in 12 months | Notes |
|---|---|---|---|---|
| `georust/gdal` | 0.19.0, 2025-12-23 | MIT | 59 | Several maintainers. The release bundles GDAL 3.12.1 and PROJ 9.6.2; see the risks below |
| `georust/proj` | 0.32.0, 2026-11-12 | MIT or Apache-2.0 | 29 | `proj-sys` builds PROJ from source |
| GDAL | 3.13.4, 2026-12-11 | MIT-style, mixed | 3278 | |
| `egui` | 0.38.0, 2026-12-01 | MIT or Apache-2.0 | 610 | One dominant author; its README warns that new releases break the API |
| `geotiff-rust` | 0.11.1, 2026-11-11 | MIT or Apache-2.0 | 339 | Pure Rust, reads and writes COG. First release 2026-03, effectively one author, 20 stars |
| `tiff` (image-rs) | 0.11.3, 2026-02-10 | MIT | 232 | Low-level TIFF: no GeoTIFF layer, no ZSTD or JPEG encoding |
| `godal` | 0.0.19, 2026-11-24 | Apache-2.0 | 7 | Effectively one author |
| Fyne | 2.8.4, 2026-12-01 | BSD-3-Clause | 1581 | Several maintainers |
| Gio | 0.10.3, 2026-09-28 | Unlicense or MIT | 130 | Pre-1.0 |

GitHub's advisory database lists nothing for `egui`, `eframe`, `gdal`, `wgpu`, `tiff`, `proj4rs` or Fyne themselves. That
says nothing about what they bundle: the SQLite inside PROJ has one (see the risks below), and flaws in GDAL's own C++
code were not searched.

Data files: PROJ (since 9.6) and GDAL (since 3.11) document that a static build embeds their resource files, such as
`proj.db`, by default, and neither crate's build script turns that off. Read in the source, not yet run.

Other app toolkits looked at: iced 0.14.0 has had no release since 2025-12-07; Slint 1.19.1 is healthy, but its
licence is GPL, royalty-free with conditions, or commercial; Tauri and Wails draw in a web view, which is not a native
UI.

### Alternatives to bundling GDAL

- **Pure Rust (`geotiff-rust` and `proj4rs`):** smaller, faster to build, no C++. The codec is under a year old with
  one author, and `proj4rs` does not cover the full feature set of PROJ. This was the fallback if the proof had failed.
- **Our own codec:** full control and no outside debt, but the cost is in the long tail of real files (compressions,
  predictors, odd CRS keys), which GDAL already handles. Not recommended now. Keeping the engine behind the core
  library's own types leaves this open.

### Risks the proof had to settle

- **Following security fixes.** The `gdal` crate's own bundled build lags behind GDAL and is held to a SQLite with
  RUSTSEC-2026-0459. Settled by building GDAL ourselves (see the proof of the stack). Someone still has to watch GDAL's releases.
- Building needs more than Rust: a C++ compiler, CMake, and the `sqlite3` command, which upstream's CI installs to
  build PROJ.
- Build time and program size with GDAL inside are unknown: measure them.
- On Windows one program is either a console or a windowed one. Starting the app must not flash a console, and the CLI
  must still print and return exit codes.
- On Linux the app still needs the system's graphics libraries and a recent enough glibc, so "one file" has a minimum
  distribution version to choose.
- Upstream's CI config does not cover 64-bit ARM Linux, so treat it as untested.
- GEOS is LGPL, and linking it statically affects the program's licence. Leave it out unless a feature needs it.

## Done: packaging and first release

Planned with the user on 2026-12-16.

### What there is now

Everything planned before the first release is built, but there is nothing to download yet. The user asked (2026-12-16) that each release
comes with a portable tarball for Linux and macOS, a portable zip for Windows, and an MSI installer for Windows that sets up
shortcuts and file associations. The Python package goes to PyPI in the same phase, as decided earlier.

Found while planning:
- The program has no icon of its own, no "About", and no version details in its Windows file.
- A program built on this computer names the folder `C:\Users\<user>` 1,594 times. Releases must not.
- `NOTICES.md` covers only the correction grids. GDAL, PROJ, the Rust libraries and the fonts need theirs too.
- The names `geotiffy` on PyPI and crates.io are free today.

### Decided by the user, 2026-12-16

- **macOS comes after the first release** (changed by the user on 2026-12-16; at first it was to be in it). The user checks the repository out
  on a Mac then, for a session of its own. Until then nothing is developed for macOS alone.
- **Signing:** the first release is unsigned, and the README explains Windows' warning. Afterwards the user applies to the SignPath
  Foundation (free for open source, but only for projects that have been released).
- **MSI tool:** WiX Toolset 7. The user accepts its terms (EULA `wix7`). The fee applies only to users who earn money with WiX and have a
  yearly revenue of US$10,000 or more.
- **Portable settings:** in the user profile as now, or in a folder `geotiffy-settings` beside the program if there is one.

### What a release holds

| File | Holds |
|---|---|
| `geotiffy-0.1.0-windows-x64.msi` | The installer |
| `geotiffy-0.1.0-windows-x64.zip` | Program, licences, notices |
| `geotiffy-0.1.0-linux-x64.tar.gz` | The same, plus menu entry, icon and file type for Linux desktops |
| `SHA256SUMS` | Checksums of all of them |

PyPI gets one wheel each for Windows and Linux.

### Choices made in the plan

- **Version 0.1.0,** so that the commands' JSON and the Python interface may still change after the first outside use.
- **GitHub Actions builds releases,** free for public repositories. Its machines are empty before each build, so nobody's user name is in a
  file. The workflow starts only with a version tag or by hand, never on an ordinary push.
- **The user publishes.** The workflow makes a draft release. Pressing "Publish" there puts the files online and starts the upload to PyPI. A version
  on PyPI can never be replaced, so nothing goes there earlier.

### The installer

- **Only for me** (first choice, no administrator prompt) **or for everyone,** chosen in the installer.
- **Shortcuts:** Start menu always, desktop if ticked. `geotiffy` also works in a terminal (`PATH`), unless unticked.
- **File types:** `.geotiffy` projects get the icon and open with a double-click. For `.tif` and `.tiff`, Geotiffy appears under "Open
  with" and in Windows' "Default apps". Windows lets only the user make it the default, so the README shows how.
- **A new version replaces the old one.** Uninstalling removes the program, shortcuts and associations, and leaves settings and projects.

### Parts

**How it went (2026-12-16):** parts 1 to 3 are done and merged (results of [part 1](#results-of-packaging-part-1),
[part 2](#results-of-packaging-part-2) and [part 3](#results-of-packaging-part-3)). Of part 4, the [review](#results-of-the-release-part-41-the-review) is done and
merged. The documents and a trial run are done on the branch `release/0.1.0`
([results](#results-of-the-release-part-42-and-43)). The user tried the
installer, the zip and a file of 40,000 x 40,000 pixels, and all worked. With an image from NASA squares stayed on the map: corrected
([what it was](#squares-that-stayed-on-the-map)), and a new trial run is green. On the user's yes `release/0.1.0` was merged and the tag `v0.1.0` pushed. Its build
(run 49938219783) is green, and the draft release is complete: checksums and proofs of origin were checked. The user published it.

Checked after that, from the public pages: checksums and proofs of origin of all five files, and that PyPI has the same two packages. The
programs of the zip (Windows) and the tarball (clean Ubuntu 24.04) start, and `pip install geotiffy` reads a file on both. The installer was not installed
again: its file is the one that the build tested on a throwaway machine. `main` has had changes since the tag: they are under "Unreleased" in
[CHANGELOG.md](CHANGELOG.md) where users notice them.

Each part is a branch, merged when tested, with `README.md` and `upcoming-changes.md` kept current.

#### 1. What the program carries

- **Icon:** three proposals, **the user chooses one**. SVG in `assets/`, with `.ico` and `.png` made from it. Used by the window
  (`crates/geotiffy/src/app/mod.rs`), the Windows file, and the Linux desktop.
- **Version details and icon in the Windows file:** `crates/geotiffy/build.rs`, with `winresource` 0.1.34 (2026-10-12, MIT).
- **Notices:** `cargo-about` 0.9.3 (2026-10-26, MIT or Apache-2.0) collects those of the Rust libraries. Those of GDAL, PROJ and the C
  libraries inside them, the fonts, the colour ramps, the EPSG data and the Independent JPEG Group's sentence are listed by hand, checked
  against what `crates/gdal-src/build.rs` builds. A check fails when a library is missing.
- **"About Geotiffy"** in the menu "File" (version, GDAL and PROJ, licences), and a command `geotiffy licences`: the program
  file alone must carry its notices too. The wheel gets the same text.
- **Settings beside the program:** `settings.rs` in the app and `usual_cache` in `crates/core/src/web.rs` use one shared rule.
  `GEOTIFFY_SETTINGS` still wins.

#### 2. Packages for Windows and Linux

- **`cargo xtask package`** makes zip, tarball and checksums, so that the logic lives in the repo and not in the workflow. It refuses a
  program that holds a user's folder name, needs a library that Windows or Linux does not bring, or needs a glibc newer than 2.34.
- **Linux tarball:** one folder with `bin/` and `share/`, so it runs where it is unpacked, or is unpacked into `~/.local` to get the
  menu entry and file types.
- **MSI:** `installer/geotiffy.wxs`, with WiX's own pages (its source has a page for the scope and the scope `perUserOrMachine`).
- WiX needs the .NET SDK, which the development computer does not have. A portable copy goes into the ignored folder `ignored/`, with nothing installed.

#### 3. The workflow

- **`.github/workflows/release.yml`:** builds, tests and packages on Windows and on Linux in the container of `docker/build-el9`.
  Actions are pinned by commit, and each job gets only the permissions it needs. Downloads get GitHub's proof of origin
  (attestation).
- **Trial runs by hand** until all of it is green. Claude starts them, and they publish nothing.
- **The installer is tested there,** on a throwaway machine: install, check shortcuts and associations, upgrade, uninstall, both scopes.

#### 4. The release

1. Review of all code since the start for bugs, breakdowns in the interface and leaked secrets (skill `package-release`).
   Also of personal data in the files and in the whole history.
2. `CHANGELOG.md`, a section "Install" in the README (Windows' warning, checking a download), version and date.
3. A full trial run of the release. **The user** tries the MSI and the zip on Windows, with a short list.
4. PyPI: done by the user, 2026-12-16. Geotiffy is a "pending publisher" on PyPI and on TestPyPI. So the upload can be rehearsed on
   TestPyPI first, with a trial version. `pypi.yml` cannot do that yet.
5. After the user's yes the tag is pushed. **The user** looks at the draft and publishes it. Then every download is checked, and `pip install geotiffy`.
6. **The user** applies to SignPath. Signing becomes a small phase of its own once they accept.

### What can go wrong (each is tested)

| What | What happens |
|---|---|
| An upgrade while the window is open with unsaved edits | The installer asks to close it, and the window asks about the edits as always. Nothing is lost |
| Installed for me, and then for everyone | Two copies could remain, since Windows keeps the two apart. The installer says so or refuses |
| An install is cancelled or fails halfway | Windows puts everything back, also the old version |
| An older version is installed over a newer one | Refused with a message |
| Folders with spaces or other alphabets | Double-click and shortcuts work |
| The portable folder cannot be written | The window says that settings are not kept, and works |
| One of the two builds fails | No draft release, so never one with files missing |
| The tag does not match the version in `Cargo.toml` | The workflow stops before it builds |
| Upload to PyPI fails halfway | It can be started again, and skips what is there |

### Verification

- All tests on Windows and Linux, Python's too, and `clippy`, `fmt`, `cargo deny`. Each new test is seen failing once.
- Each package is unpacked or installed on a clean machine, and then `--version`, `info`, `convert` and `picture` run from it.
- The wheel in an empty Python environment on each system, beside rasterio.
- The real window with the `check-window` skill on Windows and in WSL: icon, "About", a double-click on a project.
- An upgrade from a trial version 0.0.9 to 0.1.0, with settings and a project written by the older one.

### Not in this phase

macOS, ARM versions of Windows and Linux, deb, rpm, Flatpak, winget, Homebrew, automatic updates, and crates.io (our GDAL build
replaces a published package, so the engine cannot go there as it is).

### Results of the release, part 4.1: the review

2026-12-16. Five reviewers, each with a part of the code, and Claude for the packaging and the workflows. Each finding is checked in the code
and gets a test that fails without its correction. Open ones are marked `[ ]`. All are corrected but D12, which comes with the release's
documents. Afterwards 700 tests pass on Windows, 696 on Linux, 149 and 154 of the Python package, and the real window was looked at on
Windows, with edits, every button and the installer's question to close.

**Secrets and personal data:** all 216 commits, 1,472 versions of files and all pictures looked through. No keys, tokens, logins, addresses of
people, names in folders or metadata. Coordinates are those of cities, and of the public Aukerman pieces.

**Edits and projects (window)**

- [x] E1. Painting while overviews are built makes edits that can never be saved, and the map then shows the file without them
  (`app/editing.rs`, `app/editing/window.rs`): refuse a change while `why_not_to_edit` says so, and put the brush away.
- [x] E2. "Save as" is refused when another program touched the file or only wrote `.aux.xml` beside it, though the message recommends it
  (`core/src/saving.rs`, `edit.rs`): compare only what pixels are read from, and don't recommend it when the raster itself changed.
- [x] E3. After "open project" is given up or its save fails, no file can be opened until a restart (`next_project` stays, `app/mod.rs`).
- [x] E4. Changing the map's system while a layer is built, opened, reloaded or edited puts that layer in the wrong place (`Opened.position` is
  in the old system, `app/mod.rs`). `new_map` has to clear `moving` too.
- [x] E5. Logging off or shutting down Windows loses unsaved edits without a question (`WM_QUERYENDSESSION`, `app/helper_window.rs`).
- [x] E6. The keyboard focus jumps to the next field when an edit ends, so that typing goes on in the wrong field (`making/form.rs`: ids of its own).
- [x] E7. "Save, then close" stays pending when something changed meanwhile, and closes the window much later (`app/editing/window.rs`).
- [x] E8. Changes made while the layers of a project are still opening are never asked about (`app/projects.rs`).
- [x] E9. Closing does not wait for a project that is being written (`close()` in `app/mod.rs`).
- [x] E10. A project whose saving ends after the map was replaced gives its name to the new map (`app/projects.rs`).
- [x] E11. Many messages cover the map and can only be closed one by one (`app/canvas.rs`): scroll, and "Close all".

**Map, styles and analysis (window)**

- [x] M1. Counts and zones take the names of classes from another band's style (`app/summing.rs`, `value_names`).
- [x] M2. When overviews are done or a layer is reloaded, running counts stop and clicked values vanish without a word (`refresh` in `app/mod.rs`).
- [x] M3. The legend and "Style" show stored numbers where everything else shows what they stand for (scale and offset; `app/legend.rs`, `styling.rs`).
- [x] M4. Escape and Enter in a text field also act on what is drawn on the map (`app/measuring.rs`, `canvas.rs`).
- [x] M5. After a change of system, "Results" shows the clicked place in the old coordinates (`app/identify.rs`).
- [x] M6. The window repaints without pause while a drawing tool waits (`app/canvas.rs`).
- [x] M7. Results of sums cannot be closed, and stay when their outline is replaced (`app/summing.rs`).
- [x] M8. Limits of classes are rounded by the whole spread: "0 to 0" in the legend, and typed limits are dropped (`app/legend.rs`, `styling.rs`).
- [x] M9. A wrongly typed range stays in its fields after another rule or band is chosen (`app/styling.rs`).
- [x] M10. The fourth panel at one side can lie below the window's edge (`app/panels.rs`). To be confirmed.
- [x] M11. Drawing an area for "Export" or "Analyse" leaves "Measure" switched on (`app/mod.rs`).

**Files and safety (engine)**

- [x] S1. A prepared raster could name any other file as its overviews: GDAL overwrote that file when the first was edited, and opening the first
  opened it, also on another computer. Taken out of our build of GDAL (`refuse_named_files` in `gdal-src/build.rs`), with two tests.
- [x] S2. Files beside a raster (`.ovr`, `.msk`) could be VRT files, which name others. Only GeoTIFF files count now (the same change).
- [x] S3. Saving a project connects to computers that the user has just refused (`new_file.rs` resolves the paths of left out layers).
- [x] S4. Saving through a link loses what lies beside the real file: mask, position, overviews (`saving.rs`, `new_file.rs`).
- [x] S5. A source that belongs to the result by its name (`a.tif.msk` to `a.tif`) is deleted on Linux (`new_file.rs`).
- [x] S6. A login in the address of a basemap (`https://user:password@`) gets into the project (`basemap.rs`).
- [x] S7. A file whose bands have different values for no data cannot be edited, and the message does not say why.
- [x] S8. A read-only `.ovr` gives a message that nobody understands.

**Calculations (engine)**

- [x] C1. `stats --values` merges whole numbers beyond 2^53 and names numbers that are not in the file (`statistics.rs`, `counting.rs`).
- [x] C2. A unit of heights that is not known counts as metres without a word (`relief.rs`, `metres`).
- [x] C3. `reclassify` puts a 32 bit value on a limit in the wrong row (`reclassify.rs`).
- [x] C4. `reclassify` misses single values in bands with a scale, such as 0.3 stored as 3.
- [x] C5. `volume --against` ignores different units when there is no coordinate system (`volumes.rs`).
- [x] C6. `profile` leaves out pixels that are not square (`profile.rs`: the step is the mean of both sides).
- [x] C7. `area_without_data` is wrong for self-crossing polygons, and for long sides in degrees, that reach beyond the raster (`within.rs`).
- [x] C8. A tiny file with one very wide row takes all memory and aborts the program (`compute.rs`, `contours.rs`, `patches.rs`).
- [x] C9. Slope is wrong in systems whose axes are not at right angles on the ground, such as sinusoidal far from its middle (`relief.rs`).
- [x] C10. `calculate --fit stretch` does not stretch when one result is infinite (`compute.rs`).
- [x] C11. `contours` to DXF without any line gives an error of GDAL (`lines.rs`).
- [x] C12. `contours` of a raster one pixel wide gives a misleading message (`contours.rs`).
- [x] C13. The text about `sieve` promises more than GDAL does (`docs/command-line.md`).
- [x] C14. With a negative scale, a value on the limit of a class falls in the next one when classes become a table (`reclassify.rs`, `rows_of`).

**Command line, Python and documents**

- [x] D1. `edit --only-gaps` without `--fill` is ignored, so `--everywhere --value 1 --only-gaps --in-place` overwrites every pixel (`edit.rs`).
- [x] D2. `merge` and `stack` change real values that equal the other file's value for no data: class 0 becomes 1, without a word (`convert.rs`).
- [x] D3. Python: `write(..., like=...)` makes results without data that equal the other file's value for no data, also in the README's own
  example (`_writing.py`).
- [x] D4. `contours --overwrite` can replace the file of its own `--polygons` (`contours.rs`).
- [x] D5. Other options are ignored without a word when what they belong to is missing: `--area-crs`, `--distance`, `--zones-band`, `--name`,
  `--against-band`, `--outline-crs`, `--replace-nodata` with `none`; in Python `zones_band` and `against_band`.
- [x] D6. Ctrl+C in `contours` can take minutes: progress is looked at only between large blocks, and not while lines are finished (`contours.rs`).
- [x] D7. `picture` and `Project.save` write into files with any ending, so a picture can replace a raster (`map_picture.rs`, `project.rs`).
- [x] D8. `edit` to a new file does not say that detail or the cloud-optimized layout is lost, as `--in-place` does. Nor does `save_as` in Python.
- [x] D9. When nobody reads stderr any more, the program ends with code 101 although the file is complete (`eprintln!`).
- [x] D10. `edit --value 255,0,0` says "set to 255, 0" (`edit.rs`; the window has the same, `editing/work.rs`).
- [x] D11. The formula with a quoted file name in the guide fails in Windows PowerShell 5.1 (`docs/command-line.md`).
- [x] D12. The documents have to say, with the release: where to get it, glibc 2.34 or newer on Linux, no macOS yet, no source package.
- [x] D13. Python: `crs=numpy.int64(4326)` raises `TypeError` (`_crs.py`).

**Packaging**

- [x] P1. `pypi.yml` reads the proof of origin without asking for the permission `attestations: read`.

### Results of the release, part 4.2 and 4.3

2026-12-16, on the branch `release/0.1.0`, which is merged right before the tag, since its README links to the release.

- **Documents:** `CHANGELOG.md`, whose section is also the text of the draft release, "Install" in the README, and a page for PyPI
  (`crates/python/README.md`). The workflow stops a tag that the changelog says nothing of.
- **Rehearsal of the upload:** `pypi.yml`, started by hand with the number of a trial run, uploads its packages to TestPyPI. Done on 2026-12-16 with the trial run's
  packages (run 49919860489). TestPyPI knows the environment `testpypi`, and PyPI knows `pypi` (the user's entry there was compared, and matches). It
  can be 0.1.0, since TestPyPI and PyPI count versions apart.
- **Trial run** 49909620296 is green, with the installer tested on GitHub's machine. Its files were then tried here: the tarball as the README
  says on clean Ubuntu 24.04 and Debian 12, the zip in a folder with a space and an accent, and both Python packages with Python 3.11. The
  files are in `ignored/trial` on the development computer.
- **The installer, tried by the user** on Windows, 2026-12-16: installed only for them without an administrator, "Open with" and a double-click on
  a `.tif`, the question about unsaved edits, uninstalled, and installed again. All of it worked.

### Shorter test runs

2026-12-16, on the branches `faster-tests` and `steadier-tests`, asked for by the user before the next changes. Measured on the development computer after a
change to the engine, with 706 tests:

| Step | Before | After |
|---|---|---|
| Build all tests, up to their start | 68 s | about 35 s |
| Run them | 31 s | 25 s |

- **One program for the engine's tests:** they were 24 programs of 52 MB, each with all of GDAL in it. Each was linked again, and Windows' virus scanner
  read each before its first start (6 s each, 38 s in all). Now it is `engine`: `crates/core/tests/main.rs` names the files, and a test fails
  when one is left out.
- **The virus scanner** leaves out the folder `target` of the development computer, set by the user: the first start takes 1 s instead of 5 s. The
  tests' files in the usual temporary folder are still scanned. Moving them would save 1.6 s, not worth a setting.
- **Few tests took most of the processor time:** small patches in rows that are too long were refused only after the whole file had been written (42 s of
  processor time, and a fault in the program too: corrected in `task.rs`), tests of damaged files ran in 20 threads that waited for each other (now 6), and one
  looked up each pixel in a list (14 s, now under 1 s). None checks less than before.
- **A test that crashed now and then** (`removing_or_reloading_a_layer_asks_before_edits_are_lost`, in 6% of its runs): it ended while a job that
  the window had given up still used GDAL. It could have stopped a release build. Tests now close the window and wait for such jobs: 1,500 runs without a
  crash. The program itself ends in another way (`_exit` in `app::run`): 40 times closed at different moments, always cleanly.
- **What is left** is spread over many tests. Starting 706 processes takes about 3 s of the 25.

### Squares that stayed on the map

2026-12-16, on the branch `fix-blotches`. The user opened NASA's Blue Marble (21,600 x 21,600 pixels, stored in single rows) and saw squares
of one colour at some zoom levels that never became sharp. These are the samples that stand in until a file has overviews. They were also used where
no overviews would ever replace them, in four cases:

- **Tiles drawn together:** those next to each other are drawn at once when a file is stored in rows. Without a conversion to another
  coordinate system, an area as high as it is wide was read for them, which seemed too much to read. Now only what is drawn is read.
- **Files wider than about 65,000 pixels, stored in rows,** at their actual size, where overviews are of no use.
- **Large drawings** from a file that has overviews.
- **Files of 33 to 50 million pixels** seen whole, which are too small to get overviews.

Samples are now used only where overviews will replace them, or where more than 268 million pixels would have to be decoded at once
(`is_worth_reading` in `crates/core/src/picture.rs`, `net` in `crates/core/src/placed.rs`, tests in `crates/core/tests/drawing.rs`, each seen failing).

Checked in the real window with NASA's file at eight zoom levels, and with one of 92,160 x 8,000 pixels, against the program of the trial run: it showed the
squares, the corrected one shows none. The second trial run (49933286336) is green on Windows and Linux, with Python and the installer. Its zip and
its tarball (on Ubuntu 24.04) draw NASA's file without samples. Its files are now those in `ignored/trial`.

### Results of packaging, part 1

2026-12-16, on the branch `phase-packaging-contents`.

- **Icon:** three stacked layers, the upper one with pixels, chosen by the user out of three. `assets/icon.svg`, and `.ico` and `.png` made from
  it by `assets/make_icons.py`. In the window, in the Windows file with its version details (`winresource`, in `crates/geotiffy/build.rs`),
  and in "About Geotiffy".
- **Notices:** `cargo xtask notices` writes `THIRD-PARTY.txt` (8,000 lines) with `cargo-about` 0.9.3 for the Rust libraries and a list of our own
  for the others (`crates/xtask/src/notices.rs`). It fails when the archives of GDAL, PROJ or libpng hold a licence that is on neither
  of its lists, and a test fails when a Rust library or its version is missing. The program carries the text: "About Geotiffy" in the menu
  "File", the command `licences`, and `geotiffy.licences()` in Python (`crates/core/src/licences.rs`).
- **Settings beside the program:** in a folder `geotiffy-settings`, if there is one, with the downloaded tiles (`crates/core/src/settings_place.rs`).
  When they cannot be written there, the window says so.
- **Found by a test:** the list of licences grew from frame to frame, so that the button "Close" moved away from the pointer. Corrected.
- **Checked:** 651 tests on Windows, 649 on Linux, 144 of the Python package on Windows. Each new test was seen failing. The real window on Windows
  with every button of `press-buttons.ps1`, and on Linux in WSL.
- **The terms of the EPSG Dataset,** whose data is in PROJ's database: the user says that they are fine for our use (2026-12-16). Its site refuses
  programs (https://epsg.org/terms-of-use.html), so Claude has not read them. The notices name the source and that page.
- **The splash image** at the top of the README showed commands that do not exist. Replaced on 2026-12-16 by one that the user had made from
  Claude's prompt: the icon as a landscape. `assets/splash.jpg` is 2:1, so it is GitHub's social preview as well, which the user uploads.

**Found out for part 2:** WiX 7.0.1 needs only the .NET runtime (tried with 10.0.16 as an unpacked zip), not the SDK: its package from NuGet is
unpacked, and `dotnet wix.dll build -acceptEula wix7` runs it. `WixUI_Advanced` has the pages for the licence, "only for me" or "for everyone", the
folder and the parts to install. Its own notes call it "still in active development", so each way through it is tested.

### Results of packaging, part 2

2026-12-16, on the branch `phase-packages`.

- **`cargo xtask package`** (`crates/xtask/src/package.rs`) makes zip and MSI on Windows, and the tarball on Linux, in `dist`.
  `cargo xtask checksums` writes `SHA256SUMS`. A program built on the development computer is refused unless `--trial` is given, and one
  built in the container is not.
- **Installer** (`installer/geotiffy.wxs`): made with WiX 7.0.1, which is downloaded with a fixed checksum, and checked with Windows Installer's own rules.
- **Found by looking at its pages:** an installation for everyone would have gone to the folder of one user, since Windows points "Program Files"
  there until everyone is chosen. Corrected.
- **Found with an upgrade in mind:** an installer asks every window of the program to close. Ours stayed open for unsaved edits, but no longer
  drew anything, since winit's invisible window beside it was gone. Corrected (`crates/geotiffy/src/app/helper_window.rs`).
- **Found by the check of the notices:** they also listed libraries that only the development commands use. Now only what the program and the
  Python package hold counts (`rust_licences` in `crates/xtask/src/notices.rs`).
- **Checked:** 658 tests on Windows, 656 on Linux, 144 of the Python package on Windows. The zip in a folder with spaces and other alphabets, the tarball on clean Ubuntu 24.04, Debian 12 and Fedora 43, its menu entry and
  file types on Ubuntu, the pages of the installer in a copy that cannot install, and closing for an installer with and without unsaved edits.
- **Open, for part 3:** nothing has been installed yet. Installing, upgrading and uninstalling are tried on GitHub's machines. The
  text on the installer's last page was missing in a picture that may be at fault, so it is looked at there.

### Results of packaging, part 3

2026-12-16, on the branch `phase-release-workflow`.

- **`release.yml`** builds, tests and packages on GitHub's machines in about 25 minutes, and puts all files with their checksums together. It starts with a
  version tag or by hand, and only a tag makes a draft release. **`pypi.yml`** uploads the Python packages once a release is published. It has
  never run, since it needs a real release.
- **The installer, really installed** (`installer/test-installer.ps1`): for one user and for everyone, without its pages and through them; a project opened
  with a double-click; an upgrade with the window open; one that fails halfway, after which the old version is back; an older version over a newer
  one, and a second copy beside the first, both refused; uninstalled without leftovers, with settings and projects kept.
- **Found on the way:** the Linux package for Python had a name that PyPI refuses, which would have shown only after publishing. The workflow now
  checks the names. A test of folders that cannot be written failed on an account that may make folders anywhere: the test was at fault.
- **macOS was taken out** by the user's decision, see [below](#macos-for-the-session-on-the-users-mac).
- **For part 4:** PyPI shows no description yet (`readme`, links and classifiers are missing in `crates/python/pyproject.toml`), and the draft
  release has no text (it is to come from `CHANGELOG.md`).

## Done: Python SDK

Planned with the user on 2026-12-15.

### What there is now

- The core library has everything the commands and the panels do, with no GDAL types in its public API. Long work reports through
  `OnProgress` and can be stopped, and errors are one kind with a message (`Error`, with `is_cancelled`).
- `Raster::read` gives values as `f64` only, at most 64 million pixels at once (`MAX_PIXELS_PER_READ`).
- Nothing in the public API makes a raster from pixels: every new file comes from other files. The engine has to learn it.
- The fault that made files written at the same time wait forever is repaired in our build of GDAL (`repair_threads`). Scripts are the
  most likely to run several jobs at once.

### Decided by the user, 2026-12-15

- **Style:** a script opens a file and uses its tools (`dsm = geotiffy.open("dsm.tif")`, `dsm.convert(...)`). Tools that take several files,
  such as `calculate` and `merge`, are functions of the module.
- **Own arrays:** scripts read pixels as numpy arrays, and can save their own as a GeoTIFF. numpy is installed along with Geotiffy.
- **Package:** `pip install geotiffy` brings only the library. The window and the commands stay in the one program file.

### Proposed design

```python
import geotiffy

dsm = geotiffy.open("dsm.tif")
dsm.crs, dsm.width, dsm.bands[0].unit
heights = dsm.read(band=1, window=(0, 0, 512, 512))

dsm.convert("small.tif", pixel_size=0.5, compression="zstd")
geotiffy.calculate("A - B", [dsm, "dtm.tif"], "height.tif")
for zone in dsm.zones("fields.geojson"):
    print(zone.name, zone.mean, zone.area)

with dsm.edit() as edit:
    edit.fill(inside="hole.geojson", smooth=10)
    edit.undo()
    edit.save_as("fixed.tif")
```

- **`crates/python`**, with PyO3 and maturin, only translates between Python and the core library. What it lacks is added to the core
  library, so that Rust and the commands can have it too.
- **It covers** every command and the panel "Edit", and draws any part of a map as a picture. No window is needed, so that a plugin for
  WebODM could use it on the server later.
- **Names and limits** are those of the commands (`docs/command-line.md`).
- **Pixels:** missing ones are `NaN` and the scale and offset are applied, as a click on the map shows. An option gives the file's own
  numbers in their own kind.
- **Safety:** files are only replaced with `overwrite=True`, or when an edit is saved in place. A read beyond the limit is an error that
  names it. The network is used only for a basemap that was asked for.
- **Long jobs** take a function for the progress, stop at Ctrl+C and leave no half file, and let other Python threads run meanwhile.
- **Errors** are `geotiffy.Error` with the engine's message. Wrong arguments are Python's own `TypeError` and `ValueError`.
- **Python 3.11 and later**, through the stable interface (abi3): one package for Windows and one for Linux (glibc 2.34, from the container).
- **Type hints** (`.pyi`) are written by hand and checked in a test, since PyO3 still calls making them "in active development".
- Publishing on PyPI belongs to the phase "Packaging and first release".

### Libraries, checked 2026-12-15 from crates.io, PyPI and the projects' own pages

| | Version | Licence | Notes |
|---|---|---|---|
| PyO3 | 0.30.1 (2026-10-14) | MIT or Apache-2.0 | Needs Rust 1.85. RUSTSEC-2026-0176, -0177 and -0013 and RUSTSEC-2025-0020 are fixed in it. Three older advisories were not read: `cargo deny` will tell |
| maturin | 1.16.0 (2026-10-29) | MIT or Apache-2.0 | Only builds the package |
| numpy (the crate) | 0.30.0 (2026-10-15) | BSD-2-Clause | Not chosen yet: the buffers of the stable interface may do, without one more library |

- Maintenance, from GitHub on 2026-12-15: PyO3 and maturin had commits this week, from several people each, and new issues get answers
  within days. rust-numpy is quieter (last change 2026-11-18, few people), and is left out for now.
- The name `geotiffy` is free on PyPI. A file there may have 100 MB, a project 10 GB.
- Python 3.10 reached its end of life on 2026-10-01. WebODM uses Python 3.14 on Ubuntu 24.04, with numpy 2.5.4 and rasterio 1.5.2.

### Parts

1. **Trial:** the package opens a file on Windows and on Linux, in one script with rasterio, which brings its own GDAL and PROJ. Both orders of
   `import`, both used in turn and in threads. The size of the package is measured. If they clash, the plan is looked at again with the user.
2. **Files and pixels:** `open`, the description, `read`, values at a place, pictures, and `write` for arrays, which the engine learns first.
3. **Tools:** convert, merge, stack, fill, calculate, reclassify, sieve, terrain, colours, contours, overviews, stats, profile, zones, volume, validate.
4. **Editing, projects and documentation.**

### Results of the Python SDK, part 1

- **No clash.** Geotiffy (GDAL 3.13.4, PROJ 9.9.0) and rasterio 1.5.2 (GDAL 3.12.2) read, write and convert in one process, in three orders of
  `import`, in turn and in 8 threads, on Windows and Linux, with Python 3.12 and 3.14. Settings given to rasterio do not reach Geotiffy. On
  Linux the library exports one name, `PyInit__engine`, and needs only libc, libm and libgcc_s.
- **The package** has 26 MB on Windows and 27 MB on Linux (PyPI allows 100), and is one for all versions of Python from 3.11. rasterio needs 3.12, so on
  3.11 the tests beside it are skipped: there, opening, reading and converting were tried by hand, on both systems. The tests of part 2
  must run there too.
- **Tests:** `crates/python/tests`, run with `uv run` (see `CLAUDE.md`), which builds the package first. Without the two repairs for forks,
  both tests for them fail.
- **Other programs' settings:** `PROJ_DATA`, `PROJ_LIB`, `GDAL_DATA`, `GDAL_DRIVER_PATH` and `PROJ_NETWORK` change nothing. `GDAL_SKIP=GTiff` in the
  environment does stop Geotiffy from opening GeoTIFFs, in the program too.
- **Forked processes hung, repaired.** Python's `multiprocessing` forks on Linux up to 3.13. GDAL's shared threads do not exist in the copy, and it
  waited for them forever: 24 of 24 copies, and rasterio with several threads hangs as well. In our build a copy makes its own threads
  (`repair_threads` in `crates/gdal-src/build.rs`): 0 of 32 hang. It only holds when no other thread is at work in the moment of the fork,
  which Python itself warns about. Not reported to GDAL.
- **A file opened before a fork is refused in the copy,** since both would move the same place in the file. Open it again there.
  Part 4 has to do the same for edits, whose temporary files belong to the first process.
- **For the release phase:** what is built on a developer's machine, the program as well as the package, holds names of its folders and with them
  the name of the user. Release builds have to leave them out.

### Results of the Python SDK, part 2

- **What a script can do:** `open`, and then the description, `read`, `at` (the pixel at a place), `picture`, `save_picture` and `convert` (so far with a
  coordinate system only); `write` for an array, and `create` for a file that is written in parts. The README has examples, which a test runs.
- **Where it is:** `crates/core/src/pixels.rs` (`read_stored`, `read_data`, `NewRaster`), `crates/python/src` and `crates/python/geotiffy`. Tests:
  `crates/core/tests/pixels.rs` and `crates/python/tests`.
- **Rules chosen** (to be changed if the user disagrees):
  - One band gives rows and columns; several, or all with `None`, give bands, rows and columns.
  - Numbers have 32 bits when that holds them exactly, otherwise 64. Whole numbers of 2^53 or more are refused unless they are read raw.
  - `like=` takes over the size, the position, the coordinate system and the value for no data. Names, units, scales and metadata are not, since the
    new pixels may mean something else.
  - The value for no data is NaN for fractions unless another is given, and none for whole numbers. Masked pixels without one are an error.
  - A read above 4 GiB is refused, unless `limit` is raised.
  - A coordinate system is an EPSG code, or anything with `to_json()` such as that of pyproj. A text never names a file or an address.
- **A new file is as safe as any other result:** its pixels go to an unfinished file, are stored again as asked for, compared one by one, and only then
  does the file get its name. On a full disk (tried on Linux, with two limits) the old file stays.
- **Checked against rasterio:** 4 kinds of compression and all 3 layouts with 10 kinds of number, the Aukerman files pixel by pixel, 300 places,
  colours, and coordinate systems from pyproj.
- **Type hints** are checked by tests: the stub against the compiled module (`stubtest`), and a right and a wrong script with mypy.
- **Found on the way and repaired:**
  - PROJ takes 50 ms to read a coordinate system from its definition, and each new file needed it three times. One that is word for word the one of its
    EPSG code is now looked up by the code (`registered` in `crs.rs`), for the program too. A small file takes 33 ms instead of 180.
  - A forked process that let go of a file its parent was still writing could hang. It now leaves alone what is not its own.
- **Measured on Windows** with 20,000 x 20,000 pixels of 32 bits (623 MB stored): written in parts and checked in 15.8 s, with 920 MB of
  memory at most; read in parts in 6.7 s, or 4.7 s raw; read whole in 6.9 s. rasterio reads the parts in 4.4 s, and in 1.3 s with all threads.
- **An idea for later:** reading with several threads, as rasterio can.
- **The tests run on** Python 3.11, 3.12 and 3.14 on Linux, and 3.14 on Windows.

### Results of the Python SDK, part 3

- **What a script can do now:** all that the commands do, with their options, apart from `edit` and pictures of projects or with a basemap. A raster has `convert`, `fill`, `reclassify`, `sieve`, `terrain`, `colours`,
  `contours`, `build_overviews`, `stats`, `histogram`, `count_values`, `profile`, `zones`, `volume`, `volumes` and `validate`. `merge`, `stack` and
  `calculate` take several files.
- **Where it is:** `crates/python/src` (`options.rs`, `making.rs`, `measuring.rs`) and `crates/python/geotiffy` (`_options.py`, `_tools.py`, `_results.py`,
  `_raster.py`). Tests: `test_tools.py` and `test_measuring.py`. The engine only got `Statistics::converted`.
- **Rules chosen** (to be changed if the user disagrees):
  - `calculate`, `merge` and `stack` take a list of files, then the result: `calculate("A - B", [dsm, "dtm.tif"], "height.tif")`. The first design had them
    one after the other, where a forgotten result would have been a source. `calculate` also takes a dictionary with names for the formula.
  - The kind of number is `dtype`, as in numpy and `create`, and not `numbers`, as in the commands.
  - `stats`, `histogram` and `count_values` give what the numbers stand for, as `read` does. The command `stats` gives the stored ones, which are here `raw=True`.
  - Where the commands print a note that places can be off, there is a warning, `InexactConversion`, which a script can turn into an error.
  - `volume` is for one outline or everything, and `volumes` for each polygon of a file.
  - `reclassify` also takes a dictionary from old values to new ones, and an array.
- **Threads:** tools that take a second file open it anew, so that two threads that compare the same two files can't wait for each other. A progress function
  that used the raster being worked on waited forever: now it gets an error.
- **Checked against** numpy (values, statistics, histograms, zones) and geometry (slopes, light, volumes, distances). 155 deliberate mistakes in the
  Python and Rust code made a test fail, after tests were added for the 17 that did not at first.
- **The tests run on** Python 3.11, 3.12 and 3.14 on Linux, and 3.14 on Windows, where they take 34 s.
- **An idea for later:** a change of coordinate system between two datums takes 0.8 s for a tiny file, half of it to say how far places can be off. It looks up
  the ways from one to the other twice, as the command does.

### Results of the Python SDK, part 4

- **What a script can do now:** everything that the commands and the window do with files. `raster.edit()` starts edits with undo, `raster.style()` gives a style to
  change and use, pictures take `basemap=`, and `Project`, `Layer` and `open_project` make, open, draw and save maps.
  [docs/python.md](docs/python.md) is the guide. A test runs all of its examples, and those of the README.
- **Where it is:** `crates/python/geotiffy` (`_editing.py`, `_looks.py`, `_projects.py`) and `crates/python/src` (`editing.rs`, `looks.rs`, `projects.rs`). Tests:
  `test_editing.py`, `test_maps.py`, `test_pictures.py`, `test_forked.py` and `test_readme.py`. The engine got styles as text, pictures of an exact size, a basemap under one
  raster, and downloads that can be stopped.
- **Rules chosen** (to be changed if the user disagrees):
  - Which pixels an edit changes has to be said: one of `polygons`, `outline`, `area`, `line` with a `brush`, `pixel`, or `everywhere=True`.
  - `edit.view()` gives a raster with the edits so far, for every tool. It is closed when the edits are saved or given up.
  - Edits that are not saved at the end of `with` are given up, with the warning `UnsavedEdits`.
  - Styles are dictionaries with what a style file holds.
  - A service that only a project names is left out, with a warning, until the script gives it itself.
  - A project with files on other computers is refused unless `other_computers=True`, since Windows offers such a computer the user's login.
- **Found on the way and repaired, for the program too:**
  - A server of map tiles that did not answer held a picture for up to 30 seconds for every two tiles, more than an hour at worst. After 8 requests in a row without an answer it is
    now left alone for a minute (`web.rs`), and in Python Ctrl+C works while tiles are downloaded.
  - Metadata with an empty text, or one that begins with a space, could be given but not saved: "the new file differs in its metadata". GDAL drops such texts. They are refused
    when they are given, with the reason (`description.rs`).
- **Decided by the user after it (2026-12-15):** the command `picture` refuses a project with files on other computers too, unless `--other-computers` is given. It opened them without
  asking. Code in `picture.rs`, test in `crates/geotiffy/tests/command_line.rs`.
- **A test that depended on speed:** the one of silent servers gave a healthy server 100 ms to answer, and failed once on a busy computer (38 of 250 copies run at once).
  The server now hangs up where it has to fail, and nothing has to answer within a short time: 250 of 250 pass.
- **Checked:** 644 tests of the engine, the commands and the window pass on Windows and 643 on Linux; those of the package on Python 3.11, 3.12 and 3.14 on Linux, and 3.14 on
  Windows (149 tests, 50 s). Of 160 deliberate mistakes in the Python and Rust code, 15 went unnoticed at first. Tests now notice all but two: one changes nothing, and one only lets
  `Basemap` ignore an argument that does not exist. A project made in Python opens in the window, and the command `picture` draws the same picture of it, byte for byte. Encrypted
  connections work inside Python (tried with a local server whose certificate is refused); no tiles of a real service were downloaded from Python.
- **An idea for later:** writing an array into a part of an existing file, as an edit that can be undone. Now a script writes a new file with `like=`.

### What can go wrong (each gets a test that makes it happen)

| What | What happens |
|---|---|
| rasterio or another GDAL in the same process | Both work, and neither sees the other's settings |
| An array of a wrong shape or kind, not contiguous, or empty | A `ValueError` that says what is expected. Nothing is written |
| A file larger than memory is read whole | An error that names the limit |
| Two threads use one open file | They take turns |
| The process is forked, as `multiprocessing` does on Linux | The copy works, with files it opens itself |
| The progress function raises an error, or Ctrl+C is pressed | The job stops, the error reaches the script, no half file stays |
| A file or an edit is used after it was closed | An error that says so |
| A script ends with unsaved edits | They are given up, the file is as it was, and the temporary files are gone |
| Something panics in Rust | An error in Python, and the process goes on |

References in the tests: rasterio for pixels and positions, numpy for computed values, and the commands for the tools.

## Done: basemap

In the first plan (2026-12-12): "One map tile layer, off until the user turns it on, since the tile service sees which area is
viewed. Needs a network library, and credit to the map's source on screen." Planned with the user from 2026-12-15.

### What there is now

- The program never uses the network: GDAL is built without curl (`ENABLE_CURL` off in `crates/gdal-src/build.rs`), no HTTP library
  is in the build, and coordinate systems are read with network access off.
- GDAL's PNG and JPEG drivers are in the build, so tiles can be decoded without a new library.
- `placed.rs` draws a raster in the map's coordinate system through a grid of converted points; `app/reader.rs` draws tiles of 512
  pixels on up to 6 threads; `map.rs` knows two kinds of layer, a raster and a missing file.
- The map's coordinate system is set by the first layer, or chosen in the window "Coordinate system".

### Proposed design

- **A basemap is a kind of layer** in the core library (`LayerData::Basemap`), so it has a row in "Layers" with shown, opacity,
  order, name and "Remove from the map", and the command line and the SDK can draw it. It is added from the menu "..." of the panel
  "Layers": "Add a basemap", with the services listed. Nothing connects before that.
- **Core, `basemap.rs`:** the services, tile numbers of Web Mercator, and drawing an area of the map in any coordinate system from
  tiles, through the grid of converted points that rasters use. The level of tiles is the one whose pixels are as large as those
  drawn, or a little smaller, and is not finer than the service has (larger pixels beyond it). Where the service has no tiles (past
  85 degrees, or outside the USA for USGS) the basemap is see-through.
- **Core, `web.rs`:** downloads with ureq (below). The User-Agent names the program, its version and the repository, as the
  OpenStreetMap policy asks. HTTPS only for the services in the list. A tile is at most 2 MB and 512 x 512 pixels, decoded by GDAL
  from memory; anything else is an error for that tile, never a crash. At most 2 connections to a server; a server that answers 429
  or 503 is left alone for as long as it says (`Retry-After`), or a minute.
- **Core, `tile_cache.rs`:** tiles are kept on disk in the system's cache folder (`%LOCALAPPDATA%\geotiffy\cache` on Windows,
  `~/.cache/geotiffy` on Linux, or beside the file `GEOTIFFY_SETTINGS` names), as long as the server's `Cache-Control` or `Expires`
  allow, 7 days when they say nothing, and asked again with `If-None-Match` or `If-Modified-Since`. At most 500 MB: the tiles used
  longest ago go first. Each tile is written whole under a temporary name, then renamed. No area is downloaded ahead of being
  viewed (the OpenStreetMap policy forbids it).
- **Credit on screen:** at the bottom right of the map, whenever a basemap is shown, never behind a button, with a link to the
  service's page. A saved picture (window and `geotiffy picture`) carries the credit in the PNG's text, and the program says to
  credit the service when the picture is shared.
- **When it fails:** without a network the cached tiles still show, and the basemap's row says "Cannot reach <service>: <reason>".
  A Linux system without certificates says so ("no CA certificates were found on this system").
- **The map's coordinate system** is not set by a basemap: on a map with only basemaps it is Web Mercator and the view is the world;
  the first raster added then sets it, as now. A map without a coordinate system (rasters with no position) cannot show a basemap,
  and its row says so.
- **Command line:** `geotiffy picture hills.tif map.png --basemap openstreetmap`, and `geotiffy picture` of a project with one.
- **Projects** save a basemap layer by its service (and the URL when it is the user's own). See the open decisions.

### Services, checked 2026-12-15 from each provider's own pages

| Service | Kind | Third-party apps | Credit | Rules |
|---|---|---|---|---|
| OpenStreetMap (`tile.openstreetmap.org`) | Map, world | Allowed: "We do not review websites or apps in advance." Best effort, no guarantee | "© OpenStreetMap contributors", on the map, bottom right | Own User-Agent; cache by the headers or 7 days; no bulk or offline download; HTTPS; avoid hard-coding the URL. QGIS ships it |
| Sentinel-2 cloudless by EOX | Imagery, 10 m, world | "Feel free to use the provided service endpoints ... directly in your application." 2018-2025: CC BY-NC-SA 4.0, non-commercial only | "Sentinel-2 cloudless by EOX IT Services GmbH (Contains modified Copernicus Sentinel data <year>)" | None stated |
| OpenTopoMap | Topographic map, world | Allowed unless the server is overloaded by mass downloads; commercial use allowed | "© OpenStreetMap contributors, SRTM; map style © OpenTopoMap (CC-BY-SA)" | Volunteers, no guarantee |
| USGS The National Map, imagery | Imagery, USA only | Public domain: "There are no restrictions." | "USGS The National Map" | Its "Imagery Topo" service was retired on 2026-11-16; "Imagery Only" remains |
| Esri World Imagery | Imagery | **Not allowed**: needs Esri software or a paid ArcGIS subscription | | Answers without a key, but its terms forbid it |
| CARTO | Map | **Not without a key** of one's own (free, 5 million requests a month non-commercial) | | Could be a user's own URL |
| Wikimedia Maps | Map | **Forbidden** outside Wikimedia projects | | |

### Network library, checked 2026-12-15

ureq 3.6.0 (2026-12-05, 11 releases in a year, two maintainers, issues answered within days) with rustls 0.23.49, aws-lc-rs 1.20.0
and rustls-platform-verifier 0.7.1: 37 crates on Windows, no OpenSSL (on AlmaLinux 9 the program still needs only libc and libgcc_s),
the system's certificates (so a company's own roots are trusted), proxies from `HTTPS_PROXY` and from the Windows settings. All
licences are on the allowed list, with no exception: ureq's own `rustls` feature is left out, since its bundled roots
(webpki-roots) are CDLA-Permissive-2.0 and would not trust a company's roots. Windows needs no NASM (prebuilt objects). No RustSec
advisory open for these versions. Not covered: proxies that need NTLM or Kerberos logins, and PAC files. reqwest was weighed: 91 to
95 crates with tokio and hyper, nothing more that is needed. Building our own HTTPS is not reasonable. The size it adds to the
program is to be measured. The same library can serve the remote files phase later, through a GDAL file system plugin.

### Parts

1. **Core and command line:** `basemap.rs`, `web.rs`, `tile_cache.rs`, `LayerData::Basemap`, `picture --basemap`, projects.
2. **Window:** the menu, the row in "Layers", the credit, tiles drawn by the reader threads as they arrive, the messages.

### Decided by the user, 2026-12-15

1. **Services listed:** OpenStreetMap, and Sentinel-2 cloudless (the latest year), marked "non-commercial use only" in the list.
   OpenTopoMap and USGS are not listed; a user can add them by their URL.
2. **A user's own service:** yes, in this phase. "Add a basemap", "Another service..." asks for a name, a URL with `{z}`, `{x}` and
   `{y}`, the largest level and the credit. HTTPS or HTTP, nothing else. Kept in the settings.
3. **Projects** save a basemap like a layer. Opening a project shows a listed service at once when this computer has shown it
   before, and otherwise asks once: "This project shows a basemap from <service>, which will see the area you view." (My reading
   for the user's own services: a project names one by its name and its URL without what follows `?`, so a key typed in a URL never
   goes into a project that is sent to others. A project whose service is not among this computer's shows the layer as not shown,
   with "Add this service", the URL filled in; nothing connects before the user adds it.)
4. **Network in checks:** tests may start an HTTP server on 127.0.0.1 only, for caching, 429 replies, timeouts and bad tiles. The
   real-window checks may download a few dozen real tiles from the listed services, for the synthetic sample's area.

### Results of basemap, part 1

- 29 new tests. Tiles drawn in UTM are pixel for pixel those of `gdalwarp -r near -et 0`, and the bounds of tiles those of mercantile
  1.2.1. 24 deliberate mistakes, all noticed once four tests were made stricter: three requests at once, a service matched by its name
  alone, tile rows beyond 85 degrees, and a credit note for a service without a credit.
- 611 tests pass on Windows (26 s), 610 in the Linux container (22 s). clippy, fmt and `cargo deny` are clean.
- Real services, over the synthetic sample at 800 pixels: OpenStreetMap in 1.5 s and Sentinel-2 cloudless in 2.7 s, 24 tiles and 475 KB
  together. Both show in the sample's round hole. The Linux program draws the same file, byte for byte.
- The Linux program without any certificates showed two faults, now fixed: the reason was jargon, and tiles that did not show were
  credited. It now says "no CA certificates were found on this system".
- The network library and the rest of this part make the program 3.1 MB larger on Windows (71.9 to 75.0 MB). It is
  79.0 MB on Linux, where it still needs only libc, libm and libgcc_s.
- `cargo deny` now looks only at the systems Geotiffy is built for, since a crate used only in browsers has a licence that is not on the
  list.
- Tiles are in `%LOCALAPPDATA%\geotiffy\tiles` and `~/.cache/geotiffy/tiles`, not in `cache` as planned. PNG tiles are decoded by the
  `png` crate, JPEG tiles by GDAL.
- A project with a basemap has version 2, which earlier builds refuse. One without stays version 1.
- `picture` leaves out a project's basemap from a service the user added, since it does not read the window's settings.

### Results of basemap, part 2

- 18 new tests, with a tile server on 127.0.0.1. 33 deliberate mistakes, all noticed once five tests were made stricter or added.
- The tests found a fault: a tile that had just arrived was downloaded once more, which nearly doubled the requests. Fixed before anything
  was merged; each tile in view is now asked for once.
- Tiles are drawn as triangles that the graphics card bends into the map's coordinate system, at the size closest to their own, so that
  writing can be read. Until a tile arrives, a coarser or finer one stands in. The pieces lie within half a pixel of where PROJ puts them.
- 629 tests pass on Windows (26 s), 628 in the Linux container (16 s). clippy, fmt and `cargo deny` are clean.
- The real window, on Windows and in WSL, with 28 real tiles in all: OpenStreetMap around the sample and through its hole, the world on Sentinel-2
  pictures, the saved picture, the project and its question. One fault seen and fixed: messages covered part of a long credit.
- The program is 75.4 MB on Windows and 79.2 MB on Linux.
- Decided on the way: a project's question is asked only for basemaps that it shows, and closing it means no. The command line does not read
  the services added in the window, since scripts should not depend on the window's settings; `--basemap` takes an address instead.
- A tile that failed is asked for again after 30 seconds, then less and less often up to 8 minutes, or at once with "Try again".

## Done: projects and settings

In the first plan (2026-12-12): "Layers, order, styles and view in one file; recent files and remembered settings." Planned with
the user from 2026-12-14.

### What there is now

- Nothing is remembered between runs: the window opens at 1200 x 800, the panels in their first places, and the file dialogs
  start wherever the system wants.
- A style can be kept beside its raster (`hills.tif.style.json`, `style_file.rs`) or saved anywhere. The map opens a raster with
  the style kept beside it, and finds its ranges again.
- For each layer, the map holds its file, its name ("Rename" in its "..." menu in "Layers"), whether it is shown, its opacity and
  its style. The map's coordinate system is set by the first layer, or chosen in the window "Coordinate system". The window holds
  the view (centre and scale) and the place of each of its 7 panels.
- The map's tools have "Open" (Ctrl+O) for rasters, and the window takes dropped files. Ctrl+S saves the edits of the layer in
  "Edit".

### Proposed design

The project file, in the core library (`project.rs`), so that the command line and the SDK read it too:

- JSON with a version number, as style files have. For each layer from the top: the file, the name, whether it is shown, the
  opacity and the style. Also the map's coordinate system and the area the view shows (not its scale: the window can have
  another size when it opens).
- Files inside the project's folder are named relative to it, so the folder can be moved or sent with its project. Any other
  file is named in full, so it is still found when the project's folder moves without it (changed while building: `../` names
  broke when only the project's folder moved).
- A layer opened from a project takes the project's style, not the one kept beside its file. Ranges are found again, as for
  style files.
- A file that is missing or cannot be read stays in "Layers", marked, with "Find the file" in its "..." menu, and the rest
  opens. Saving the project keeps it.
- Unsaved edits are not part of a project: it names files, and saving it says so when a layer has unsaved edits.
- A project is untrusted input: its size, the number of layers (1,000), the length of names and every number are bounded and
  checked, and a wrong one is an error message that names the project. A coordinate system is read with GDAL's limits for
  untrusted text (no file and no network), and Windows names of devices (`\\.\`, `\\?\GLOBALROOT\`) are refused.
- A project can name files on other computers (`\\server\share\a.tif`), and Windows offers such a computer the user's login when
  a file there is opened. The window asks before it opens files on a computer other than the project's own (found while building).
  Remote files over HTTP come in a later phase, with their limits.

In the window:

- Opening a project replaces the map's layers, and asks first when edits or project changes would be lost, as closing the
  window does now. A project dropped on the window opens too. The window's title shows the project's name.
- Closing the window, or opening another project, asks to save a project that has changed. A map that was never saved as a
  project never asks.

On the command line:

- `geotiffy hills.geotiffy` and `geotiffy view hills.geotiffy` open it in the window.
- `geotiffy picture hills.geotiffy map.png` draws its shown layers with their styles, over the area of its view.

Settings, kept by the window itself, with nothing to save:

- The window's size and place, the panels' places, the last folder of each file dialog, and the 10 files and projects opened
  last. Whether a panel is open is not kept (changed while building): "Layers" and "Results" are always open, and the others open
  from a layer's menu, for that layer.
- Through eframe's own `persistence` feature, in the folder it chooses: `%APPDATA%\geotiffy\data` on Windows,
  `~/.local/share/geotiffy` on Linux. It adds one crate, `ron` (checked 2026-12-14 on crates.io and GitHub: 0.12.3 of 2026-10-28,
  three releases in 2026, commits this week, several regular contributors, MIT or Apache-2.0, needs only `serde`, `bitflags`
  and `typeid`). Writing our own JSON file instead would also mean keeping the window's place ourselves, which eframe already
  does, also when a screen has gone (checked in egui-winit 0.38: `clamp_position_to_monitors`). The feature also brings `enumn`
  0.1.14 (dtolnay, a finished macro crate of 2024-07) for accesskit's serde support; `cargo deny` is clean.
- A damaged settings file means the first settings, never a failed start. The tests use settings in memory.

### Decided by the user, 2026-12-14

- Projects end in `.geotiffy` (JSON inside), so that the release can give them an icon and open them on a double-click.
- A menu "File" replaces "Open" at the start of the map's tools: Open (rasters or a project, Ctrl+O), Recent, Save project, Save
  project as, New (an empty map), Save picture (moved from the tools).
- Without a file, the window starts empty and lists the files and projects opened last on the empty map. Nothing opens by itself.
- A project keeps nothing more than the layers (file, name, shown, opacity, style), their order, the map's coordinate system and
  the view. Panels are settings of the window; drawn lines and the choices in "Export" and "Analyse" are work of the moment.

### Results of projects, part 1

- 7 tests in the core library and one for the command line. 14 deliberate mistakes (names, `..`, Windows device names, each bound,
  hidden layers, order, size of the picture, other computers, layers that a save could replace, `--style`), all noticed.
- 572 tests pass on Windows (26 s) and in the Linux container (13 s). clippy and fmt are clean. No new dependency.
- `geotiffy view` and a bare `geotiffy map.geotiffy` still take rasters only: the window learns projects in part 2.

### Results of projects, part 2

- 6 window tests. 15 deliberate mistakes, all noticed once two tests were added: ranges found again count as no change (and typed
  ones do), and a loop in the title's test that never ended now fails with a message.
- A test found a bug: closing the window when only the project had changed cancelled the close and asked nothing. Closing now asks
  about edits first, then about the project.
- A project's style that no longer suits its file shows the layer in its first look and says why, instead of quietly using the style
  kept beside the file. The same holds for a reload.
- The test of files on other computers uses `\\127.0.0.1\...`, which never leaves the machine. A first version used a `.invalid`
  name, which sent one name lookup to the network.
- 578 tests pass on Windows (25 s), 577 in the Linux container (13 s; the test of other computers is for Windows only). clippy and fmt
  are clean.
- Real window on Windows: the menu, "Save project", "New" and opening the project again, with the same layers, view and the title
  "hills - Geotiffy". In WSL the window stays open on Wayland and X11, with the menu "File".

### Results of projects, part 3

- 3 new tests (settings across runs and nonsense in them, recent files, the folders of dialogs). 18 deliberate mistakes, all
  noticed once two were fixed: one mistake did not build, and one was missed since the test put a project in "Recent" by hand. A
  saved project now goes first in "Recent" too, as in QGIS.
- Not testable automatically: that a dialog starts in the remembered folder (rfd cannot say where a dialog will start).
- eframe saves on its 30-second timer only while it draws, so an idle window saves when it closes. Checked in WSL with
  `restart-in-wsl.sh` (new in the check-window skill): closed as a window manager asks, the settings held the file, and the next
  start listed it under "Opened last:".
- On Windows eframe asks the system for `%APPDATA%`, so the first real-window check there wrote the user's own settings (deleted
  afterwards, as the user agreed). Hence `GEOTIFFY_SETTINGS`: every script of the check-window skill now keeps its settings in its
  scratch folder, and a second run there lists under "Opened last:" what the first opened, on Windows as in WSL. After the checks,
  neither `%APPDATA%\geotiffy` nor `~/.local/share/geotiffy` in WSL exists.
- A Linux-only test still called the save dialog the old way; only the container build found it.
- 582 tests pass on Windows, 581 on Linux. clippy, fmt and `cargo deny` are clean.

### Parts

1. **The project file and the command line:** `project.rs` in the core library (reading, checking, writing through `new_file.rs`,
   relative names), `geotiffy view` and `geotiffy picture` for projects, `docs/command-line.md`.
2. **Projects in the window:** the menu "File", opening and saving, layers whose file is missing, the title, the questions before
   changes are lost.
3. **Settings:** eframe's persistence, the window's size and place, the panels, the last folders, the recent files on the empty
   map and in "File".

## Done: editing with undo

**Goal:** change the pixels of a file and what it says about itself, see it at once, take it back, and save without risk to the
original.

**Decided by the user, 2026-12-14:**

- **Edits:** set pixels to a value or to no data, for one pixel, inside a drawn outline or inside the polygons of a file. Also fill
  from the surroundings, raise or lower (add or multiply), smooth, and paint with a brush.
- **"Save" replaces the original** and keeps no copy of it. A checkbox, off at first, keeps the old file beside the new one.
  "Save as" is always there.
- **Undo works until the layer or the program is closed,** also after saving. Unsaved edits are lost in a crash.
- **JPEG files stay JPEG.** Only blocks with edits change slightly, and the panel says so before saving.

**Proposed with the plan:**

- A panel "Edit", opened with "Edit" in a layer's "..." menu in the Layers panel. It docks on the right at first, like Analyse. It has
  the edits, the description of the file (coordinate system, nodata, scale, offset, unit, names of bands, metadata), undo, redo and
  saving. Ctrl+Z, Ctrl+Y (also Ctrl+Shift+Z) and Ctrl+S do the same.
- The map and every tool see unsaved edits. The Layers panel marks such a layer, and removing it, reloading it or closing the program asks
  first.
- Values are typed as a click on the map shows them, with the scale and offset of the band. What a kind of number cannot hold is
  refused, or rounded for whole numbers, and the panel says so.
- Another coordinate system only says where the pixels lie. Converting them is in Export, and the panel says so.
- Changing the nodata value can change the pixels that have the old one with it. A file without one gets a value that no pixel has when an
  edit needs it.
- PNG, JPEG, ERDAS Imagine and ASCII grid files can be edited, and saved as a new GeoTIFF.
- The command `edit` writes a new file, and replaces the old one only with `--in-place`.

**How it works:**

- The original is never written to. Each changed block is kept whole in a temporary file, once for each change, with smaller copies of it.
  Undo and redo choose which version of a block counts. A virtual raster lays these blocks over the original, as it does with temporary
  overviews today, so drawing, tools and export read it like any other file.
- Saving copies the file, writes the changed blocks and the description into the copy, renews the overviews there, checks the
  copy, and swaps it in with `new_file.rs`. A cloud-optimized file is written anew, since changing one breaks its layout.

**Build, in three parts, each merged when tested:**

1. The engine: edits, undo, saving and the description, for a value set inside an outline, and the command `edit`.
2. The window: the panel, outlines and polygons, undo and redo, saving, and the questions about unsaved changes.
3. More edits, also in the command: filling (with `gaps.rs`), raising and lowering, smoothing. The brush, in the window only.

**Part 3, decided by the user on 2026-12-14:**

- Fill changes all the chosen pixels, from the data outside them, so that an object drawn around is gone. "Only pixels without data"
  (`--only-gaps`) limits it to holes. With "Everything" only holes can be filled.
- Raising, lowering and multiplying cut off results at the lowest or highest value the file can hold, and say how many.
- The brush's size is in pixels of the file.

**Part 3, proposed with the plan:**

- **The panel "Edit", section "Pixels":** "They get" becomes "Change them", with: a value, no data, filled from around them,
  raised or lowered (a number added), multiplied, smoothed. "Change" (which pixels) gets "A brush".
- **Fill** uses `gaps.rs`, as the command `fill` does: the mean of the nearest data in each of four quarters, the nearer counting more;
  classes and palettes take the nearest value. The data comes from outside the chosen pixels (or from all pixels with data, with
  "Only pixels without data"), read with a margin, so the result does not depend on where pieces begin. The distance is found by itself (far enough to reach the middle of the chosen pixels, at most
  1,000), or typed. Pixels with no data near enough stay as they were, and the panel says how many.
- **Raise, lower, multiply** work on the values a click shows (scale and offset counted in). Pixels without data stay so. Whole numbers
  are rounded, and results the file cannot hold are cut off at its limits. A result that lands on the nodata value gets the nearest value beside it, as overviews do, and the panel says so.
- **Smooth:** a weighted mean over a circle of a given radius in pixels (1 to 50), the weights a bell curve, as a blur in an image
  editor. Pixels without data neither change nor count. Pixels outside the chosen ones count but stay. Classes and palettes are refused:
  their values cannot be mixed (sieve is for them).
- **The brush:** a circle on the map that follows the pointer. Dragging paints; on release the stroke is one edit and one step of undo,
  with whatever "Change them" says. While the brush is chosen, dragging no longer moves the map (the right or middle button does). In the
  engine the stroke is a new `Spot::Stroke` (a line in pixels of the file and a radius), so pixels are chosen exactly, without buffering
  polygons (GDAL here has no GEOS).
- **The command `edit`:** `--fill [--distance N] [--only-gaps]`, `--add X`, `--multiply K`, `--smooth RADIUS`, each with
  `--polygons`, `--area`, `--pixel`, `--everywhere` and `--bands`, and one of them with `--value` and `--no-data` at a time.
- **References in the tests:** `GDALFillNodata` without smoothing for fill (as for the command `fill`), numpy for raise, multiply and
  smooth, and the same pixels through the engine and through a saved file.

**What can go wrong (each gets a test that makes it happen):**

| What | What happens |
|---|---|
| Fill finds no data near enough, or smoothing meets only gaps | An error that says so, and nothing changes |
| A filled or smoothed area is very large (all of a 20,000 x 20,000 file) | Pieces with their margin, progress, stop; memory bounded. Time measured and recorded |
| A brush stroke leaves the file, or is a single click | Only pixels in the file change; a click paints one circle |
| Saving fails halfway, the disk is full, or it is stopped | The original is as it was, and the edits are still there |
| Another program has the file open, or the folder cannot be written | An error that says so. The edits stay, and "Save as" is offered |
| Another program changed the file since it was opened | "Save" is refused with the reason, and "Save as" is offered |
| The disk for temporary files is full | That edit is refused, and the ones before it stay |
| A very large area is edited | It runs with progress and can be stopped. Memory stays bounded |
| A value does not fit the kind of number, or an edit hits no pixel | An error that says so, and nothing changes |
| A block that is to be changed is damaged | An error that names it, and nothing changes |
| The file is in use by the program's own threads | They close it first, as when overviews are replaced |

### Tried before planning

On 2026-12-14, with rasterio 1.5.2 (GDAL 3.12.2) and a file of 20,000 x 20,000 pixels, 924 MB with Deflate and overviews:

- Copying it took 0.5 s, changing 100 x 100 pixels in the copy 0.14 s, and 4,000 x 4,000 pixels 1.8 s. The pixels compared outside the
  edit were the same. The copy grew by 0.4 and 28 MB, since the old blocks stay in it as unused space.
- Coordinate system, nodata, scale, offset and metadata changed in the copy in 0.01 s.
- GDAL does not renew the overviews in the file, so they would show the old values. It refuses to change a cloud-optimized file unless
  told that its layout may break.
- A virtual raster of the original and 1,600 changed blocks, which is the whole file, opens in 16 ms and reads a tile in 40 ms (18 ms
  without edits). Showing all of it took 3 s, and 0.13 s once the changed blocks had smaller copies.
- To settle in part 1: averages of the whole view with edits were off in that trial. The narrow blocks at the right and lower edge are
  suspected. Check: zoomed out, unsaved edits must look as they do after saving.

### Review of the tests

Asked by the user on 2026-12-14: "review the tests for usefulness and ensure they are meaningful with purpose; along with
performance improvements to reduce test runtimes and wait times." Done before part 3, on its own branch.

- Measure first: the time of each test, and of the whole run, on Windows and in the Linux container.
- Each test checks a behaviour or a failure mode that a user or a script would notice. Tests that repeat another, or whose
  assertions could not fail, are merged or removed; each removal is named in the results with its reason.
- Shorter waits: fixed numbers of frames and sleeps in the window tests become waits for a condition, and large synthetic files
  are made smaller where a smaller one checks the same, or are written once and shared.

### Results of the review of the tests

2026-12-14, branch `tests-review`:

- **Time:** the whole run on Windows took 28.8 s and takes 21.6 s now (20 tests side by side, as nextest chooses), with the same cases.
  Three tests that try many damaged or cut-short files, and the stops at every point of a computed result, took most of it: they now spread
  their cases over all processors (`test_files::in_parallel`). Showing a file in another coordinate system converted 45,000 points one by
  one (3.2 s); one call for all of them takes 0.28 s. The window tests wait for a condition everywhere; between frames they now sleep 15 ms
  instead of 5, which leaves processors to the tests beside them (30 ms was no faster). Fewer tests at once (`-j 8`, `-j 12`) was slower.
  In the Linux container all 551 pass in 12.3 s (not measured there before the review: a second checkout would build GDAL again).
- **A test that did not check its name:** "a damaged block is an error where it is needed and kept elsewhere" used a file of one piece,
  so nothing elsewhere could be kept. It uses a larger file now, edits a piece above the damage and saves it.
- **Merged** (554 tests before, 551 now): the two tests of a file without data, overviews made without asking into the test that
  replaces old ones, and a range and values that cannot be found. Removed: a calculation's check that a shown file is not replaced,
  which the export's test makes, the complex numbers in "whole numbers too large to compute with are refused", which another test checks
  with the place in the formula, and a line that moved a file nobody looked at afterwards.
- **Checks added where a test looked at less than its name says:** where a chart docks (left, right, below, floating), that `convert
  --bands 4,2` puts the bands in that order, and the width of what `--polygons` keeps.
- **Window tests split by panel:** the 2,600 lines in `app/tests.rs` are now `tests/map.rs`, `styling.rs`, `exporting.rs`,
  `analysing.rs` and `editing.rs`, with the helpers they share left in `tests.rs`.
- **Left as they are, on purpose:** the lists of invalid inputs that each expect an error (each is a different input), the tests of
  very large files in the window (overviews are made without asking only above 50 million pixels), and the test that stops a save
  at every moment (its 10 s are spread over all processors already).

### Results of editing, part 1

2026-12-14:

- Overviews with edits are those that GDAL builds from the edited pixels, to 1 for whole numbers and 0.001 for fractions, also with nodata
  values, masks and opacity. Classes stay classes.
- The averages that were off in the trial are right: zoomed out to 1:2, 1:4 and 1:8, unsaved edits look exactly as they do after saving. At
  sizes between, up to 3% of the pixels can be the one beside, since GDAL rounds positions at the borders of what has changed.
- Time and memory on Windows, 20 threads, with 20,000 x 20,000 heights (797 MB in Deflate tiles, and 263 MB of overviews beside them),
  opening and saving included. Other programs were running:

  | `edit` | Time | Most memory |
  |---|---|---|
  | `--pixel` | 2 s | 49 MB |
  | `--polygons`, 81 million pixels inside | 12 s | 593 MB |
  | `--everywhere`, to a new file | 37 s | 597 MB |
  | `--nodata` with `--replace-nodata` | 9 s | 544 MB |
  | `--unit` | 1 s | 33 MB |

- Saving writes only blocks that differ, so the others keep every bit, in JPEG files too. What the old blocks took stays in the file as
  unused space: it grew by 1.6 MB here, and does not shrink when edits make the pixels simpler. `convert` writes it compactly.
- A cloud-optimized file is written anew and stays one, with blocks of 512 pixels. With JPEG inside it is changed block by block and is
  not cloud-optimized any more, since writing it anew would cost detail everywhere. The command says so.
- A JPEG file without a way to mark missing data gets a mask, since JPEG would change a nodata value.
- A LERC file that allows small errors gets no new ones: changed blocks are stored exactly. GDAL has no public setting for that, so
  `raster.rs` calls a C++ function inside it by its compiled name. If a later GDAL changes it, the build fails.
- GDAL loses a new mask when the overviews get theirs in the same step. The file is closed in between.
- `info` shows names, units, scales and offsets of bands, and with `--json` the metadata.
- The program is 70.1 MB on Windows (0.8 MB more) and 72.9 MB on Linux, where all tests pass too.
- Put wrong on purpose in 49 places, the code passed the tests in 10 at first. The tests notice all of them now.

### Results of editing, part 3

2026-12-14:

- Fill, raise, multiply and smooth read each piece with a margin, so results do not depend on where pieces begin: fills are those of
  `GDALFillNodata` on the same pixels made gaps, also across pieces, and smoothing is that worked out pixel by pixel. A bug that this
  found before it was merged: the chosen pixels of a neighbouring piece counted as data for a fill. Put wrong on purpose in 21 places
  of the engine and the command, the tests noticed all of them in the end; at first 2 went unnoticed (the overviews of smoothed pixels,
  which the test that compares unsaved edits with saved ones cannot see, and `--only-gaps` alone).
- Time and memory on Windows, 20 threads, 20,000 x 20,000 heights in Float32 (1.1 GB in Deflate tiles, 300 round gaps, 261 MB of overviews
  beside them), to a new file, saving included. VS Code, Docker with its WSL stacks, Discord and Brave were running:

  | `edit` | Time | Most memory |
  |---|---|---|
  | `--pixel --smooth 5` | 1.8 s | 49 MB |
  | `--area` of 3,000 x 3,000 pixels `--fill` (1 million in the middle are farther than 1,000 pixels from data, and stay) | 7.3 s | 266 MB |
  | the same `--smooth 50` | 4.6 s | 211 MB |
  | `--everywhere --add 1` | 41 s | 628 MB |
  | `--everywhere --smooth 3` | 44 s | 629 MB |
  | `--everywhere --fill` (only gaps) | 28 s | 637 MB |
- The window: "They are:" in the panel "Edit" offers "Set to a value", "Set to no data", "Filled from around them", "Raised or lowered",
  "Multiplied" and "Smoothed", and "Change:" offers "A brush". While it is chosen the left button paints and the right or middle one
  moves the map; another tool, or closing the panel, puts it down. Strokes made while an edit runs wait for it. A brush of 1 paints the
  pixels its line passes through. Put wrong on purpose in 9 places of the window's code, the tests noticed all of them after one check
  that could never matter was removed.
- The real window on Windows: `check-window` paints a stroke with the brush (the map stays where it is) and fills a drawn square. A fill of
  a large area shows a cross of straight seams, as `GDALFillNodata` does without its smoothing passes: "Smoothed" afterwards softens it.
  On Linux the window opens and shows the file as on Windows; all 564 tests pass on Windows and in the Linux container.

### Results of editing, part 2

2026-12-14:

- The real window on Windows: `check-window` has a script, `edit.ps1`, that gives a pixel a value, takes the data out of a drawn
  outline, undoes and redoes it, saves with the old file kept and closes with an edit that is not saved, which asks. Only the edited
  pixels differ from the original afterwards (compared with rasterio), and the old file is the same to the byte. On Linux the window
  opens and shows the file as on Windows; the panel there is checked by the tests.
- Time and memory: the panel calls the engine measured in part 1, in a thread of its own, so the window stays responsive. The tests
  edit and save all 67 million pixels of a synthetic survey in the window.
- Saving waits until nothing else reads the file (an export, the map's own threads, which are told to let go), since Windows does not
  replace a file that is open. Closing the window waits for an edit or a save that is under way, but not for a file dialog.
- 554 tests pass on Windows, 549 of them also in the Linux container before the last 5 were added. The program is 70.3 MB on Windows and
  73.1 MB on Linux.
- Put wrong on purpose in 79 places, the code passed the tests in 42 at first; new tests and checks notice 27 of them now. Of the 15
  left, these change nothing that a test can see: the gate waking readers by a signal rather than by polling, forgetting the edits
  of another layer (only one layer of a file can have any), using a view after saving when the file alone would do, the text of a
  question that has no layers left. These need injected faults or exact timing to show: a failure while showing an edit after it
  was made, the file being opened by a reader in the moment between waiting and replacing it, a save that fails after the file was
  let go (the other layers are then read anew), a stop while the file dialog is open, a step that is stopped by the user, a step under
  way that counts as an edit for the other layers of its file, and stopping the step of a layer that is removed. Some small parts of the panel are not checked: the checkbox for pixels with the old
  nodata value staying as it was when the file changes, "Change what it says" while a step runs, and "Save the edits" in the
  question when only some of the layers can be saved.

### Results of smoothing what is filled

- Filling takes the nearest data in each quarter, as GDAL does, which leaves seams in large gaps. The bell curve of the edit "Smoothed" now
  can follow, on the filled pixels only: those with data count, and stay exactly as measured. The result does not depend on the pieces in which a
  file is worked on. Classes are refused.
- The radius begins at 10 pixels. On synthetic ground with a hole of 400 x 400 pixels, the largest step between neighbours was 7.92 m without
  smoothing, 0.89 m at radius 5, 0.46 m at 10, 0.23 m at 20 and 0.16 m at 50, where the ground itself has 0.68 m. Wider hardly helps, and
  from about 20 on it moves small fills (40 x 40) away from the true ground.
- GDAL's own smoothing (passes of 3 x 3 pixels) was not taken: it takes many passes to reach as far, and one radius is easier to choose.
- Of 17 deliberate mistakes the tests noticed 15 at first. A margin without the radius went unnoticed, in files and in edits: the gaps in the
  tests were filled from so near that it did not matter. Now both are noticed.
- Looked at in the real window on Windows (`edit.ps1`): the seams of a plain fill are sharp, and soft with a radius of 10.

## Done: analysis

**Goal:** compute something from rasters: numbers, charts, new rasters and lines. Each tool is in the window and is also a command.

**Decided by the user, 2026-12-14:**

- **Charts:** a new panel, "Chart", below the map and above the status bar. It can float or be closed. Panels learn to dock at the
  bottom.
- **Missing values in formulas:** any missing value makes the result missing, as in QGIS, also for `min`, `max`, `AND` and `OR`. The
  branch of `if()` that is not taken does not count. `ifmissing(B, 0)` replaces missing values on purpose.
- **Volumes:** against a typed level, a base found from the heights along the drawn outline (a tilted plane, the lowest or the
  mean), or a second raster.
- **Contours:** GeoJSON, Shapefile and DXF. GeoPackage waits for vector layers.

**Agreed with the plan:**

- One panel, "Analyse", opened with "Analyse" in a layer's "..." menu in the Layers panel. It docks on the right at first, like Export,
  and has the choice of the tool at its top. The rasters that it makes are files that become layers. Numbers show in "Results".
- Values are those that a click on the map shows, with the scale and offset of the band applied. Division by zero, and roots and
  logarithms of negative numbers, give no data.
- Areas, slopes and volumes are in metres on the ground, not in units of the map.
- The terrain tools are our own, from the code of the relief style. GDAL is the reference in the tests.
- Our own code draws the charts. A formula has no live preview on the map.

**Build, in four parts, each merged when tested:**

1. Charts and numbers: the panels "Chart" and "Analyse", histogram, profile, and unique values with counts and areas. Commands:
   `stats --histogram` and `--values`, `profile`.
2. Calculator, reclassify and removing small patches. Commands: `calculate`, `reclassify`, `sieve`. They share the path of `convert`
   (`compute.rs`), which gets one step between reading and storing.
3. Terrain and contours: slope, aspect, hillshade, ruggedness, roughness, topographic position, colour relief. Commands: `terrain`,
   `colours`, `contours`.
4. Zones and volumes. Commands: `zones`, `volume`.

**What can go wrong** (each row gets a test that makes it happen):

| What | What happens |
|---|---|
| A formula is wrong, huge, deeply nested, or names a band or layer that is not there | An error that shows the place. Nothing is written |
| The files of a formula do not overlap, or the result holds no data | An error that says so |
| A result does not fit the chosen kind of number | As in `convert`: refused and counted, unless cut off or stretched |
| A contour interval would give millions of lines | The number of levels is limited before starting. Stopping works, and no half file stays |
| Writing fails halfway, also between the files of a Shapefile | The old result stays, or an error names what is incomplete |
| Contours or patches need more memory than there is | Measured on a large noisy surface first. A limit with a clear message if needed |
| A line or an outline leaves the raster or crosses gaps | The chart has gaps, and a volume says how much of the area has no data |
| A base cannot be found: too few heights along the outline, or all in a line | An error, not a wrong plane |
| Zones are lines, have no coordinate system, or have too many values | An error that names the file and the reason |
| A block is damaged | An error that names the file, and no result |

### Results of analysis, part 1

2026-12-14:

- Histograms match numpy, distances along a line and the ground that pixels cover match pyproj (areas within 0.01%, from degrees,
  Web Mercator, around the pole and with pixels of 5 cm), and a profile has the values that a click shows.
- Time and memory on Windows, 20 threads, with 20,000 x 20,000 pixels in Deflate tiles. Other programs and a build were running:

  | Task | Time | Most memory |
  |---|---|---|
  | `stats` of heights (32-bit fractions), to compare | 9 s | 569 MB |
  | The same with a histogram of 256 steps | 15 s | 569 MB |
  | Count 12 values of 8 bits | 9 s | 449 MB |
  | Count all heights, rounded to centimetres | 17 s | 570 MB |
  | A profile from corner to corner, 20,000 places | 0.2 s | 91 MB |

- The chart of a large raster uses some of its pixels, and says so. The commands count all of them.
- The window shows what the values stand for, with the scale and the offset of the band. The commands `stats` and `validate` speak of
  what the file stores, as before.
- Layers in one profile share the axis. Their units show beside the pointer when they are not the same.

### Results of analysis, part 2

2026-12-14:

- 504 random formulas were worked out by the program and by numpy: 476 gave the same, 24 were refused because numpy has no value
  there either, or one too large, and 4 differ in one pixel each. All 4 use `atan2`, where the sign of a zero may decide (not looked
  into further). Files with other pixels match `gdalwarp` within 0.1, since GDAL rounds places to an eighth of a pixel. Removed
  patches match a slow and simple search in the tests.
- Time and memory on Windows, 20 threads, with 20,000 x 20,000 pixels in Deflate tiles. Other programs were running:

  | Task | Time | Most memory |
  |---|---|---|
  | `convert` to 64-bit fractions, to compare | 43 s | 768 MB |
  | `calculate "A-B"` | 43 s | 875 MB |
  | `calculate "if(A>B+1.1,sqrt(A)*sin(B),ifmissing(A,0)^2)"` | 45 s | 874 MB |
  | `reclassify` heights into 3 classes | 19 s | 821 MB |
  | `sieve` classes with 5% specks | 55 s | 1.1 GB |
  | `sieve` close to the limit of 80 million patches | 56 s | 3.0 GB |
  | `sieve` beyond the limit: refused | 7 s | 589 MB |

- GDAL's sieve takes memory for every patch and fails badly when there is none left, so the patches are counted first.
- In the window a formula calls layers by their names. Two with the same name become "dem" and "dem (2)". A layer that the formula
  does not use is not opened, so a damaged one spoils nothing.
- The panel "Chart" closes with tools that have none.

### Results of analysis, part 3

2026-12-14:

- Slope, aspect, hillshade, ruggedness, roughness and position match `gdaldem` inside the raster, within the tolerances in the tests. At
  the edges and beside gaps, where `gdaldem` gives nothing by default, the ground is taken to go on as on the other side.
- Contours cross the pixels where GDAL's do, and GDAL's where ours do. On pure noise every crossing is used exactly once. The lines are
  traced by our own code: GDAL's looks through every open line of a height for each piece it adds (read in its source; how much
  slower that is has not been measured).
- Time and memory on Windows, 20 threads, with 20,000 x 20,000 pixels in Deflate tiles. Other programs were running:

  | Task | Time | Most memory | Result |
  |---|---|---|---|
  | `terrain slope` | 27 s | 829 MB | 1.3 GB |
  | `terrain hillshade` | 16 s | 796 MB | 395 MB |
  | `terrain ruggedness` | 23 s | 826 MB | 1.3 GB |
  | `colours` | 40 s | 1.0 GB | 120 MB |
  | `contours`, smooth ground, Shapefile | 21 s | 644 MB | 242 MB |
  | The same as DXF | 19 s | 641 MB | 372 MB |
  | The same as GeoJSON | 84 s | 644 MB | 325 MB |
  | `contours`, rough surface, Shapefile | 124 s | 751 MB | 2.9 GB |
  | `contours`, pure noise, Shapefile: refused at 4 GB, its largest size | 167 s | 295 MB | none |

- GDAL hands each number of a DXF file to Windows on its own, which took 278 s instead of 19 s. So GDAL writes the frame of a drawing (header,
  layers, units), and our code the lines in it. Rings are closed ones in DXF. GDAL reads every file back and counts the lines.
- Most of the time for GeoJSON goes into GDAL's writing and reading. It is left to GDAL, which also splits lines at 180 degrees.
- The lines of a Shapefile get their names together, the `.shp` last. If one cannot be put in place, the old files come back.
- Writing DXF files makes the program half a megabyte larger: 69.3 MB on Windows.
- After a Shapefile, GeoJSON or DXF file is written, it is read back and its lines are counted. Nothing in the tests makes GDAL lose a
  line, so only that this check passes is tested, not that it fails.
- The window cannot show contours yet, so it says how many it wrote. That comes with vector layers.

### Results of analysis, part 4

2026-12-14:

- Pixels, mean, standard deviation, lowest, highest and sum in three wavy outlines are those of rasterio 1.5.2 and numpy. Areas and
  volumes are larger than theirs by as much as the ground is larger than its map: 0.08% there.
- Volumes of cones, pits and blocks are those of geometry to 0.1%, on level ground and on a slope, and from heights in feet.
- Time and memory on Windows, 20 threads, with 20,000 x 20,000 pixels in Deflate tiles. Other programs were running:

  | Task | Time | Most memory |
  |---|---|---|
  | `zones`, 10,000 polygons | 9 s | 621 MB |
  | `zones`, one outline with 50,000 corners | 8 s | 624 MB |
  | `zones`, the classes of another file | 13 s | 674 MB |
  | `volume --level` | 8 s | 610 MB |
  | `volume --against` another surface | 15 s | 668 MB |
  | `volume --base plane`, one outline that winds along 10 million pixels | 13 s | 1.2 GB |
  | `volume --base plane`, 10,000 outlines | 16 s | 1.2 GB |

- A base from an outline reads the file twice: first the heights along the outline, then those inside. All outlines together may be
  10 million pixels long.
- A pixel belongs to an outline when its middle lies inside, as everywhere in the program. Counting cut pixels by their share would
  need GEOS, or our own code for it.
- Put wrong on purpose in 41 places, the code passed the tests in 20 at first. The tests notice all of them now, except one that
  changes no result.

### Checked before planning

On 2026-12-14:

- QGIS 4.4.0 (its source): every function of two values gives no data when one is missing, `if()` looks only at the branch that is
  taken, and division by zero gives no data. Its volume tool knows only a fixed level and multiplies by the size of a pixel in units of
  the map.
- GDAL 3.13.4 (its source): GeoJSON and Shapefile are always built in, DXF has to be switched on and needs no library. It writes the
  height of a line and no coordinate system. `GDALSieveFilter` works on whole numbers of 64 bits.
- `GDALContourGenerateEx`, `GDALSieveFilter` and `GDALDEMProcessing` are in `gdal-sys` 0.12.0.

## Done: convert and process files

**Goal:** make a new file from one or several others: another area, coordinate system, pixel size, set of bands, kind of
number or way of storing. Each tool is in the window and is also a command.

**Decided by the user, 2026-12-13:**

- **Window:** one form, "Export", opened with "Export" in a layer's "..." menu in the Layers panel. It is a panel that docks
  on the right at first, like Style. Everything starts as "same as the file", and all changes happen in one go.
- **Datum grids:** the common ones are built into the program: USA, Canada, Britain, France, Spain, Germany, New Zealand and
  the older Australian datums. Elsewhere the program says how accurate a result is. This needs a trial first: ask the
  user again if it fails.
- **Compression that loses detail:** offered and clearly marked, JPEG with a quality for photos and rounding to a chosen step
  for heights (LERC). Deflate stays the default.

**Build, in three parts, each merged when tested:**

Part 1, export (done):

1. One job in the core library that clips, reprojects, resizes, picks and reorders bands, and changes the kind of number,
   so that pixels are resampled once. `convert` gets the same options, and works as today without them.
2. Area: the whole file, what the map shows, a rectangle or polygon drawn on the map, typed limits, or the polygons of a
   GeoJSON or Shapefile. Outside a polygon there is no data: the file's nodata value, or else a mask.
3. Resampling: nearest for palettes and for bands that hold classes, bilinear for others, and the average when pixels become
   larger. It can be changed.
4. Kind of number: values that do not fit are an error that says how many there are, unless the user asks for them to be
   cut off or for a range to be stretched over the new kind.
5. JPEG and LERC. JPEG cannot hold an opacity band, so transparency goes into a mask without loss.
6. The form shows the size of the result before it starts. Progress, a stop button, and the result added as a layer.

Part 2, coordinates (done):

1. Trial: PROJ can embed grids from a folder (`EMBED_RESOURCE_DIRECTORY`), but reads these files only with libtiff, which our
   build of it leaves out. Try that, and the older grid formats that need no libtiff.
2. The grids, with their licences checked and their notices among the third-party ones.
3. The form, the command and `info --json` say how accurate a conversion is, and when a grid that is missing would do better.

Part 3, more tools and formats (done):

1. Commands `merge` (several files into one, later ones on top), `stack` (files as bands), `fill` (gaps without data, up to a
   distance) and `overviews`, and the same in the window. In the window, merging follows the order of the layers.
2. Opening PNG, JPEG, ERDAS Imagine and ASCII grid files, each measured for the size it adds and tried with damaged files.
   Only these and GeoTIFF are ever opened.

**How a result is checked** before it takes its name: where nothing is resampled or rounded, every pixel is compared with the
source, as today. With LERC every pixel must lie within the chosen step. Otherwise every block is read back, and size,
position, coordinate system, kinds of numbers and nodata must be what was asked for. Tests compare with GDAL's own tools.

**What can go wrong:**

| What | What happens |
|---|---|
| The disk is full, the folder cannot be written, the program is stopped or killed | As for `convert` today: the old result stays, and no half file has its name |
| The area lies outside the file, or is empty | An error before anything is written |
| A tiny pixel size or a faraway coordinate system asks for a huge result | The form shows the size. More than fits on the disk, or than TIFF can hold, is an error before writing |
| A polygon file is damaged, huge, has no coordinate system, or holds lines or points | An error that names the file and what is wrong. Its size and number of corners are limited |
| A polygon crosses itself | What lies inside an odd number of times is kept, as in most drawing programs. GEOS is not needed for that |
| Part of the area cannot be shown in the new coordinate system | Those pixels hold no data. If none can, it is an error |
| A value equals the nodata value after changing the kind of number | It is moved to the nearest other value, so that the pixel does not vanish |
| Files to merge differ in bands, kind of number or coordinate system | Coordinate systems are converted. Other differences are an error that names the file |
| A source is damaged, found halfway | An error that names it, and no result |
| The result is a source, or a file that a layer shows | A source is always refused. For another layer's file the message says which |

Each row gets a test that makes it happen.

### Results of convert, part 1

2026-12-13:

- Where pixels keep their values (a copy, an area, other bands) GDAL copies them and every pixel is compared. Everything else is
  computed by our own loop over parts of the file, from a virtual raster in which GDAL resamples. It gives the same pixels as
  `gdalwarp` for polygons, Web Mercator, new pixel sizes and the kinds of resampling that were compared.
- Time and memory for 20,000 x 20,000 pixels of Float32 (933 MB with Deflate), 20 threads, reading the result back included. Other
  programs were running:

  | Conversion | Time | Most memory |
  |---|---|---|
  | Copy | 20 s | 616 MB |
  | Web Mercator | 24 s | 816 MB |
  | Web Mercator, cloud-optimized | 42 s | 797 MB |
  | Pixels 4 times as wide | 13 s | 762 MB |
  | Int16 | 14 s | 695 MB |
  | LERC, to 0.01 | 13 s | 714 MB |
  | Inside a polygon | 12 s | 726 MB |

  GDAL 3.12.2 from rasterio takes 13 s for Web Mercator, without reading the result back.
- GDAL's warping ignores a mask beside a nodata value, so the mask is given to it as a band of opacity. A file with both a mask and
  an opacity band is refused on a new grid.
- A file that is placed by control points can be copied, but not given a new grid.
- A compressed copy with the same pixels starts even when the disk may be too small, since its size is not known. If the disk
  fills up, the export fails and leaves nothing behind.

Not checked: the Export panel and its dialogs in a real window on Linux.

### Results of convert, part 2

2026-12-13:

- The grids are in the program, which grows from 52 to 67 MB on Windows. PROJ is built here now, as part of `gdal-src`, since
  `proj-sys` cannot embed grids. It reads them with the libtiff that is part of GDAL. The older grid formats, which need no
  libtiff, would take 29 MB instead of 15.
- In the trial, 23 conversions in all eight countries gave the positions of pyproj 3.8.0 with the same grids, to 0.1 mm.
- **PROJ uses the wrong country's grid near the borders of the USA.** It chooses by the rectangle around a method's area and its
  stated accuracy. For NAD27 to WGS 84 the Canadian grid is chosen down to 40 degrees north: New York is 7.9 m off, Boston 6.1 m,
  Chicago 6.0 m. For NAD83 the American one is chosen in southern Canada: Toronto is 1.5 m off. A Cuban method reaches
  up to Miami, 5.5 m off. Any program with these grids and PROJ's own choice does the same.
- Corrected in the build (`border.rs`, `border.sql`): the American grids have no values in Canada, except where a place in the USA
  needs them, and come first elsewhere. Checked at 28,104 places in both countries against each country's own grid:

  | NAD27 to | Places | More than 1 m off before | Now |
  |---|---|---|---|
  | WGS 84 | USA, 12,185 | 1,849 | 0 |
  | WGS 84 | Canada, 15,919 | 0 | 70 |
  | NAD83 | USA, 12,185 | 0 | 0 |
  | NAD83 | Canada, 15,919 | 2,180 | 70 |

  The 70 are at most 56 km from the border, half of them within 12 km. 56 lie beside Alaska, where the two grids differ by up to
  28 m.
- Left out: the grid for AGD84 in Australia, 5.9 MB for 0.1 to 0.5 m. The program names it when such a file is converted to GDA94.
- The accuracy is what the EPSG register says about the method that PROJ uses in the middle of the result, 1.9 m instead of
  its 5.0 m for NAD27 to WGS 84 in the USA. A grid that is missing is named when it would make the result more than twice as
  accurate.
- Converting back from NAD83 or WGS 84 is up to 9 m off at a few places in Alaska: the American method itself jumps between
  neighbouring nodes there. PROJ without changes does the same.
- A test crashed at its end in half of its runs, because a thread was still reading while the global data of GDAL and PROJ was
  taken away. The window now ends the program without that step. The real window did not crash when it was closed 60 times at
  different moments, before that change, nor 32 times after it.

### Results of convert, part 3

2026-12-13:

- Merge, stack, fill and convert share one path: every source is put on the grid of the result and read in parts. A merge in another
  coordinate system matches `gdalwarp`, and filled gaps match `GDALFillNodata`.
- Time and memory on Windows, 20 threads, reading the result back included. The tiles have 15,000 x 15,000 pixels with 3 bands of 8
  bits. Other programs were running:

  | Task | Time | Most memory |
  |---|---|---|
  | Merge 4 tiles to 29,500 x 29,500 pixels | 60 s | 849 MB |
  | The same in Web Mercator | 116 s | 946 MB |
  | Merge 2 tiles with pixels 4 times as wide | 15 s | 895 MB |
  | Stack 2 tiles to 6 bands | 32 s | 806 MB |
  | Merge 2 tiles that leave half of the area empty | 48 s | 854 MB |
  | Fill gaps in that result up to 20 pixels | 56 s | 895 MB |
  | Fill gaps in that result up to 1000 pixels | 144 s | 1,196 MB |

- The program grows by 0.9 MB on Windows, the new tools included. The compiled code of the readers: JPEG 0.60 MB (in part there
  already, for GeoTIFF files with JPEG inside), Imagine 0.38, PNG 0.33, ASCII grid 0.06.
- GDAL 3.13.4 brings libpng 1.6.43, which has known security holes. The build puts libpng 1.6.59 (2026-09-29) in its place.
  GDAL's development branch had 1.6.58.
- **Faults found in GDAL's readers with damaged files,** repaired in our build (`repair_readers` in `crates/gdal-src/build.rs`). Both
  are also in GDAL's development branch, seen on 2026-12-13, and are not reported yet:
  - An ASCII grid that is cut short hangs the program: each line takes twice as long as the one before.
  - An Imagine file whose list of blocks is damaged is read from memory that was never filled, so each run gives something else. An
    uncompressed block beyond the end of the file is passed off as zeros.
- A file that the system refuses to open (no permission, kept by another program, too many open files) was called the wrong kind of
  file. Now the message says what the system says.
- On Linux and macOS the program raises its own limit of open files, since a merge keeps all sources open: 60 files merge where
  the limit was 40.

Open points:

- The pixels of a merge are not compared with the sources, also where nothing is resampled: only the blocks are read back. The
  checksum in each Deflate block finds what went wrong while writing.
- Reporting the two faults to GDAL: not now (the user, 2026-12-14). A third one, in its threads, was found on 2026-12-15 (see "Done").
- A file with gaps that names no nodata value cannot be filled, and no command gives it one. That comes with editing.
- ASCII grids: whole numbers of 2^31 or more are read as 32 bits, and text that is no number is read as 0.
- Large PNG and JPEG files show slowly until their overviews are built.

### Checked before planning

On 2026-12-13:

- Without a grid, old datums are off by metres, with it by about one. Moved by the grid, measured with PROJ 9.8.1: NAD27 5.1 m
  in Ohio and 0.5 m in Kansas, NZGD49 3.4 m, OSGB36 2.0 m, NTF 0.8 m, ED50 in Spain 0.4 m, DHDN 0.2 m, AGD66 0.2 m. WGS 84
  needs none.
- The grids at cdn.proj.org: 462 files with 910 MB. The chosen ones have about 14 MB: Canada 7.8, Britain 3.0, AGD66 2.4, and
  0.5 or less each for the others. Left out: GDA94 to GDA2020 with 27 MB.
- JPEG and LERC are compiled in. On the committed pieces of the Aukerman survey (512 x 512 pixels): the photo has 414 KB with
  Deflate, 67 KB as JPEG 90 (1.9 of 255 levels off on average), 39 KB as JPEG 75 and 26 KB as WebP 75. The surface has 386 KB
  with Deflate, 239 KB rounded to 1 mm and 130 KB rounded to 1 cm.
- GDAL's functions for warping, translating, building a virtual raster and filling gaps are in `gdal-sys` 0.12.0. The drivers
  for GeoJSON and Shapefile are in our build, those for PNG, JPEG, ERDAS Imagine and ASCII grid are switched off.
- Clipping to a polygon with GDAL uses GEOS only to check that the polygon is valid (read in `gdalwarp_lib.cpp`). The engine
  already knows whether a drawn polygon crosses itself (`ruler.rs`).

## Done: a new name

**Asked for by the user, 2026-12-13:** change the name "geotiffication" to "geotiffy", the repository included. It can be said
"geo-tiffy", as in friendly to GeoTIFF, or "geotiff-eye" (-fy), as in making GeoTIFF easy. Both are right.

**Decided by the user, 2026-12-14:** right after convert, before Analysis, and Claude renames the repository on GitHub.

**Is the name free?** Checked on 2026-12-14: nothing has it on crates.io, PyPI, npm, Homebrew, conda-forge, Docker Hub, Debian or
winget, no repository or user on GitHub, and the domains .com, .org, .io, .dev, .app and .net are not in DNS. A web search
found no program or trademark of that name. The nearest are small sample apps called "Geotify", and
[Geoapify](https://trademarks.justia.com/991/79/geoapify-99179760.html), a service for maps and addresses. The registers of
trademarks (USPTO, EUIPO) were not searched.

**What has the new name:** the program and its window, the packages `geotiffy` and `geotiffy-core`, the folder `crates/geotiffy`,
unfinished and temporary files, the docs, the skill `check-window`, the build container and its volume, and the repository.
GitHub redirects the old address until a new repository takes the old name.

**Style files** carry the mark `geotiffy_style`. The old one, `geotiffication_style`, is still read, and saving writes the new one.

The folder on the computer has the new name too (2026-12-14).

## Done: styling

**Goal:** choose how the values of a layer become colours, see the change at once, and keep it.

**Decided by the user, 2026-12-13:**

- **Where:** a third panel, "Style", opened with "Style" in a layer's menu in the Layers panel. It starts docked on the right,
  floats and docks like the others, and can be closed.
- **First look of a file with one band:** grey, from the value that 2% of the pixels lie below to the one that 98% do.
- **Keeping a style:** only when the user saves it. A button in the Style panel writes it beside the raster
  (`map.tif.style.json`), and the file opens with it from then on. A style can also be saved elsewhere and loaded for
  another layer.

**Build, in three parts, each merged when tested:**

Part 1, colours and ranges (done):

1. The style belongs to the layer in the core library and replaces `Look`. Every drawing follows it: the window, the saved
   picture and later the command.
2. Kinds: three bands as red, green and blue; one band in grey; one band with a colour ramp, also reversed; the file's own
   palette.
3. Ranges, for each band: lowest to highest, percentiles (2 and 98 at first), mean and standard deviations, or typed in, each
   from the whole file or from the current view. In a large file they come from overviews or samples, and the panel says
   that they are estimates.
4. First look: the palette when the file has one; colour when it has red, green and blue bands by their roles, or else three
   bands or more, with 8-bit values as they are and others from 2% to 98%; otherwise the first band in grey.
5. The Style panel, and a legend under each layer in the Layers panel.

Part 2, classes and relief (done):

1. Classes with equal steps or equal numbers of pixels, whose limits, colours and names can be changed.
2. Unique values, each with a colour and a name. The number of them is limited.
3. Hillshade, alone or over a colour ramp: direction and height of the light, and exaggeration. It is computed in the pixels
   of the raster, with a margin around each tile so that no seams show, and with the size of a pixel in metres.

Part 3, finishing (done):

1. Brightness, contrast, gamma and saturation. Smoothing (nearest, bilinear, cubic). Extra values shown as transparent.
2. Copy a style to another layer, save it, load it, and go back to the first look.
3. A command, `picture <file> <result.png>`, with `--style`.

**What can go wrong:**

| What | What happens |
|---|---|
| A style file is damaged, huge, or of a later version | The raster opens in its first look, and the layer says why. The size of the file and its lists are limited before they are read |
| A style names a band that the file does not have | It is not applied, and a message says which band |
| The style cannot be written beside the raster | A message. The style stays on the layer, and can be saved elsewhere |
| A style file exists already | It is replaced through `new_file.rs`, so a failed write leaves the old one |
| A band holds no data, one single value, or complex numbers | The layer says so. Nothing is divided by zero |
| A typed range has its ends swapped, or is not a number | The field says so, and the last good range stays |
| A block is damaged while a range or classes are computed | They come from what can be read, as today |
| A style changes while tiles are being drawn | Old tiles show until the new ones are ready, and never replace them |

Each row gets a test that makes it happen.

### Results of styling, part 1

Passed on Windows and Linux, 2026-12-13.

- Ranges by percentiles, extremes and standard deviations match numpy, on generated files and on the drone survey's heights.
- A changed style is drawn without opening the file again: 3 to 5 ms for each tile on one thread. While a slider is dragged,
  tiles in the styles between are shown too.
- A file of 10,000 x 10,000 pixels with four 16-bit bands and no overviews gets its first style in 0.2 s. Rasters up to 4
  million pixels are read whole for a range, larger ones are estimated, and the panel says so.
- Grey is the first of 16 ramps and not a kind of its own. For differences and for heights around the sea a button puts 0 in
  the middle.
- When nearly all pixels have the same value, percentiles would hide the others. Then the lowest and highest values are used.
- A range from the current view stays while the map moves, until the user asks for it again. Otherwise every move would change
  the colours and draw everything anew.
- Of complex numbers only the real part is shown, and the panel says so.
- Found on the way: a panel that moved to the other side was drawn twice in one frame. Fixed.

Not checked: the Style panel in a real window on Linux.

### Results of styling, part 2

Passed on Windows and Linux, 2026-12-13.

- The outermost classes are open, so every pixel with data belongs to one. To leave some out, a class gets a see-through
  colour. There are at most 64 classes.
- Limits match numpy (`linspace`, `percentile`) on the drone survey's heights. Classes of equal size have fewer limits than
  asked for when many pixels share one value, and the panel says so.
- Unique values are looked for in the pixels themselves, never in overviews. At most 1000 are listed, the most common ones,
  and every other value shares one colour. In a file of more than 4 million pixels they come from samples, so rare values can
  be missing: the panel says so, and a value can be added by hand.
- Overviews that the program makes no longer average a single band of whole numbers with at most 40 different values, since
  the mean of two classes is a third one. Overviews made elsewhere by averaging still show such values at the edges of areas.
- The relief matches GDAL's own hillshade to 1.5 of 255 levels, also in degrees with GDAL told the scale. The size of a pixel
  is measured on the ellipsoid for each row, so maps in degrees and in Mercator's projection need no scale from the user.
  Heights in feet are known by the unit that the band names.
- Shading takes 3 ms for each tile of 256 x 256 pixels on one thread, classes 0.6 ms and unique values 1.3 ms. Finding the
  values of a file of 10,000 x 10,000 pixels takes 0.2 s.
- Over a ramp, slopes in full light or shadow keep a third of their colour or more, since black and white ones cannot be read.

Not checked: the Style panel in a real window on Linux, and dragging the fields with a real mouse.

### Results of styling, part 3

Passed on Windows and Linux, 2026-12-13.

- A hidden value counts as no data: it is not drawn, and ranges, classes and relief leave it out. In colour, a pixel is
  hidden when every band that is shown holds a hidden value. A style hides at most 100 values or ranges of them.
- Smoothing works on the colours, not on the values, and without seams between tiles. A tile of 256 x 256 pixels takes 4 to
  7 ms with it on one thread, against 1.5 to 5 ms without.
- A style file is JSON with a version, at most 4 MB. What the program does not know in it is refused rather than ignored, since
  the layer would look different without a word. A damaged one beside a file never keeps the file from opening.
- The command `picture` fails on such a style instead, since a script would not notice a picture in another one.
- `serde` 1.0.230 is now a direct dependency. It came with `serde_json` before. Checked 2026-12-13: released 2026-12-08,
  MIT or Apache-2.0, maintained.
- The real window on Windows saved a style beside the file and elsewhere, and loaded it again, through the system's dialogs.
  When a name is typed without an ending, Windows makes it `name.json`, elsewhere the program makes it `name.style.json`.

Not checked: the Style panel and its dialogs in a real window on Linux, and dragging the sliders with a real mouse.

### Checked before planning

On 2026-12-13:

- Today a palette and 16-bit colour both show as grey, and colour always takes the first three bands, whatever their roles
  (`picture.rs`).
- Drawing a tile again takes 5 to 6 ms with one Float32 band and 7 to 8 ms with three 8-bit bands, on one thread (Deflate,
  files of 3072 x 3072 pixels). So a changed style can be drawn from the file again, and values need no memory of their own.
- viridis, magma, inferno and plasma are under CC0 (the licence file in `BIDS/colormap`). Crameri's Scientific colour maps
  9.0.0 (2026-11-18) are under MIT (Zenodo's record) and have ramps for heights, for differences around a middle, and for
  directions. Their values go into the program as tables, with their notice among the third-party ones. ColorBrewer is not
  needed.
- QGIS 4.4.0 opens one band in grey from lowest to highest, 8-bit colour as it is, and other colour from 2% to 98% (read in
  its source).
- `serde_json`, used by the command line already, reads and writes the style file.

## Done: proof of the stack

**Goal:** show that the recommended stack delivers the one-file promise, or find out cheaply that it does not.

**Build:** a Cargo workspace with a core library and one program. `geotiffy info <file>` prints size, bands,
type, CRS and bounds. `geotiffy view <file>` opens a window that shows it. With no arguments (as when
double-clicked) the window opens empty and accepts a dropped file.

**Passes when, on both Windows and Linux:**

- It runs on a clean machine or container with no GDAL, no PROJ and no data files beside it.
- It reprojects a known point from EPSG:4326 to a UTM zone and matches PROJ, which proves `proj.db` is embedded.
- It reads a generated tiled GeoTIFF for each of Deflate, LZW and ZSTD.
- It shows that raster in a window, and the same program works as a CLI in PowerShell and bash, exit codes included.
- A truncated file and one with absurd dimensions give an error message, not a crash.
- Size, clean build time and incremental build time are measured and recorded here.

**If it fails:** try the pure Rust alternative against the same list before reconsidering Go.

**Order of work** (each step can stop the phase early):

1. Build GDAL on Windows with only the GeoTIFF driver and its codecs. Print the GDAL version and reproject one point.
   This is the riskiest step, so it comes first.
2. The same in the Linux container, then run the result in a bare container.
3. `info`, with the codec and malformed-file tests.
4. The window, then console behaviour on Windows. Candidates to try: a console program that detaches its console, a
   windowed program that attaches to its parent's, and the manifest setting for console allocation.
5. Measure, record, decide go or no-go with the user.

**Layout:** `crates/core` (the engine; no GDAL types in its public API, so the engine can be replaced) and
`crates/geotiffy` (the program: CLI and app).

**Decided 2026-12-12:**

- Oldest Linux: glibc 2.34 (RHEL and AlmaLinux 9, Ubuntu 22.04, Debian 12 and newer).
- Linux builds run in an AlmaLinux 9 container (security updates until May 2032, against about June 2027 for Ubuntu
  22.04). The finished program is opened in WSL to check the window; WSL already has the graphics libraries.
- The editor recommends `rust-analyzer` and CodeLLDB (debugging).

**Tools, vetted 2026-12-12:**

| Tool | Version, date | Use |
|---|---|---|
| `cargo-deny` | 0.22.3, 2026-12-03 | Fails on a dependency with a security advisory or an unwanted licence |
| `cargo-nextest` | 0.9.152, 2026-11-13 | Runs each test in its own process with a timeout, so a crash in GDAL's C++ fails one test, not the run |
| `rasterio` | 1.5.2, 2026-09-30 | An independent GDAL to check results against. Run through `uv`, never shipped |

Left out: `sccache` (until build times are measured), `cargo-audit` (`cargo-deny` covers it) and the Even Better TOML
extension (last published 2024-12).

**Step 1 results (Windows, 2026-12-12): passed.**

- One 33 MB program with GDAL 3.13.1 and PROJ inside. It needs only DLLs that come with Windows.
- EPSG:4326 to EPSG:32631 matches PROJ 9.8.1 (pyproj) within a millimetre, also with every `proj.db` on the disk hidden.
- Clean release build: 4 min 11 s on 20 threads. After a change to our code: under 3 s.
- The C++ runtime has to be static on both sides: `.cargo/config.toml` for Rust, `cmake/toolchain.cmake` for the C
  and C++ libraries.

**Where GDAL comes from (decided 2026-12-12):** the released `gdal` 0.19.0, with a `gdal-src` of our own patched in
(`crates/gdal-src`). It builds GDAL's official release archive, which `cargo xtask fetch` downloads and checks. The first
try, a pinned commit of `gdal`, could not be fetched on Windows without Git's `core.longpaths`, had no ZSTD, and lacked
the fixes for corrupted GeoTIFFs in GDAL 3.13.2 to 3.13.4.

**Step 2 results (Windows and Linux, 2026-12-12): passed.**

| | Windows | Linux |
|---|---|---|
| Program size | 33 MB | 20 MB |
| Clean release build, 20 threads | 4 min 26 s | 2 min 46 s |
| Needs from the system | Windows' own DLLs | glibc 2.34, `libgcc_s` |

- The Linux program is built on AlmaLinux 9 and runs in bare AlmaLinux 9 and Ubuntu 24.04 containers with no network.
- GDAL reports LZW, Deflate, PackBits, JPEG, ZSTD and LERC. Reading files in them is tested in step 3.
- PROJ and GDAL use only their embedded data. A broken `proj.db` named by `PROJ_DATA`, or lying in the current folder, is
  ignored (tested).

**Step 3 results (Windows and Linux, 2026-12-12): passed.**

- `geotiffy info <file>` describes a file. Exit codes: 0 for success, 1 for a failure, 2 for a wrong command line.
- Every pixel reads back exactly in all eight lossless compressions, and files written by rasterio (GDAL 3.12.2) are
  described correctly.
- Damaged and truncated files give one error line: no crash and no hang in about 9,000 damaged variants, the slowest
  0.6 s. A file claiming 2,000,000,000 pixels a side is refused before memory is reserved.
- Not supported by this build: WebP, LZMA and JPEG XL compression, each of which needs one more library. Such a file
  gives an error that names the codec (seen with WebP). Decide with the user when planning the convert phase.

**Step 4 results (Windows 11 and WSL, 2026-12-12): passed.**

- `view <file>` and the empty window work, and closing them gives exit code 0. Files are read on their own thread.
- Windows: no console appears when the program is started from the desktop, and commands still print and return exit codes
  in a terminal. `windows.manifest` does this on Windows 11 24H2 and later. Earlier versions use a fallback in
  `console.rs`, which has not been tried on such a system.
- **The first version crashed on start, inside AMD's OpenGL driver**, with every automated test passing. egui starts all
  graphics systems by default; each works alone on that laptop, together they crash. On Windows only DirectX 12 is used
  now. The skill `.claude/skills/check-window` repeats the check of the real window.
- Linux: without a display, `view` gives one error line and exit code 1.

**Final measurements, with the app (20 threads):**

| | Windows | Linux |
|---|---|---|
| Program size | 49 MB | 53 MB |
| Clean release build | 6 min 15 s | 3 min 46 s |
| Build after a change to our code | under 4 s | not measured |
| Window open | 0.7 s | not measured |

Not checked: a Windows machine without developer tools (only the list of system DLLs was), Linux desktops other than
WSL, and dropping a file with a real mouse (the test does it inside the program).

Still open:

- The program carries egui's fonts and other libraries whose notices must ship with it (packaging).
- PROJ can no longer read datum grids from disk, so conversions that need one (such as NAD27) can be less
  accurate. Decided 2026-12-13: the common ones are built in ([plan](#done-convert-and-process-files)).
- Error messages inside the program hold source paths from the build machine. Release builds must not run in a folder
  with a personal name (packaging).

**Windows tools checked 2026-12-12:** Rust 1.100.1, Visual Studio Build Tools 18.13 (MSVC 19.52), CMake 4.4.4 and
SQLite 3.55.0.

## Done: core library and CLI

**Goal:** the command line describes and measures a file completely, and one long job proves how every later tool will
run: with progress, cancel, clear errors and no half-written result.

**Build:**

1. Two flaws in `info`: no space in "South, north3750120", and errors that name the file twice in GDAL's words.
2. `geotiffy <file>` opens the window, as a double-click or "Open with" does: the system passes only the path.
3. `info --json`, with documented field names.
4. `stats <file>`: lowest, highest, mean, standard deviation and the share of pixels with data, for each band. Read
   block by block, so file size does not matter. Pixels that are missing or fully transparent do not count.
5. `validate <file>`: reads every block and says which are damaged.
6. `convert <source> <result>`, the first long job: a copy with another compression, in tiles, or as a cloud-optimized
   GeoTIFF. It uses GDAL's own tools, which are compiled in but not used yet. Its pixels are compared with the source's.

**How a long job runs** (the app, the CLI and the SDK share it):

- It writes to a temporary file in the folder of the result, reads that back, then renames it. The source is never
  opened for writing.
- Progress goes to stderr, so it never mixes with the output. Ctrl+C stops the job.
- An existing result is an error, unless `--overwrite` is given. A result that is the source itself is always an error.

| What can go wrong | What happens |
|---|---|
| Disk full, or the folder cannot be written | One error line, temporary file removed, exit code 1 |
| Damaged source, found halfway | The same, naming the source |
| Ctrl+C | Temporary file removed, exit code 130 |
| The program is killed or loses power | The result does not exist or is still the old one. A temporary file may stay, with a name that says what it is |
| The result is open in another program (Windows) | One error line, and the old result stays |

Each row gets a test that makes it happen.

**Checked 2026-12-12:**

- `gdal-sys` 0.12.0 offers GDAL's translate, warp and terrain functions. The `gdal` crate does not wrap them all, so a
  thin wrapper of our own is needed.
- `GDALRegister_COG` is in the GDAL build's list of formats. Writing one has not been tried.
- `serde_json` 1.0.157 (2026-12-07, MIT or Apache-2.0, active, 526 million recent
  downloads on crates.io) for JSON output.
- The `gdal` crate panics on colour roles it does not know, such as near infrared. The engine reads them from GDAL
  itself.

**Results (Windows and Linux, 2026-12-12): passed.**

- All commands ran on the 367 GeoTIFFs of GDAL's own test suite, many of them damaged on purpose: no crash, and no copy
  that differs from its source. `convert` refuses what it could not copy exactly: several images in one file, some
  contradictory coordinate systems, and a mask in a separate file when writing a cloud-optimized GeoTIFF.
- Statistics match numpy on the drone survey.
- **GDAL can report success after the disk refused a write** (seen on Linux with a limit on file size). Comparing the copy
  with the source caught it. The engine now also listens to the part of GDAL that knew. Every tool that writes needs
  both.
- **GDAL does not check the checksums in Deflate files:** with one bit changed, 122 of 300 files gave wrong pixels and no
  error. `validate` checks them itself.
- The `gdal` crate does not know complex numbers or newer colour roles, so the engine asks GDAL directly.
- Lossless LERC made files up to 2.6 times as large as Deflate, so `convert` does not offer it. It is meant for rounded
  values, which belongs in the convert phase.
- Ctrl+C is handled in 60 lines of our own (`interrupt.rs`) rather than by the `ctrlc` crate (3.5.4, active).

Not checked: a full disk on Windows (the message comes from the same code), and a power cut.

Still open:

- A file that claims millions of blocks in a few bytes keeps `validate` busy for minutes. Ctrl+C stops it.
- `convert` does not check the source's Deflate checksums, so it copies damage that still decodes.

## Done: map view

**Goal:** look at several large rasters together, smoothly, and read positions, values and distances off the map.

**Decided by the user, 2026-12-12 to 2026-12-13:**

- **Overviews:** a large file without them gets them automatically, beside the file (`map.tif.ovr`), where QGIS and other
  GDAL programs use them too.
- **Opening:** dropping a file on the window, or the "Open" button, adds a layer. Double-clicking a file on the desktop
  opens a separate window.
- **Places without data** show an empty 3D grid behind the map. Other backgrounds (deep space, sky) come in a later phase.
- **Layout:** the map fills the window. "Layers" and "Results" are panels that float, or dock on the left or right side.
  Both start docked on the left, Results beneath Layers.

**Build, in two parts, each merged when tested:**

Part 1, layers and drawing (done):

1. A map in the core library: layers with order, visibility, opacity and name, a coordinate system, and the visible area.
   A layer is any kind of data, so that vector layers fit in later.
2. Drawing in tiles, read by a few background threads, each with its own open copy of the file. Tiles that are no longer
   in view are skipped, and the memory for tiles is limited. What is coarse but ready shows until the sharp tile arrives.
3. One grey range for each layer, so that brightness does not change while panning. Without overviews it starts from a
   sample of the file and is corrected once they exist.
4. Layers in other coordinate systems are reprojected while drawing. The first layer sets the map's system, which can be
   changed. A layer without one is placed by its plain coordinates and marked.
5. Overviews built in the background, with progress and a stop button. They average the pixels, except for palettes,
   where an average is a wrong colour.
6. Pan by dragging, zoom with the wheel at the pointer, zoom to layer, actual size, previous and next view. "Open" button.
7. The panels and the grid. The grid is drawn in perspective and stays still behind the map. That is our reading of the
   user's answer, so show a capture before going on.

Part 2, tools (done):

1. Status bar: map coordinates, longitude and latitude, scale, coordinate system.
2. Identify: the value of every band of every visible layer at a click, from the full-resolution pixels.
3. Measure length and area, on the ellipsoid.
4. Save the view as a PNG.

**What can go wrong:**

| What | What happens |
|---|---|
| The folder is read-only, or the disk fills up | Overviews go to a temporary file for as long as the window is open. If that fails too, the layer is drawn without them. The layer says so |
| The program is closed or killed while building overviews | No `.ovr` appears: it gets its name only when complete, through `new_file.rs` |
| Two windows build overviews for one file | The first to finish gives its file the name, the other uses that one |
| A file claims a huge size to fill the disk | Building stops when the overviews grow larger than the file itself (or 64 MB, for small files). A file that claims over 10,000 times its size is refused at once |
| The file has changed since its `.ovr` was made | The layer is marked, and building them again is offered. Nothing is replaced unasked |
| A layer's file disappears, or a block is damaged | Those tiles are marked, the layer shows the reason, the other layers go on |
| A reading thread stops | The layer shows an error and can be loaded again. The window stays usable |
| The map's system cannot show a layer's area | The layer says so, instead of an empty map |
| Linux has no file dialog service | The "Open" button says so and points to dropping a file |

Each row gets a test that makes it happen.

### Results of part 1

Passed on Windows and Linux, 2026-12-13. Measured through the program on files of 40,000 x 40,000 pixels (2.9 GB, Deflate),
6 reading threads, a window of 2200 x 1080:

| | In tiles, overviews still being built | In rows, with overviews |
|---|---|---|
| Opened and shown whole | 0.4 s | 0.3 s |
| Actual size | 0.11 s | 0.12 s (1.4 s before rows of tiles were drawn together) |
| Moving on by most of a screen | 0.06 s | 0.06 to 0.11 s |

- Building the overviews takes 34 to 36 s, and took 56 s while other programs were busy. The map stays quick meanwhile.
- **GDAL decoded Deflate with plain zlib,** which made building take 57 s. With `libdeflate-sys` 1.26.1 (2026-09-17, Apache-2.0,
  libdeflate itself MIT, 100 or more commits in 12 months, no advisory found) it is 34 to 36 s. GDAL's cache is held at
  512 MB: with 4 GB the same work took 69 s.
- Changed bits in a Deflate file still go unnoticed while drawing (139 of 281 tried). `validate` finds them.
- One damaged block no longer keeps a file from opening: its grey range comes from what can be read.
- `log` 0.4.35, which `rfd` uses already, tells us on Linux that no file dialog could be opened.
- Real windows were opened on Windows 11 and in WSL. On Windows the buttons, a floating panel and the file dialog were tried
  as well.

Not checked: the file dialog on a Linux desktop (only its absence is tested), dragging files and panels with a real mouse
(the tests do it inside the program), and Linux desktops other than WSL.

### Results of part 2

Passed on Windows and Linux, 2026-12-13.

- Lengths, areas, longitude and latitude match pyproj 3.7.2 in four coordinate systems, one of them on another ellipsoid than
  that of WGS 84. GDAL's own functions do it, so nothing new was needed.
- A click asks every visible layer, unless a measuring tool is chosen. The values are those in the file: 64-bit integers in
  full, 32-bit numbers without digits that no one wrote, and converted when the file gives a scale and an offset. Checked
  with rasterio.
- The scale is that on the ground in the middle of the map, for a screen with 96 pixels to an inch. In Mercator's projection
  that differs from what a program shows that divides the units of the map.
- A picture has the pixels of the screen, is see-through where there is no data, and shows the layers only: no grid, panels
  or measured lines. `png` 0.18.1 (2026-02-14, MIT or Apache-2.0, 54 commits in 12 months, no advisory found) was in the build
  already.
- The grid was shown to the user and stays as it is (2026-12-13).

| What can go wrong | What happens |
|---|---|
| A layer's file is gone or damaged at the click | That layer says why, the others show their values |
| A corner lies nowhere on the earth | "not known here" instead of a number |
| The outline of an area crosses itself | The result says that its parts count against each other |
| The disk fills up while saving, or the folder cannot be written | A message, and no file with that name |
| The name exists already | The dialog asks. A name that only came about by adding `.png` replaces nothing |
| The window is closed while a picture is written | It waits for the picture, 5 seconds at most |

Each has a test that makes it happen. In a real window on Windows, the click, an area and the dialog for saving were tried as
well.

Not checked: the dialog for saving on a Linux desktop.

Still open:

- The window shows only a layer's size, bands and coordinate system. The rest of what `info` says belongs there too.
- The command line cannot ask for the values at a place yet.

### Checked before building

On 2026-12-13, with rasterio 1.5.2 on 20 threads, on a generated 40,000 x 40,000 pixel colour file (2.9 GB, Deflate,
256-pixel tiles):

| View | Without overviews | With |
|---|---|---|
| Whole file | 53 s | 0.02 s |
| A quarter of it | 14 s | 0.02 s |
| A full screen at actual size | 0.03 s | 0.03 s |
| The same, reprojected | 0.05 s | 0.05 s |

- Building them took 23 s and 0.7 GB, a quarter of the file. A 4,000 x 4,000 pixel file shows whole in 0.2 s without
  them, so small files need none. Start with a limit of 50 million pixels, then measure in the program.
- Stored in rows instead of tiles, a full screen at actual size takes 0.5 s with or without overviews, since each row is
  decoded over its whole width. Such tiles must be read row by row together, not one by one.
- Overviews can be built under a temporary name, through a small VRT file that points at the source, then renamed. They
  matched those GDAL writes itself, with nodata, a mask and an opacity band, and the source was unchanged.
- GDAL's warping functions are in `gdal-sys` 0.12.0. PROJ's ellipsoid functions (`geodesic.h`) are in the library we
  already build, so measuring needs nothing new.
- `rfd` 0.18.0 (2026-11-07, MIT, 71 commits in 12 months, mostly one author, no published advisory) for the system's
  file dialogs. On Linux it needs a desktop portal and `libdbus`, or `zenity`, at run time, and returns the same answer
  for "cancelled" and "no dialog available", so we must tell these apart ourselves. Our own version would mean calling
  three systems' dialogs: not worth it.
- `png` 0.18.1 is already in the build. Docking two panels left or right needs no library beyond egui.

## macOS: for the session on the user's Mac

Full support for macOS, with testing and a search for faults, in a session on the user's Mac (the user's decisions of 2026-12-16 and 2026-12-17), before the next
release. Geotiffy has never been built or run on macOS. As in every phase: plan it with the user first, and work on a branch.

**To begin**

1. Ask whether the Mac has Apple silicon or an Intel processor (`uname -m`), and which macOS. Everything so far is meant for Apple silicon. An Intel one needs its own build.
2. Check the tools, and ask the user before installing any: Xcode's command line tools (`xcode-select --install`), Rust 1.100.1 as in the release, CMake 3.22.1 or later,
   `cargo-nextest` 0.9.152, `uv`, and for later `cargo-deny`. macOS brings `sqlite3`.
3. `cargo xtask fetch`, then `cargo nextest run --release --locked --workspace`. The first build compiles GDAL and PROJ and takes minutes: run it without a time limit. On
   Windows 753 tests pass and on Linux 749, since a few are for one system only. Then the Python tests.
4. Then the window, with pictures of it (`screencapture`). The skill `check-window` knows only Windows and WSL: it needs a part for macOS.

Nothing else has to come along: the tests make their own data. Not in the repository are the large samples of the user's Windows computer (`ignored/`, `data/`), requests in
`new.md`, and Claude's memory, whose rules for this repository are now in `CLAUDE.md`.

**First results on the Mac** (2026-12-17, Apple silicon, macOS 26.7.3, Rust 1.100.1, CMake 4.5.1, cargo-nextest 0.9.152)

- The tools are in. GDAL and PROJ build with CMake 4. `cargo fmt --check` and `cargo deny check` pass.
- **`geotiffy-python` does not link** in `cargo build --workspace`: Python's symbols are left unresolved, which macOS refuses unless an extension
  module is linked with `-undefined dynamic_lookup`. All the other crates build.
- **Tests, without `geotiffy-python`: 734 of 746 pass.** Nine crash with SIGSEGV, and two tests of the command line fail because the program dies
  without an exit code, probably of the same crash. All of them convert to another coordinate system or other pixels (warping):
  `comparing`, `computing` (2), `contours`, `exporting::new_grids_are_those_of_gdal`, `joining` (2), `terrain`, `volumes`, and in
  `command_line.rs` `compared_files_that_differ_have_an_exit_code_of_their_own` and `terrain_colours_and_contours_make_what_they_say`.
- `exporting::jpeg_changes_colours_a_little_and_rounding_no_more_than_allowed` fails with 2.4 where 258.4 was expected: 256 apart, as if a value
  out of the range of a byte were clamped on ARM and wrapped on Intel.
- Not run yet: the Python tests, clippy, the window.

**Progress on the branch `macos`** (2026-12-17)

1. Done: `crates/python/build.rs` links the Python package with `-undefined dynamic_lookup`, through PyO3's own helper.
2. Done: the crash. `Warping::natural` in `crates/core/src/sheets.rs` bound the warped VRT and its source as `let (natural, _chosen)`, which Rust drops in
   reverse: the source was closed first, and closing the VRT released it again (`VRTWarpedDataset::CloseDependentDatasets`, seen in a crash report).
   `run` now returns `Warped`, whose fields drop in a fixed order. Windows and Linux had the same fault, without a crash.
3. Done: LERC. Its `TypeCode` cast a block's lowest value to smaller types and back to see whether it fits, undefined in C++ when it does not; Apple's clang
   took 258 for a byte. `repair_lerc` in `crates/gdal-src/build.rs`. rasterio's GDAL, with LERC of its own, wrote the same data right.
4. Done: all 746 Rust tests pass, `cargo clippy --all-targets -D warnings`, `fmt` and `deny` pass.
5. Done: **the check after writing missed a wrong block.** When values are worked out (here because the nodata value changes), `Computed::check`
   only read the blocks back. Rounded results now go the way of cloud-optimized ones: written beside the result without loss, then copied with
   LERC, which compares every value (`Plan::write` in `convert.rs`). Shown with the build before `repair_lerc`: it wrote the bad file with exit 0,
   and with this change refuses it.
6. Done: **forked processes** (Python's `multiprocessing`, `test_forked.py`). Three faults, each seen as a crash on the Mac:
   - Waiting for tiles with a channel, and the end of `thread::scope`, park the thread on a libdispatch semaphore that it makes once. A child
     forked after the parent waited is stopped with SIGTRAP when it waits on its copy. Now a `Condvar` in `web.rs`, and `join_all` in
     `compute.rs` and `gaps.rs`. Linux parks on futexes, so only macOS.
   - GDAL asks only the first thread that uses PROJ after a fork to close its database (`ogr_proj_p.cpp`), so the thread that forked keeps its
     own, and PROJ opens it again by itself. For the database inside the program it did so by a name that points at memory closed just before,
     and read through a null pointer (SIGSEGV): `reopen_after_fork` in `crates/gdal-src/build.rs`. Probably on Linux too, being checked in the
     container. Test: `test_a_fork_calculates_after_its_parent_did`, which failed before.
   Rust tests: 746 pass. Python: 157 pass, 1 skipped (Windows only). Lints pass.
   On Linux (the container, amd64 under emulation) the new fork test passes also without `reopen_after_fork`: the crash is not seen there, and why
   is not known. The repair stays, since macOS needs it.
7. Done: **the window** opens on macOS, stays open and draws as on Windows, sharp on Retina (`check-macos.sh` in the skill `check-window`, with
   `window-macos.swift`). It needs the permission to record the screen.
8. Done: **hints** name Cmd on macOS (`shortcut` in `crates/geotiffy/src/app/canvas.rs`), Redo there is Cmd+Shift+Z.
9. Left as it is: **small and capital letters** in `relative` of `project.rs`. On macOS a file typed in other letters than its project's folder is
   kept by its full name, and still found; ignoring the difference would be wrong on volumes that tell letters apart.
10. Done: **quitting lost edits.** macOS sends Cmd+Q, Quit in the Dock and logging out to the program, as `terminate:`, and winit lets AppKit end
    it at once: no question, settings not written, GDAL's and PROJ's global data taken away by `exit()`. `shutdown/macos.rs` adds
    `applicationShouldTerminate:` to winit's delegate: with work at risk it refuses and asks as when closing the window; otherwise it refuses
    and closes the window, so the program ends in its own way; only when the system ends the session (the event's `kAEQuitReason`) with
    nothing at risk does it let AppKit end it, since a refusal stops the logging out. Answering "later" was tried: AppKit then waits in a loop
    of its own and the program never ends. `shutdown/mod.rs` now holds what Windows and macOS share; the Windows part is unchanged in what it
    does, and **not yet compiled on Windows**. Checked with `keys-macos.sh` in the skill `check-window` (through Accessibility).
    The CHANGELOG's entry for macOS should say that quitting asks before edits are lost.
11. Seen on Linux in the container under emulation (amd64 on this Mac), on `main` too: `a_desktop_without_a_file_dialog_is_not_taken_for_a_user_who_chose_nothing`
    in `open_dialog.rs` gets "nothing chosen" with no error logged by `rfd`. Not on the branch's account; check on a native Linux machine.
12. Done: **the file dialogs** open over the window, open and save as they should, and start in the folder used last.
13. Done: **the menu bar** (`mac_menu.rs`). winit's named the program "geotiffy" in its items and had no Window menu: Cmd+M, Cmd+W and
    Ctrl+Cmd+F did nothing. Ours has Hide, Quit, Minimize, Zoom, Full Screen and Close; `keys-macos.sh` checks the keys. Full screen draws right.
    The name in bold, first in the bar, stays "geotiffy": macOS takes it from the file, or from the bundle (`CFBundleName`), when the program
    starts, and setting the process name later shows nothing. An application bundle would fix it.
14. Not tried: light mode (the system is in dark mode, and switching it is the user's setting; egui follows it), the trackpad (pinch and
    two-finger scrolling need a person).
15. Done: **files from the Finder** (`app/macos/files.rs`): `application:openURLs:` taken like files dropped on the window. A file that starts
    the program comes before eframe hands over, so the delegate learns its answers at `NSApplicationWillFinishLaunchingNotification`
    (`macos::prepare`, before `run_native`). Paths are read back from the disk: an NSURL decomposes accented letters. Tried with a bundle:
    at launch, and while running.
16. Done: **packaging** (`cargo xtask package` on macOS): `geotiffy-VERSION-macos-arm64.dmg` with `Geotiffy.app` (`installer/macos/Info.plist`,
    `assets/icon.icns` from `make_icons.py`, with macOS's margin), a link to Applications and `installer/macos/README.txt`. A release is signed
    with the hardened runtime and notarized (`GEOTIFFY_SIGN_IDENTITY`, and `GEOTIFFY_NOTARY_PROFILE` or a key of App Store Connect), and the
    answer of the notary service is read, not only its exit; a trial is signed ad hoc. Tried: the trial image mounts, its signature is
    valid, and the application opens a file and shows "Geotiffy" in the menu bar. Signed and notarized for real in item 19.
17. Done, **never run**: the job `macos` in `release.yml` again (taken out in `b0fa2f7`), with `.github/get-tools.sh` as it was, signing from
    secrets (named in `CLAUDE.md`), `spctl` and `stapler validate` on the result, and the counts in `release.yml` and `pypi.yml`. The variable
    `RELEASE_WITHOUT_MACOS`, or the input `macos`, leaves it out; then the skill `macos-release-by-hand` makes the image on a Mac. A build
    there names no user folder with `--remap-path-prefix`, `-ffile-prefix-map` and a target folder outside the home folder (GDAL keeps the
    folder of its build). Linted with actionlint 1.7.12 and shellcheck 0.12.0.
18. Run by hand on this branch without macOS (run 50372037360, 2026-12-18): Windows, Linux, the installer and the checksums pass, so the
    quit code compiles and passes on Windows, and a release without macOS goes through. The first run had failed on the test of the
    application's contents, which cannot run on Windows (now only on Unix).
19. Done: the secrets are in GitHub (the Developer ID Application certificate had to be made on developer.apple.com: Xcode refused it as
    "only the Account Holder", though the user is the only member; the notary key is a Team key). Run by hand with macOS (run 50465299953,
    2026-12-19): every job passes. The image is notarized and stapled, and on this Mac `spctl` accepts the downloaded image as
    "Notarized Developer ID". Merged into `main`.

**Written for macOS, and never tried**

- GDAL's C++ runtime is linked in `crates/gdal-src/build.rs`. `.cargo/config.toml` builds for macOS 11 and later, which GDAL may not allow.
- `GTIFFSetMaxZError` is called by its name in C++ (`crates/core/src/raster.rs`), in the form for Linux. macOS should have the same.
- `cargo xtask package` makes a tarball for Apple silicon, and refuses libraries that are not part of macOS (`crates/xtask/src/package.rs`).
- A job for GitHub's Macs: `macos` in `.github/workflows/release.yml` and the tools in `.github/get-tools.sh`, both as of commit `d7f3099`. It never ran:
  on 2026-12-16 GitHub had no free machine within 15 minutes, twice. `release.yml` and `pypi.yml` count the files of a release, so they change with it.

**Likely faults,** from reading our code and that of the libraries on 2026-12-17

- Fixed (item 10 above): **Cmd+Q lost edits.**
- **A double-click on a file in the Finder** comes as an event (`application:openURLs:`) that winit leaves to the program. It needs an app bundle, and code of ours.
- Fixed (item 8 above): **hints said Ctrl** where the keys are Cmd.
- **File dialogs** are opened from a thread of their own. `rfd` 0.18.0 hands them to the main thread, so the window stands still while one is open.
  Tried (item 12): the dialog covers the window as one that waits for an answer, so this shows nothing wrong.
- Left as it is (item 9 above): **small and capital letters** in file names.

**To look at:** the trackpad (two fingers, pinching), light mode, where settings and tiles go, files on iCloud and on other drives, memory with
large files. Done: sharp text and lines on Retina, the tests that need a graphics card (they pass), dark mode, full screen.

**Decided with the user (2026-12-18):**

- **An application bundle,** `Geotiffy.app`, with the command line inside it. It shows Geotiffy in the menu bar and the Dock, and opens .tif
  files from the Finder (`application:openURLs:`, code of ours).
- **Signed and notarized:** the user has an Apple Developer account. The release workflow will need its Developer ID certificate and a key
  for the notary service as secrets, which the user puts in GitHub.
- **The Mac App Store,** asked about by the user: possible, but not with the program as it is. Apple's review guidelines (updated 2026-10-16):
  2.4.5(i) store apps "must be appropriately sandboxed", 2.5.2 no reading or writing "outside the designated container area". A sandboxed app
  gets the file that the user chose, not its folder, so these would need work: saving (a new file beside the original, then swapped in:
  `NSItemReplacementDirectory` instead), the files GDAL reads and writes beside a raster (`.ovr`, `.aux.xml`, world files, a Shapefile's
  other files: related items in `Info.plist`, or overviews kept elsewhere), and projects and "Opened last" (security-scoped bookmarks). The
  command line inside would be sandboxed too, so the store's version is the window only (2.4.5(ii): one self-contained bundle). 5.2.2: the
  basemaps need their services' permission, shown on request. Updates only through the store (2.4.5(vii)). No rule names open-source
  licences; ours have no copyleft beyond the GCC runtime's exception. **The user decided against the store:** a DMG with the release's files,
  whose `Geotiffy.app` registers the file types, is enough.

**When it works:** `README.md`, `docs/python.md`, `crates/python/README.md` and `docs/command-line.md` say that there is no version for macOS yet, or where its files go.

## Open phases: proposed content

Each is planned in detail with the user before it is built.

1. **Python SDK.** The core library is the Rust SDK already, with an API kept easy to wrap. This phase adds the
   Python package. Planned: see [above](#done-python-sdk).
2. **Packaging and first release.** Done: see [above](#done-packaging-and-first-release).
3. **macOS.** See [below](#macos-for-the-session-on-the-users-mac).
4. **The phases with features of ArcGIS** (1 and 3 to 7 in the list at the top): contents, sources and what is left to decide are in
   [docs/arcgis-features.md](docs/arcgis-features.md).
5. **Vector layers: viewing.** Begun: see [above](#next-vector-layers-viewing).
6. **Vector layers: editing and analysis.** Needs GEOS, which is LGPL and left out today, or a replacement. Decide
   before this phase.
7. **Remote files.** Reading by HTTP range. Needs limits on where it may connect, since a file or project could name
    an internal address.
8. **The raster features marked "Later"** in the [feature list](docs/qgis-raster-features.md).
9. **Background themes.** Other backgrounds behind the map than the grid, such as deep space or sky, chosen by the user
    (asked for on 2026-12-13).

QGIS is GPL-2.0 and this program is MIT or Apache-2.0: follow its behaviour, but copy none of its code, icons or text.

## Open decisions

- Geotiffy in a web browser, such as a plugin for WebODM (asked by the user on 2026-12-15, not important now). Looked into, nothing built:
  - **The whole window in a browser: very large, and unproven.** egui runs in browsers, but GDAL and PROJ are C++ and need the target
    `wasm32-unknown-emscripten`, for which wasm-bindgen's support is experimental (its guide, 2026-12-15). A way around that, not tried: two
    programs, the window and the engine, that send each other messages. 29 source files of the window use the engine directly. gdal3.js shows
    that GDAL itself can run there; its last release, 2.8.1 with GDAL 3.8.4, is of February 2024.
  - **What else would have to change:** files (a browser reads a large local file in parts, but cannot write to it so), threads (7 of our source
    files start some, and they need special headers from the web server), file dialogs, the download of tiles, and the size: the program is 75 MB.
    WebODM serves GeoTIFFs only whole, not in parts (`app/api/tasks.py`), so a browser would first download a file that can be several GB, and
    send it back after an edit.
  - **If it is ever wanted,** begin with a trial: the engine opens one GeoTIFF in a browser and draws a piece of it.
  - **Viewing alone** would bring WebODM little: it draws maps on its server already, with colours, hillshade and formulas (`app/api/tiler.py`).
  - **For WebODM the better way** is a plugin that runs Geotiffy on the server, beside the files, through the Python SDK: WebODM's plugins can bring Python
    packages, pages and background jobs. The browser then only shows pictures and sends what was drawn. So the SDK should need no window, draw any part
    of a map to a picture, and make every edit that the window makes.
- WebP, LZMA and JPEG XL compression, each of which needs one more library (after the first release: JPEG XL and WebP files
  are marked "Later" in the feature list).

## Decisions

- 2026-12-12: Rust with GDAL built in, over Rust without GDAL and Go with GDAL.
- 2026-12-12: the SDK serves Rust first, then Python.
- 2026-12-12: licensed under MIT or Apache-2.0, at the user's choice.
- 2026-12-12: go ahead with this stack; the proof passed its checks on Windows and Linux.
- 2026-12-12: the goal is 90% of QGIS, rasters first with a release, then vector layers.
- 2026-12-12: our own formula reader for the raster calculator, with muparser as the fallback.
- 2026-12-12: one full release, after everything marked "First" in the feature list, with no preview before it.
- 2026-12-12: `convert` is the first long job. Formats other than GeoTIFF come with the convert phase.
- 2026-12-13: the map view: overviews beside the file, dropped files as layers, a 3D grid where there is no data, and panels
  that float or dock ([details](#done-map-view)).
- 2026-12-13: styling: a Style panel on the right, one band opens in grey from 2% to 98%, and a style is kept beside the file
  only when the user saves it ([details](#done-styling)).
- 2026-12-13: converting: one Export form on the right, the common datum grids built in, and JPEG and rounded heights offered
  beside exact compression ([details](#done-convert-and-process-files)).
- 2026-12-14: the program is called Geotiffy, formerly geotiffication ([details](#done-a-new-name)).
- 2026-12-14: analysis: charts in a panel below the map, missing values stay missing in formulas, volumes against a level, an outline or
  a second raster, and contours as GeoJSON, Shapefile and DXF ([details](#done-analysis)).
- 2026-12-14: editing: undo until closing, "Save" replaces the checked file without keeping the old one, JPEG stays JPEG, and filling,
  raising, smoothing and a brush beside setting values ([details](#done-editing-with-undo)).
- 2026-12-14: projects: `.geotiffy` files holding layers, order, styles, the map's system and the view; a menu "File"; an empty start with
  recent files; settings kept by eframe ([details](#done-projects-and-settings)).
- 2026-12-15: basemaps: OpenStreetMap and Sentinel-2 cloudless are listed, and a user can add others by their address; projects keep
  a basemap, and the window asks once before it connects to a service for one ([details](#done-basemap)).
- 2026-12-15: the Python SDK: a script opens a file and uses its tools, reads and writes numpy arrays, and the package holds only the library
  ([details](#done-python-sdk)).
- 2026-12-16: the first release: zip and MSI for Windows, a tarball for Linux, the package on PyPI; unsigned, then signed by the
  SignPath Foundation; the MSI made with WiX Toolset 7 ([details](#done-packaging-and-first-release)).
- 2026-12-16: five themes from ArcGIS become phases; a web page file for sharing does not ([details](docs/arcgis-features.md)).
- 2026-12-17: comparing surveys, seeing while changing, water and sight, and vector viewing come first, in the order that the design asks for;
  macOS is tested before the next release.
