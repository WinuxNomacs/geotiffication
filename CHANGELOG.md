# Changelog

What changed in each version of Geotiffy. The numbers follow [Semantic Versioning](https://semver.org): before 1.0, a new minor version
(0.2.0) can change commands, their JSON, the Python interface and files that Geotiffy writes. This list then says so.

## Unreleased

- **Geotiffy for macOS,** on Macs with Apple silicon and macOS 11 or newer: a disk image with the application, signed and notarized by Apple,
  and the package for Python. Projects open from the Finder, and so do GeoTIFFs with "Open With". Quitting (Cmd+Q, the Dock, logging out)
  asks before edits are lost, as closing the window does. The commands are inside the application.
- Two layers can be compared on the map: "Compare with" in the "..." menu of a layer puts a line between them that can be dragged. The space bar
  shows one after the other, both can be given the same colours, and a click tells how much their values differ.
- `geotiffy compare old.tif new.tif` says whether two files hold the same within a tolerance, and by how much their values differ. Its exit code
  is 3 when they differ. The same is "Compare" in the panel "Analyse", and `raster.compare` in Python.
- **Points, lines and polygons on the map:** GeoJSON, Shapefile and DXF files open as layers in the window, in one colour each, with rasters
  and basemaps. Projects keep them, which makes such a project one that Geotiffy 0.1.0 cannot open, and saved pictures show them.
  `geotiffy picture areas.geojson map.png` draws such a file, and the lines that "Contours" writes become a layer.
  In Python, `geotiffy.open_vector` says what such a file holds and draws it, and `geotiffy.Layer("areas.geojson")` puts it on the map of a
  project, with a `geotiffy.VectorStyle` for its look.
- `geotiffy info` describes GeoJSON, Shapefile and DXF files too: how many points, lines and polygons they hold, where they lie, and their columns.
- Removing small patches from a raster with rows that are too long for it is refused at once, and no longer after the work has begun.
- With `--compression lerc`, every value of the result is now compared with the one it comes from also when the values are worked out, such as
  when a file gets another nodata value. Before, only its blocks were read back, so a wrong value could have gone unnoticed.

## 0.1.0 - 2026-12-16

The first release: one program to view, edit and analyse GeoTIFF files, for Windows and Linux, and a package for Python.

**In the window**

- Rasters as layers on a map, also from different coordinate systems, with styles, relief and legends. Projects keep them.
- Basemaps from OpenStreetMap, Sentinel-2 cloudless, or a service that you add.
- Editing with undo: values, gaps, smoothing, and what a file says about itself. The file changes only when you save.
- Lengths, areas, volumes, histograms, profiles and zones, and export to other coordinate systems, areas, kinds of number and
  compressions.

**On the command line**

- The same tools as commands, with JSON for scripts: `info`, `stats`, `profile`, `zones`, `volume`, `validate`, `convert`, `edit`, `merge`,
  `stack`, `fill`, `calculate`, `reclassify`, `sieve`, `terrain`, `contours`, `colours`, `overviews` and `picture`.

**For Python**

- `pip install geotiffy`, for Python 3.11 and later: the same tools on files, and pixels as numpy arrays.

**Good to know**

- The files for Windows are not signed yet, so Windows warns at the first start. The README says what to do.
- Linux needs glibc 2.34 or newer, as in Ubuntu 22.04, Debian 12, Fedora 35 and RHEL 9. Both systems need a 64-bit Intel or AMD
  processor.
- There is no version for macOS yet. It is next.
