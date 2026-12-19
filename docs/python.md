# Geotiffy in Python

The package `geotiffy` reads, writes, edits, analyses and draws GeoTIFF files. It gives and takes numpy arrays. GDAL and PROJ are inside
it, so nothing else has to be installed. It needs Python 3.11 or later.

This guide goes through what it does, with examples. `help(geotiffy)`, `help(geotiffy.Raster.convert)` and your editor describe every
option.

- [Install](#install)
- [Open and read](#open-and-read)
- [Write](#write)
- [Tools that make files](#tools-that-make-files)
- [Tools that return numbers](#tools-that-return-numbers)
- [Edit](#edit)
- [Pictures, styles and basemaps](#pictures-styles-and-basemaps)
- [Points, lines and polygons](#points-lines-and-polygons)
- [Projects](#projects)
- [Long work](#long-work)
- [Errors and warnings](#errors-and-warnings)
- [Threads, processes and other libraries](#threads-processes-and-other-libraries)

## Install

```
pip install geotiffy
```

There are packages for Windows, and for Linux with glibc 2.34 or newer (such as Ubuntu 22.04, Debian 12, Fedora 35 and RHEL 9), both for
64-bit Intel and AMD processors, and from the release after 0.1.0 on for macOS 11 or newer on Apple silicon. There is no source package:
elsewhere, [prepare the build](../README.md#build-it) and run `pip install ./crates/python` in the folder of the repository.

This brings numpy along, and only the library: the program with its window and commands is a separate file. `geotiffy.licences()` gives
the licences of Geotiffy and of everything inside the package.

## Open and read

```python
import geotiffy
import numpy as np

surface = geotiffy.open("surface.tif")
print(surface.width, surface.height, surface.crs, surface.bounds)
print(surface.bands[0].kind, surface.bands[0].unit, surface.bands[0].nodata)

heights = surface.read()                             # band 1, as rows and columns
part = surface.read(window=(0, 0, 512, 512))         # column, row, width, height
small = surface.read(size=(800, 600))                # samples of everything: quick when the file has overviews
everything = surface.read(None)                      # all bands: bands, rows, columns

pixel = surface.at(13.4, 52.5, crs=4326)             # a longitude and latitude
print(pixel.column, pixel.row, pixel.values)
```

- **Values are what the file means.** The scale and offset of a band are applied, and pixels without data are NaN, so whole numbers
  arrive as fractions. `raw=True` gives the numbers as they are stored.
- **Coordinates** are the easting and then the northing, or the longitude and then the latitude.
- **Counting:** columns and rows begin at 0, in the top left corner. Bands begin at 1, although the first one is `surface.bands[0]`.
- **Coordinate systems** are given as an EPSG code (`25833` or `"EPSG:25833"`), the `crs` of another raster or a `pyproj.CRS`.
- **Size:** more than 4 GiB at once is refused unless `limit` allows it.

A raster is closed with `surface.close()`, or at the end of `with geotiffy.open("surface.tif") as surface:`.

## Write

`write` saves an array. With `like`, the new file lies where another one does:

```python
geotiffy.write("feet.tif", heights / 0.3048, like=surface, units="ft")
geotiffy.write("part.tif", part, like=surface, window=(0, 0, 512, 512))
geotiffy.write(
    "flags.tif",
    np.zeros((100, 200), "uint8"),
    crs=25833,
    bounds=(391000, 5817000, 391200, 5817100),       # west, south, east, north
    nodata=255,
)
```

The nodata value is that of `like` when both hold the same kind of number. Otherwise it is NaN for fractions, and whole numbers have
none, so that no class or count goes missing. When fractions equal a value that was taken over, a warning says so. `nodata=` always
decides.

A file that is larger than the memory is written in parts with `create`:

```python
with geotiffy.create("doubled.tif", dtype="float32", like=surface) as new:
    for row in range(0, surface.height, 1024):
        window = (0, row, surface.width, min(1024, surface.height - row))
        new.write(surface.read(window=window) * 2, window=window)
```

A new file gets its name once all of its pixels are stored and checked. After an error or Ctrl+C nothing is left behind.

## Tools that make files

```python
surface.convert("small.tif", crs=4326, pixel_size=0.0001, compression="zstd")
surface.convert("fields.tif", polygons="fields.geojson")           # without data outside the fields
surface.terrain("slope", "slope.tif", percent=True)
surface.contours("lines.shp", 5)
surface.reclassify("classes.tif", [(None, 100, 1), (100, 200, 2), (200, None, 3)])

geotiffy.calculate("A - B", ["surface.tif", "ground.tif"], "height.tif")
geotiffy.calculate("(nir - red) / (nir + red)", {"nir": "nir.tif", "red": "red.tif"}, "ndvi.tif")
geotiffy.merge(["west.tif", "east.tif"], "both.tif")
```

| Tool | What it makes |
|---|---|
| `raster.convert` | Another coordinate system, area, pixel size, kind of number, compression or layout, in one go |
| `raster.fill` | Values where there is no data, from those around |
| `raster.terrain` | Slope, aspect, hillshade, ruggedness, roughness or position |
| `raster.contours` | Lines of equal height, as GeoJSON, a Shapefile or DXF |
| `raster.reclassify` | New values in place of old ones |
| `raster.sieve` | Classes without small patches |
| `raster.colours` | The raster as it looks on the map, in red, green and blue |
| `raster.build_overviews` | Smaller copies beside the file, so that it is drawn quickly |
| `geotiffy.calculate` | A formula, worked out for every pixel of one or several files |
| `geotiffy.merge` | One raster of several that lie beside each other |
| `geotiffy.stack` | The bands of several files in one |

Most of them take the options of `convert` too, so `surface.terrain("slope", "slope.tif", pixel_size=2)` needs one step.
`geotiffy.Changes` lists them. An existing file is replaced only with `overwrite=True`. [The commands](command-line.md) have the same
tools, and describe them, and [the formulas](command-line.md#calculate), in more detail.

## Tools that return numbers

```python
stats = surface.stats()
print(stats.lowest, stats.mean, stats.highest, stats.standard_deviation)

heap = [(391100, 5818900), (391200, 5818900), (391200, 5818800), (391100, 5818800)]
print(surface.volume(base="plane", outline=heap).above)             # cubic metres above a plane through its edge
print(surface.volume(against="ground.tif").net)

for field in surface.zones("fields.geojson", name="field"):
    print(field.name, field.mean, field.area)

found = surface.compare("surface-2025.tif", 0.02)                   # heights within 2 cm are the same
if not found.same and found.bands:
    print(found.bands[0].different, found.bands[0].largest)

along = surface.profile([(391000, 5818000), (394000, 5818500)])     # along.distances and along.values
```

| Tool | What it returns |
|---|---|
| `raster.stats` | The lowest, highest and mean value, and their spread |
| `raster.histogram` | How many pixels have values in each of some steps |
| `raster.count_values` | Every value, with its pixels and their area |
| `raster.profile` | The values along a line |
| `raster.zones` | The same as `stats`, and more, for each polygon or each class of another raster |
| `raster.volume`, `raster.volumes` | What lies above and below a base, for one outline or for each polygon of a file |
| `raster.compare` | Whether another file holds the same, and by how much the values differ. Ask for its `same` |
| `raster.validate` | The damaged blocks of a file |

Areas and volumes are in square and cubic metres on the ground, also when the file is in degrees. `in_metres` is `False` in a
result when the file does not say enough for that.

## Edit

`raster.edit()` starts edits that can be undone. The file stays as it is until `save`:

```python
with surface.edit() as edit:
    edit.set(98.5, polygons="lake.geojson")                          # a level lake
    edit.set(None, area=(391000, 5817000, 391100, 5817100))          # no data here
    edit.fill(outline=heap, smooth=10)                               # the heap is gone, and the ground goes on
    edit.add(0.25, everywhere=True)
    edit.undo()

    view = edit.view()                                               # a raster with the edits so far
    print(view.stats().mean, view.at(391150, 5818850).values)
    edit.save(keep_old=True)                                         # the old file is surface.old.tif
```

**Which pixels** is said in one of these ways:

| | |
|---|---|
| `polygons="lake.geojson"` | Those inside the polygons of a GeoJSON file or a Shapefile |
| `outline=[(x, y), ...]` | Those inside these corners |
| `area=(west, south, east, north)` | Those that touch a rectangle |
| `line=[(x, y), ...], brush=5` | Those at most 5 pixels from a line, or from one point |
| `pixel=(column, row)` | One |
| `everywhere=True` | All |

`crs` is the coordinate system of the corners, when it is not that of the file. `bands` limits an edit to some bands.

**What they get** is said by `set`, `add`, `multiply`, `fill` (values from the data around, so that an object is gone) and `smooth`.
Each returns how many pixels it changed, and what it could not do.

`edit.describe` changes what the file says about itself:

```python
with surface.edit() as edit:
    edit.describe(units="m", names=["height"], metadata={"survey": "spring"})
    edit.save()
```

- `save` writes the new file beside the old one, checks it, and replaces the old one in one step. Edits can be undone after it, and saved
  again. `save_as("fixed.tif")` writes another file instead.
- Edits that are not saved at the end of `with` are given up, with the warning `geotiffy.UnsavedEdits`.
- A view stays as it is when more edits follow. Every tool takes it, such as `geotiffy.calculate("A - B", [view, "ground.tif"], ...)`. It is closed
  when the edits are saved or given up.
- On Windows a file cannot be replaced while another program, or another `geotiffy.open`, has it open.

## Pictures, styles and basemaps

`picture` draws a raster as the window shows it, into an array with red, green, blue and opacity. `save_picture` writes a PNG file:

```python
picture = surface.picture(1000)                                      # the longer side, in pixels
surface.save_picture("surface.png", 2000)
surface.save_picture("detail.png", (800, 800), area=(391000, 5818000, 392000, 5819000))
```

**Styles.** A raster has the style that the window saved beside it, or else a first look that suits its data. `style` returns it as a
dictionary, to be changed and used:

```python
style = surface.style()
style["show"]["ramp"]["colours"] = "viridis"
style["show"]["ramp"]["band"] |= {"range": "typed", "low": 90, "high": 250}
surface.save_picture("viridis.png", 2000, style=style)
```

A style can also be the name of a file that the window saved. Written as JSON to `surface.tif.style.json`, a style becomes the one that
the raster opens with, in the window too.

**Basemaps** are map tiles under the raster. They are downloaded when you ask for them, and only then:

```python
surface.save_picture("map.png", 2000, basemap="openstreetmap")

town = geotiffy.Basemap("Town map", "https://tiles.example.com/{z}/{x}/{y}.png", credit="Example town")
surface.save_picture("town.png", 2000, basemap=town)

for basemap in geotiffy.basemaps():
    print(basemap.key, basemap.credit, basemap.terms)
```

Show the credit of a service wherever you show a picture with its tiles, and keep to its terms. Downloaded tiles are kept on the disk for
as long as the service allows, in the same place as those of the window.

## Points, lines and polygons

`open_vector` reads a GeoJSON, Shapefile or DXF file whole and says what it holds. It knows the file by the ending of its name.
`picture` and `save_picture` draw all of it, with a margin of a few pixels for the points and outlines at its edge:

```python
fields = geotiffy.open_vector("fields.geojson")
print(fields.format, fields.feature_count, fields.crs, fields.bounds)
print([(column.name, column.kind) for column in fields.columns])
fields.save_picture("fields.png", 1000, style=geotiffy.VectorStyle("#0082c8", line_width=3, fill=0.5))
```

- A `VectorStyle` is one colour, as `#rrggbb`, the width of lines and outlines and the size of points in pixels, and how much of what
  lies below a polygon its fill hides, from 0 to 1.
- The file is read again for each picture, as it is on the disk then. One that would take more than 1 GB of memory is an error.
- On a map with rasters, such a file is a layer of a project, as below.

## Projects

A project is a map of several layers, from the top down. The window saves and opens the same files:

```python
project = geotiffy.Project([
    geotiffy.Layer("fields.geojson", style=geotiffy.VectorStyle("#0082c8", fill=0)),
    geotiffy.Layer("classes.tif", opacity=0.5),
    geotiffy.Layer("surface.tif", style=style),
    geotiffy.Layer(basemap="openstreetmap"),
])
project.save_picture("site.png", 2000)
project.save("site.geotiffy")

again = geotiffy.open_project("site.geotiffy")
again.layers[1].visible = False
again.view = (391000, 5818000, 392000, 5819000)                      # in the coordinates of the map
picture = again.picture((1000, 1000))
```

- `crs` is the coordinate system of the map. Without it, the map has that of the lowest raster, or else of the lowest file of points,
  lines and polygons.
- A GeoJSON, Shapefile or DXF file is known by its name. Without a `VectorStyle`, each such layer has another colour. For a file that
  names no coordinate system, `Layer("plan.dxf", crs=25833)` says what its numbers are in; without it they are taken to be in the system
  of the map.
- A project file names its files and holds their styles, not their pixels or shapes.
- A project that someone gives you can name any address and any computer. A basemap that Geotiffy does not know is left out, with a
  warning, until your script puts its own `Basemap` into the layers. Files on other computers are refused unless you open the project with
  `other_computers=True`.

## Long work

Everything that can take long has the option `progress`: a function that is told how much is done, from 0 to 1. Ctrl+C stops
the work, and so does an error in that function. No unfinished file stays.

```python
def show(done):
    print(f"{done:.0%}", end="\r")

surface.convert("web.tif", crs=3857, layout="cog", progress=show)
```

## Errors and warnings

What goes wrong in a file is a `geotiffy.Error`, whose text says why. A wrong argument is a `ValueError` or a `TypeError`, as usual in
Python. Some things work, but should not go unnoticed:

| Warning | What it says |
|---|---|
| `InexactConversion` | Places can be off after a change of coordinate system, and how far |
| `RoughPicture` | A picture comes from samples, since a large file has no overviews: `build_overviews` makes them |
| `IncompletePicture` | Tiles of a basemap are missing |
| `UnsavedEdits` | Edits were given up |
| `LossySave` | Saving an edited file took more from it than the edits did |

They are Python's usual warnings, so a script can make one an error or leave it out:

```python
import warnings

warnings.simplefilter("error", geotiffy.UnsavedEdits)
warnings.simplefilter("ignore", geotiffy.InexactConversion)
```

## Threads, processes and other libraries

- Threads can share a raster. They take turns with it, so open the file once for each thread to read at the same time.
- A process that was forked (as `multiprocessing` does on some systems) opens its files itself. A raster that is sent to another process is
  opened again there.
- It works beside rasterio and GDAL in one script: each has its own copy of GDAL, and neither changes the settings of the other.
