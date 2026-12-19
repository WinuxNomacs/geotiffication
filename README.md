![Geotiffy: view, edit and analyse GeoTIFFs. Three map layers float above each other, and the pixels of the uppermost rise into a mountain](assets/splash.jpg)

# Geotiffy

View, edit and analyse GeoTIFF files, and read PNG, JPEG, ERDAS Imagine and ASCII grid files, from one self-contained program: a native desktop app, a command line for
automation, and an SDK for Rust and Python, all on the same engine.

**Status: the first release.** Commands, their JSON and the Python interface can still change before 1.0, and the [changelog](CHANGELOG.md)
then says so. What comes next is in [upcoming-changes.md](upcoming-changes.md).

## Install

The files are on the page of the [latest release](https://github.com/WinuxNomacs/geotiffy/releases/latest). All of them hold the same
single program, with nothing else to install. Those for Windows and Linux are for 64-bit Intel and AMD processors, that for macOS (from the
release after 0.1.0 on) for Apple silicon.

| File | For |
|---|---|
| `geotiffy-...-windows-x64.msi` | Windows, with an installer: shortcuts, the file types, and the command `geotiffy` in every terminal |
| `geotiffy-...-windows-x64.zip` | Windows, without installing: unpack it anywhere and start `geotiffy.exe` |
| `geotiffy-...-linux-x64.tar.gz` | Linux with glibc 2.34 or newer, as in Ubuntu 22.04, Debian 12, Fedora 35 and RHEL 9 |
| `geotiffy-...-macos-arm64.dmg` | macOS 11 or newer on a Mac with Apple silicon: the application, signed and notarized by Apple |
| `pip install geotiffy` | Python 3.11 and later, on the same systems. It brings the library, not the program |

**Windows warns at the first start** ("Windows protected your PC"), since the files are not signed yet. Check the download as below if you
like, and then choose "More info" and "Run anyway".

**The installer** asks whether to install for you alone, which needs no administrator, or for everyone. A newer version replaces the one
that is there. Uninstalling leaves your settings and projects.

**To open `.tif` files with Geotiffy,** right-click one, choose "Open with" and "Choose another app", and then Geotiffy and "Always". Windows
lets no installer do this for you.

**On Linux,** unpack the archive anywhere and start `bin/geotiffy` in it. Unpacked into `~/.local`, it also gets an entry in the menu of
programs and opens projects with a double-click, once these have run:

```
tar -xzf geotiffy-0.1.0-linux-x64.tar.gz -C ~/.local --strip-components=1
update-mime-database ~/.local/share/mime
update-desktop-database ~/.local/share/applications
```

To remove it there, delete the files that `tar -tzf geotiffy-0.1.0-linux-x64.tar.gz` lists.

**On macOS,** open the disk image and drag Geotiffy to Applications. Projects then open with it from the Finder; for a `.tif`, choose
"Open With" and Geotiffy, or "Get Info", Geotiffy under "Open with" and "Change All". The commands are inside the application; to have
`geotiffy` in Terminal, link it onto your PATH:

```
sudo mkdir -p /usr/local/bin
sudo ln -s /Applications/Geotiffy.app/Contents/MacOS/geotiffy /usr/local/bin/geotiffy
```

**To check a download,** compare it with the file `SHA256SUMS` of the release (`sha256sum --check --ignore-missing SHA256SUMS`, or
`Get-FileHash` in PowerShell). With [GitHub's command line](https://cli.github.com), this proves that it was built from the code here:

```
gh attestation verify geotiffy-0.1.0-windows-x64.msi --repo WinuxNomacs/geotiffy
```

## Use it

```
geotiffy elevation.tif                 # shows it in a window
geotiffy fields.geojson                # also the points, lines and polygons of a GeoJSON, Shapefile or DXF file
geotiffy info elevation.tif            # size, bands, coordinate system and position
geotiffy info points.geojson           # points, lines, polygons and their columns, also of a Shapefile or DXF
geotiffy stats elevation.tif           # lowest, highest and mean value of each band
geotiffy profile elevation.tif --line 500000,4980000,501000,4981000   # heights along a line
geotiffy compare old.tif new.tif --tolerance 0.02     # whether two files hold the same, and how far they lie apart
geotiffy validate elevation.tif        # finds damaged parts
geotiffy convert elevation.tif cloud.tif --layout cog
geotiffy convert elevation.tif part.tif --polygons area.geojson --crs 3857
geotiffy edit elevation.tif new.tif --polygons lake.geojson --value 312.5   # or --no-data, --fill, --add, --smooth, --in-place, --nodata
geotiffy merge west.tif east.tif both.tif   # later files lie over earlier ones
geotiffy stack red.tif green.tif blue.tif colour.tif
geotiffy fill elevation.tif whole.tif --distance 20   # --smooth 10 evens out the seams in large gaps
geotiffy zones harvest.tif --polygons fields.geojson --name field   # mean, sum and more for each field
geotiffy volume surface.tif --polygons piles.shp --base plane       # cubic metres above the ground around each pile
geotiffy calculate "A - B" surface.tif ground.tif height.tif
geotiffy reclassify height.tif classes.tif --row 0,2,1 --row 2,10,2 --others nodata
geotiffy sieve classes.tif clean.tif --smallest 10   # removes small patches
geotiffy terrain slope ground.tif slope.tif           # or aspect, hillshade, ruggedness, roughness, position
geotiffy contours ground.tif contours.dxf --interval 1   # or .geojson, .shp
geotiffy colours ground.tif picture.tif               # as it looks on the map
geotiffy picture elevation.tif elevation.png
geotiffy picture survey.geotiffy survey.png           # a project: its layers in their styles
geotiffy picture fields.geojson fields.png            # points, lines and polygons
geotiffy picture elevation.tif town.png --basemap openstreetmap   # over map tiles downloaded for its area
```

[docs/command-line.md](docs/command-line.md) describes the commands, their JSON output and the exit codes.

## The map

Drop files on the window, or choose "Open" in the menu "File" (Ctrl+O). Each becomes a layer, which can be moved, hidden,
renamed and made see-through. Layers in other coordinate systems are placed where they belong.

"Save project" in the same menu keeps the layers, their order, names and styles, the map's coordinate system and the view in one
file (`map.geotiffy`), which opens in place of the map again, by "Open", a drop or a double-click (`geotiffy map.geotiffy`). Files in
the project's folder are named relative to it, so the folder can be moved or sent. A layer whose file is missing keeps its place and
style, and "Find the file" brings it back. The window asks before it opens files on other computers (`picture` needs
`--other-computers`), and before changes to a project are lost. "New" empties the map.

The window remembers its size and place, where its panels are, the folder each file dialog was last in, and the 10 files and
projects opened last ("Recent" in the menu "File", and a list on the empty map). They are kept in `%APPDATA%\geotiffy\data` on
Windows, `~/.local/share/geotiffy` on Linux and `~/Library/Application Support/geotiffy` on macOS; deleting that folder starts afresh. To carry them
along with the program, for example on a USB stick, make a folder `geotiffy-settings` beside it: everything that Geotiffy keeps
then goes there. The variable `GEOTIFFY_SETTINGS` can name any other file for them.

- GeoJSON, Shapefile and DXF files open as layers of points, lines and polygons, each in a colour of its own, over and under rasters
  and basemaps. They are placed in the coordinate system of the map, which the first raster sets. A file that names no coordinate
  system is taken to be in that of the map. Projects and saved pictures keep them. The lines that "Contours" writes become such a layer.
- Drag to move, turn the wheel to zoom. The arrow keys, `+`, `-` and Home (show everything) work too.
- Click to see the values of every layer at that place. "Measure length" and "Measure area" measure on the curved earth, not on
  the flat map. "Save picture" in the menu "File" writes what the map shows to a PNG file.
- "Compare with" in the "..." menu of a layer puts it beside another one, with a line between them that is dragged across the map. The space bar
  shows one after the other, "Same colours" gives both one range of values, and a click tells their difference. "Save picture" keeps the line.
- "Style" in the "..." menu of a layer opens a panel to choose how it looks: three bands in colour, one band in grey or in
  one of 15 colour ramps, or the palette of the file. The values at which the first and the last colour begin come from the
  whole file or from what the map shows, with or without outliers, or are typed in. Below each layer a legend shows what
  its colours stand for.
- A band can also be shown in classes, of equal steps or equal numbers of pixels, or with a colour for each of its values.
  Their limits, colours and names can be changed. Heights can be shown as a relief, lit from any side, alone or with colours.
- "Finishing" in the same panel changes brightness, contrast, saturation and gamma, smooths the pixels, and hides values
  that stand for no data.
- "Save" keeps the style beside the file, as `map.tif.style.json`, and the file opens in it from then on. A style can also
  be saved elsewhere, loaded for another file, or copied to another layer. "First look" goes back to the start.
- "Export" in the "..." menu of a layer makes a new file from it: the whole, a part drawn on the map or typed in, or the
  inside of polygons from a file, with another coordinate system, pixel size, order of bands, kind of number or compression.
  The panel shows how large the result will be before anything is written, and the new file becomes a layer.
- The same panel merges several layers into one file, as they cover each other on the map, or makes them the bands of one file.
  It can also fill small gaps without data from the pixels around them, with or without smoothing what it fills.
- "Analyse" in the "..." menu of a layer shows how often its values occur (a histogram), the values along a line drawn on the
  map, for several layers at once, or how many pixels and how much ground each value covers. Charts are in a panel below
  the map. The numbers can be saved as CSV, for spreadsheets.
- "Zones" sums up the values inside each polygon of a file, or for each class of another layer. "Volume" measures how much lies above
  and below a base, as for stockpiles and pits: a typed height, the ground as it is along a drawn outline, or another layer.
  "Compare" says whether two layers hold the same, and by how much their values differ.
- The same panel makes new files: "Calculate" works out a formula over any bands of any layers, such as `"surface@1" - "ground@1"`,
  "Reclassify" gives ranges of values new ones by a table, and "Remove small patches" cleans specks out of classes. Layers do not have
  to match: they are brought onto the same pixels first.
- "Terrain" finds the slope of the ground, the direction in which it falls, light and shadow, and how rough it is. "Contours" draws
  lines of equal height into a GeoJSON file, a Shapefile, or a DXF drawing for CAD. "Colours of the style" writes a layer as it
  looks on the map, in full resolution.
- "Edit" in the "..." menu of a layer changes the file itself: one pixel, all inside a drawn outline or the polygons of a file, or what
  a brush paints, get a new value or no data, are filled from the data around them (which removes a car or a tree drawn around from a
  surface; "Smooth what is filled" evens out the seams in large areas), raised or lowered, multiplied, or smoothed. It also corrects what the file says about itself: its coordinate system, the value for no data, the names and
  units of its bands, and its metadata. The map and every tool show the edits at once, and the file changes only with "Save" (Ctrl+S).
  "Undo" (Ctrl+Z) takes back any edit until the layer is closed, also after saving. "Keep the old file" leaves the old one beside the new.
- Old coordinate systems, such as NAD27, OSGB36 or ED50, are converted with the official correction grids of the USA, Canada,
  Britain, France, Spain, Germany, New Zealand and Australia (AGD66), which are part of the program. When a conversion is not
  exact, "Export", `convert` and `info` say how far off places can be, and whether another grid would do better.
- "Add a basemap" in the "..." menu of the panel "Layers" puts a map or satellite pictures under the layers ([more](#basemaps)).
- The bar at the bottom shows where the pointer is, the scale, and the coordinate system, which can be changed there.
- The panels can float over the map or dock at its left, right or lower side: drag them by their title, or use their "..." menu.
- A file of 50 million pixels or more gets smaller copies of itself (overviews) the first time it is opened, so that it
  shows quickly at every size. They are kept beside it, as `map.tif.ovr`, where QGIS and other programs that use GDAL find them
  too. Making them does not change the file itself. If the folder cannot be written, they last until the window closes.

## Basemaps

A basemap is a layer of map tiles downloaded from a service, under the rasters, in any coordinate system. Geotiffy lists two:
OpenStreetMap, and Sentinel-2 cloudless by EOX, satellite pictures of 2025 that are free for non-commercial use only. The address
of any other service that serves tiles by level, column and row (`https://tiles.example.com/{z}/{x}/{y}.png`) can be given too.

In the window, "Add a basemap" in the "..." menu of the panel "Layers" offers them, and "Another service..." adds one by its
address. Added services are kept in the settings, with the credit and the finest level typed in. A map that holds nothing but a
basemap shows the world. On the command line, `picture --basemap` takes the word of a listed service or an address; it does not
read the services added in the window.

- A service sees which area is looked at. Nothing is downloaded unless a basemap is asked for. A project with a basemap connects to
  a listed service only after a yes, asked once on each computer, and to any other only after "Add this service".
- Each service asks for its credit (for OpenStreetMap, "© OpenStreetMap contributors") to be shown with its tiles. A picture carries
  it in its `Copyright` text, and `picture` and "Save picture" remind of it. The window shows it at the bottom right of the map.
- Tiles are kept on the disk while their service says they are fresh, up to 500 MB, in `%LOCALAPPDATA%\geotiffy\tiles` on Windows,
  `~/.cache/geotiffy/tiles` on Linux and `~/Library/Caches/geotiffy/tiles` on macOS, or in `cache/tiles` beside the
  settings if those are kept elsewhere. Without a network, kept tiles are still used. Deleting the folder is safe.
- A service is asked for at most two tiles at once, and left alone as long as it asks to be, as
  OpenStreetMap's tile usage policy asks.
- A key after the `?` in the address of a service is never written into a project. One that is part of the path is, so look at
  such a project before you pass it on. Error messages hold neither, and the settings hold both, as they were typed. An address cannot
  hold a user name or a password.
- When tiles are missing, the basemap's row in "Layers" says why, and "Try again" asks for them at once.

## From Python

The package `geotiffy` brings the same engine to scripts, for Python 3.11 and later: it describes, reads, writes, edits and draws files, and
has the tools of the command line. `pip install geotiffy` brings it, along with numpy. [The guide](docs/python.md) goes through all of it.

```python
import geotiffy
import numpy as np

with geotiffy.open("surface.tif") as surface, geotiffy.open("ground.tif") as ground:
    print(surface.crs, surface.bounds, surface.bands[0].unit)
    print(surface.at(13.4, 52.5, crs=4326).values)       # the values at a longitude and latitude

    heights = surface.read() - ground.read()             # numpy arrays, with NaN where there is no data
    geotiffy.write("height.tif", heights, like=surface)  # in the same place as the surface

    part = surface.read(window=(0, 0, 512, 512))         # column, row, width, height
    small = surface.read(size=(800, 600))                # samples of everything
    surface.save_picture("surface.png", 2000)            # as it looks on the map
```

Each tool makes a new file or returns numbers, with the options that the command of the same name has:

```python
with geotiffy.open("surface.tif") as surface:
    surface.convert("small.tif", crs=4326, compression="zstd")
    surface.terrain("slope", "slope.tif")
    surface.contours("lines.geojson", 5)

    print(surface.stats().mean)
    heap = [(391100, 5818900), (391200, 5818900), (391200, 5818800), (391100, 5818800)]
    print(surface.volume(base="plane", outline=heap).above)                # cubic metres
    for field in surface.zones("fields.geojson", name="field"):
        print(field.name, field.mean, field.area)
    print(surface.compare("surface-2025.tif", 0.02).same)                  # whether all heights lie within 2 cm

geotiffy.calculate("A - B", ["surface.tif", "ground.tif"], "difference.tif")
geotiffy.merge(["west.tif", "east.tif"], "both.tif")
```

Edits can be undone, and the file stays as it is until they are saved. Projects are those of the window:

```python
with geotiffy.open("surface.tif") as surface, surface.edit() as edit:
    edit.set(98.5, polygons="lake.geojson")              # a level lake
    edit.fill(outline=heap, smooth=10)                   # the heap is gone, and the ground goes on
    print(edit.view().stats().mean)                      # before anything is saved
    edit.save(keep_old=True)

layers = [geotiffy.Layer("slope.tif", opacity=0.5), geotiffy.Layer("surface.tif")]
project = geotiffy.Project(layers)
project.save_picture("site.png", 2000)
project.save("site.geotiffy")
```

## Build it

You need [Rust](https://rustup.rs) 1.95 or later, a C++ compiler, CMake 3.22.1 or later, and the `sqlite3` command. On
Windows the compiler comes with the Visual Studio Build Tools (C++ workload).

```
cargo xtask fetch
cargo build --release
```

The first command downloads the source code of GDAL and PROJ, and the correction grids. The first build compiles them, which
takes several minutes. The program is then in `target/release`. `pip install ./crates/python` builds and installs the Python package.

`cargo xtask package --trial` puts it into a zip and an installer on Windows (which needs the .NET runtime 8 or later), into a
tarball on Linux, and into a disk image with `Geotiffy.app` on macOS, all in `dist`. Without `--trial` it makes the files of a release,
and refuses a program that names the folders of whoever built it; on macOS a release is also signed with a Developer ID and notarized,
as `GEOTIFFY_SIGN_IDENTITY` and `GEOTIFFY_NOTARY_PROFILE` say (or `GEOTIFFY_NOTARY_KEY`, `GEOTIFFY_NOTARY_KEY_ID` and
`GEOTIFFY_NOTARY_ISSUER` for a key of App Store Connect).

## Goals

- **One file to run.** No GDAL, Python or runtime to install first.
- **Three ways in, one engine.** Anything the app can do to a raster is also available to scripts.
- **Platforms, in order of priority:** Windows and Linux, then macOS on Apple silicon.

## Licence

Licensed under either the [Apache License 2.0](LICENSE-APACHE) or the [MIT licence](LICENSE-MIT), at your option.

The program contains the work of many others, such as GDAL and PROJ, the correction grids of the survey agencies
([NOTICES.md](NOTICES.md)), the colour ramps of Fabio Crameri, Nathaniel Smith and Stefan van der Walt, and egui. Their notices are in
[THIRD-PARTY.txt](THIRD-PARTY.txt), and inside the program: "About Geotiffy" in the menu "File", or `geotiffy licences`.
