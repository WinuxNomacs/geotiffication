# Command line

```
geotiffy                                 opens an empty window
geotiffy map.tif                         opens a file in the window, also a GeoJSON, Shapefile or DXF file
geotiffy map.geotiffy                    opens a project in the window
geotiffy info map.tif [--json]
geotiffy stats map.tif [--histogram STEPS] [--values] [--json]
geotiffy profile map.tif --line X,Y,X,Y... [--line-crs EPSG] [--band N] [--json | --csv]
geotiffy compare old.tif new.tif [--tolerance DIFFERENCE] [--json]
geotiffy validate map.tif [--json]
geotiffy convert map.tif new.tif [--area ...] [--crs ...] [--numbers ...] [--compression ...] [--overwrite]
geotiffy edit map.tif new.tif | --in-place [--keep-old] [--value ... | --no-data | --fill | --add ... | --multiply ... | --smooth ...] [--polygons ...] [--nodata ...] ...
geotiffy merge below.tif above.tif ... new.tif [the options of convert]
geotiffy stack red.tif green.tif ... new.tif [the options of convert]
geotiffy fill map.tif new.tif [--distance ...] [--smooth ...] [the options of convert]
geotiffy calculate "A - B" surface.tif ground.tif new.tif [the options of convert]
geotiffy reclassify map.tif new.tif --row FROM,TO,NEW ... | --table FILE [--others ...] [--band N] [the options of convert]
geotiffy sieve map.tif new.tif --smallest PIXELS [--corners] [--band N] [the options of convert]
geotiffy terrain slope|aspect|hillshade|ruggedness|roughness|position ground.tif new.tif [the options of convert]
geotiffy colours map.tif new.tif [--style ...] [the options of convert]
geotiffy contours ground.tif lines.dxf --interval HEIGHT | --at HEIGHT,... [--base ...] [--band N] [--overwrite]
geotiffy overviews map.tif [--overwrite]
geotiffy picture map.tif map.png [--style ...] [--size ...] [--basemap ...] [--overwrite]
geotiffy picture map.geotiffy map.png [--size ...] [--basemap ...] [--other-computers] [--overwrite]
geotiffy picture areas.geojson map.png [--size ...] [--basemap ...] [--overwrite]
geotiffy licences                        prints the licences of geotiffy and of everything built into it
geotiffy help convert                    describes a command and its options
```

Results go to stdout. Errors and progress go to stderr, and progress only appears in a terminal.

| Exit code | Meaning |
|---|---|
| 0 | Done |
| 1 | It failed, or `validate` found damage. One line on stderr says why |
| 2 | The command line is wrong |
| 3 | `compare` found that the files differ |
| 130 | Stopped with Ctrl+C |

In JSON, the values `NaN`, `Infinity` and `-Infinity` are written as text, since JSON has no such numbers. What is not
known is `null`.

Every command reads GeoTIFF, PNG, JPEG, ERDAS Imagine (`.img`) and ASCII grid (`.asc`) files, whatever their names are. `info`,
`picture` and the window also read GeoJSON, Shapefile and DXF files, which they know by their names. New files are GeoTIFF files, but for the lines of `contours` and the picture of `picture`.

## info

What the file says about itself. Its pixels are not read.

| Field | Meaning |
|---|---|
| `file`, `file_size` | Full path, and size in bytes |
| `format` | `GeoTIFF`, `PNG`, `JPEG`, `ERDAS Imagine` or `ASCII grid` |
| `width`, `height` | In pixels |
| `compression` | Such as `DEFLATE`, or `null` for none |
| `crs` | `name` and `epsg` (`null` when the file gives no code). `null` without a coordinate system |
| `placement` | `west`, `south`, `east`, `north`, `pixel_width` and `pixel_height`, in the units of the coordinate system, and `centre` (see below). `null` without a position |
| `bands` | For each band: `type`, `name`, `unit`, `scale` and `offset` (a stored value stands for itself times the scale, plus the offset), `nodata`, `block_width`, `block_height`, the number of `overviews`, and `opacity`: whether the band says how opaque the pixels are |
| `mask` | Whether a mask that is not a band marks pixels without data |
| `metadata` | What else the file says, by name |

`centre` holds the `longitude` and `latitude` in WGS 84, and the `accuracy` of their conversion: about how many metres they can
be off, 0 when it is exact and `null` when it is not known. `missing_grid` is a correction grid that is not part of the
program and would make it more than twice as accurate: its `name` (the first one, if it takes several), and the `accuracy`
with it. It is `null` when there is none.

A GeoJSON file, a Shapefile or a DXF drawing (`.geojson`, `.json`, `.geojsonl`, `.geojsons`, `.ndjson`, `.shp`, `.dxf`) holds points, lines and polygons
instead of pixels, and has other fields. It is read whole:

| Field | Meaning |
|---|---|
| `file`, `file_size` | Full path, and size in bytes, with the files that belong to a Shapefile |
| `format` | `GeoJSON`, `GeoJSON lines`, `Shapefile` or `DXF` |
| `crs` | As above. DXF never names one |
| `extent` | `west`, `south`, `east` and `north` of all that it holds, or `null` |
| `features` | How many there are |
| `points`, `lines`, `polygons` | How many of them have points, how many lines, and how many polygons. One can have several of these |
| `without_place` | How many have no shape, or corners that are not numbers or lie farther away than any map reaches |
| `corners` | Points, and corners of lines and polygons, all together |
| `heights` | The `lowest` and the `highest`, or `null` without heights |
| `columns` | What the file knows about each: `name`, and `type`, which is `text`, `whole number` or `number` |

More than 1 GB, as a file or in memory, is an error, as is a drawing that asks for more than a million copies of its blocks.

## stats

Reads the whole file, part by part, so its size does not matter. Pixels that hold no data (the nodata value, NaN or an
infinity) or are fully transparent do not count.

`bands` holds, for each band: `pixels`, `pixels_with_data`, `lowest`, `highest`, `mean` and `standard_deviation`. The
last four are `null` when no pixel counts. The standard deviation is that of the pixels themselves (divided by their
number, as GDAL does). Values are those that the file stores, without a scale or an offset that it names.

- `--histogram STEPS` adds `histogram` to each band: `pixels`, the number of them in each of so many equal steps from the lowest
  value to the highest, and `edges`, one more than there are steps. A value on an edge counts for the step that begins there,
  and the highest for the last one, as numpy does it. `null` when no pixel counts. 65,536 steps at most.
- `--values` adds `values` to each band: every `value` that occurs, in rising order, with its number of `pixels` and the
  `area` that they cover. `area_in_square_metres` is `true` when the file has a coordinate system. The area is then that on the
  ground, which a map in degrees or in Web Mercator shows larger or smaller. Otherwise it is in square units of the file.
  More than 100,000 different values are an error: those are better counted in steps.

## profile

The values of a band along a line: one place for each pixel that the line passes, and one for each of its corners.

- `--line X,Y,X,Y...`: its corners, as easting and northing, or longitude and latitude. Coordinates are those of the file, or of
  the system with the EPSG code in `--line-crs`. The sides are straight on a map in that system.
- `--band`: counted from 1, which is the default.
- `--csv`: a table with the columns `distance`, `x`, `y` and `value`, with commas between them.

Each place has the value of the nearest pixel, as a click on the map shows it: with the scale and the offset that the file names.
Where there is no data, and beside the raster, it is `null`, and empty in a table. A line has 100,000 places at most, so on a
longer one they lie further apart than the pixels.

In JSON, `points` holds the `distance` from the start, `x`, `y` and `value` of each place. `distance_in_metres` is `true` when the
file has a coordinate system. The distance is then that on the ground, along the line. `unit` is that of the values, or `null`.

## zones

Numbers about the values in each of several zones. Either one is needed:

- `--polygons FILE`: each polygon of a GeoJSON file or a Shapefile is a zone. A pixel belongs to it when its middle lies inside.
  Where polygons lie over each other, a pixel counts for each of them. `--name COLUMN` says which column of the file names
  them. Without it they are called 1, 2 and so on, in the order of the file.
- `--zones FILE`: the pixels with the same value in another raster are one zone, such as a class. It may have other pixels or
  another coordinate system: it is brought onto the pixels of the first file, each of which gets the nearest value. `--zones-band`
  is its band. 100,000 zones at most. A rotated first file is brought onto an upright grid, so its values are then interpolated.

- `--band`: the band to sum up, counted from 1, which is the default.
- `--csv`: a table with commas, with the same names as in JSON.

In JSON, `zones` holds for each: `zone` (its name, or the value), `pixels`, `area`, `area_without_data`, `sum`, `mean`, `lowest`,
`highest`, `standard_deviation`, and for whole numbers `most_common`, the lowest one when there are several. Pixels without data
only count in `area_without_data`, as does the part of a polygon beside the raster, which is measured as one area however often its
outline crosses itself. Values are those that a click on the map
shows: with the scale and the offset that the file names. `area_in_square_metres` is as in [stats](#stats). `most_common` is `null`
for all when the zones hold more than 5 million different values together.

## volume

How much lies above a base and how much is missing below it, as for stockpiles, pits and earthworks. The base is one of:

- `--level HEIGHT`: the same height everywhere, in the unit of the surface.
- `--base plane|lowest|mean`: from the heights along the outline. `plane` is the tilted plane that comes closest to them, for a pile
  on a slope.
- `--against FILE`: another surface, such as the ground or an earlier survey, with `--against-band`. It is brought onto the pixels
  of the first file, or onto an upright grid if that one is rotated. The two may have other units.

Where to measure:

- `--outline X,Y,X,Y...`: its corners, as in [profile](#profile), with `--outline-crs`.
- `--polygons FILE`: each polygon on its own, with a base of its own, and `--name` as in [zones](#zones).
- Without either, the whole file. `--base` needs one of them.

`--band` and `--csv` are as in [zones](#zones).

In JSON, `volumes` holds for each outline: `outline` (its name), `above`, `below` (not negative), `net` (the first without the
second), `area`, `area_without_data`, `base_lowest` and `base_highest` in the unit of the surface, and `outline_with_data`: how much of
the outline, from 0 to 1, has the heights that the base follows from. `in_metres` is `true` when the file has a coordinate system.
Volumes are then in cubic metres and areas in square metres on the ground, also for a map in degrees. Otherwise a height counts as it
is, and areas are in square units of the file.

<a id="units"></a>
**Units of heights.** Heights count in the unit that the band names, and as metres if it names none. Known are metres, decimetres,
centimetres, millimetres and kilometres, and inches, feet, yards, fathoms and miles, also those of the US survey, in short or in
full. Any other unit is an error, here and in `terrain`, since a guess could be wrong without anyone noticing: `edit --unit`
changes what the file names.

## compare

Whether two files hold the same, and by how much their values differ. The exit code is 0 when they are the same, 3 when they differ, and
1 when they could not be compared, as for a damaged file.

```
geotiffy compare old.tif new.tif --tolerance 0.02
```

**The same** are files with the same size, place, coordinate system and number of bands, when every pixel has data in both or in neither, and
no two values lie further apart than `--tolerance`, which is 0 unless given. Compression, metadata, names, units, the kind of number and the
value for no data do not count. The last three are printed where they differ.

- Values are those that the bands stand for, with their scale and offset. Differences are the second file less the first.
- The same place means that no corner lies more than a hundredth of a pixel away.
- An infinity counts as no data, as in `stats`.
- With a tolerance, the rounding of the files is forgiven too, by at most a tenth of the tolerance: 100.02 less 100 is a little more than 0.02
  in a file with 32 bits.
- Whole numbers of 2^53 or more cannot be told apart, and are an error. Where such a number stands for no data, those right beside it can
  count as no data too.
- Files on other grids always differ. Their values are still compared where both lie, on the finer pixels of the two, as `calculate`
  does it. `resampled` is then `true`, unless the pixels lie on each other.
- Files that do not overlap, or of which only one says where it lies, give no values. `obstacle` says why.

In JSON, `same` is the answer, and `same_size`, `same_place`, `same_crs` and `same_number_of_bands` are parts of it. `bands` holds for each band that
both files have:

| Field | Meaning |
|---|---|
| `same` | Whether this band is the same |
| `pixels` | Those with data in both files |
| `different` | Those of them whose values lie further apart than the tolerance |
| `only_first`, `only_second` | Those with data in one of the files alone |
| `mean`, `root_mean_square` | Of all differences, also of those within the tolerance. `null` when no pixel has data in both |
| `largest` | The difference furthest from zero: `difference`, the `column` and `row` in the first file, counted from 0, and `x` and `y`, the middle of the pixel that was compared, in the coordinates of the first file. It is a smaller pixel when the second file is finer. `null` when there is no difference at all |

## validate

Reads every block (a tile or strip) of the bands, overviews and mask, and lists the damaged ones.

- With Deflate compression and in PNG files, nearly any change is found, through checksums.
- Other kinds of compression have no checksum, so damage shows only when a block no longer decodes. A changed pixel can
  go unnoticed.

`blocks` and `damaged` are counts. `damage` describes the first 100: `band` (`null` when the block holds all bands),
`overview` (0 for the band itself), `mask`, the pixels it holds (`x`, `y`, `width`, `height`), and a `message`.

## convert

Makes a new GeoTIFF from another. Without options it is a copy with Deflate compression. All changes happen in one go, so
pixels are resampled once at most.

What to keep:

- `--area W,S,E,N`: west, south, east and north. Whole pixels are kept, so the result can be up to a pixel larger on each
  side. Coordinates are those of the file, or of the system with the EPSG code in `--area-crs`. In a file without a
  position, pixels have a side of 1 and the top left corner is at 0, 0, so y counts down from 0: `0,-100,200,0` is the top
  left part of 200 by 100 pixels.
- `--polygons FILE`: the inside of the polygons in a GeoJSON file or Shapefile. Pixels with their middle outside hold no data.
- `--bands 3,2,1`: these bands, counted from 1, in this order.

What to change:

- `--crs EPSG`: the coordinate system. When places can be off by the conversion, a note on stderr says by how much in the
  middle of the result, and whether a correction grid that is not part of the program would do better.
- `--pixel-size`: the side of a pixel, in units of the result's system.
- `--resampling`: how new pixels are found: `nearest`, `bilinear`, `cubic`, `average` or `most-common`. By default `nearest`
  for classes and palettes, `average` when pixels become much larger, and `bilinear` otherwise.
- `--numbers`: the kind of number: `uint8`, `uint16`, `int16`, `uint32`, `int32`, `float32` or `float64`. Fractions are
  rounded for whole numbers.
- `--fit`: what to do with values that do not fit that kind: `refuse` (the default: it fails and says how many there are),
  `cut-off` (stores the nearest value that fits) or `stretch` (spreads a range over all values, and writes into the file how
  to get the old values back). The range is `--range LOW,HIGH`, or from the lowest to the highest value.

How to store it:

- `--compression`: `deflate` (the default), `zstd` (quicker, but older programs cannot read it), `lzw` or `none`. Two more lose
  detail: `jpeg` for photographs of 8 bits, with a `--quality` from 1 to 100 (90 by default), and `lerc` for heights, where no
  value changes by more than `--tolerance`.
- `--layout`: `tiles` (the default), `strips`, or `cog` for a cloud-optimized GeoTIFF with overviews.
- `--overwrite`: replaces an existing result. Without it, that is an error.

Before the result gets its name it is read back. Where pixels keep their values, every one is compared with the source.
With `lerc`, every one must lie within the tolerance. Otherwise every block must be readable, and the size, position,
coordinate system, bands and nodata value must be what was asked for.

The source is only read. The result is written in a folder named `geotiffy-unfinished-...` beside the result, and
moved into place when it is complete, so a failure or Ctrl+C leaves an existing result as it was. Only when the program
is killed or the computer loses power does that folder stay behind. It can be deleted.

A file that holds several images is refused, since only the first would be copied.

## edit

Changes pixels, or what the file says about itself. The result is a new GeoTIFF file, which keeps the compression and the
layout of the old one, its overviews and everything that is not changed.

```
geotiffy edit ground.tif new.tif --polygons lake.geojson --value 312.5
geotiffy edit photo.tif new.tif --polygons border.shp --no-data
geotiffy edit ground.tif --in-place --nodata -9999 --unit m --assign-crs 25832
geotiffy edit ground.tif new.tif --polygons cars.geojson --fill
geotiffy edit ground.tif --in-place --everywhere --add=-0.35
```

**Which file.** The new one, or with `--in-place` the file itself: the new version is written beside it, checked, and then takes its
place in one step. Until then the old one is as it was. `--keep-old` keeps that beside it, as `ground.old.tif`. PNG, JPEG, ERDAS
Imagine and ASCII grid files can only be edited into a new file.

**Pixels.** `--value` gives them a value, or one for each band (`--value 255,0,0`), with the scale and offset of the band counted
in. Whole numbers are rounded, and what the file cannot hold is refused. `--no-data` takes their data away. Or the new values are
worked out from the old ones:

| Option | The pixels get |
|---|---|
| `--fill` | Values from the data around them, as `fill` gives them: the mean of the nearest in each of four quarters, the nearer counting more, or the nearest value for classes and palettes. All the chosen pixels change, so that an object drawn around is gone; `--only-gaps` fills only those without data, and with `--everywhere` that is always so. `--distance` is how far the data may lie, from 1 to 1000 pixels: by default far enough to reach the middle of the chosen pixels, or 100 for gaps. Pixels with no data near enough stay as they were, and the command says how many. With `--smooth PIXELS` beside it, what was filled is then smoothed, and nothing else |
| `--add VALUE` | What they mean plus this, one value for all bands or one for each (`--add=-0.35`, `--add 10,0,0`) |
| `--multiply FACTOR` | What they mean times this, in the same way |
| `--smooth PIXELS` | The mean of the pixels with data at most this many pixels away, from 1 to 50, the nearer counting more (a bell curve whose standard deviation is half that). Pixels around those chosen count but stay. Classes and palettes are refused: sieve is for them |

Pixels without data stay so, except with `--fill`. Values that the file cannot hold are cut off at its lowest or highest, and a value
that would be the nodata value gets the one beside it; the command says how many were cut off. Which pixels:

| Option | Changes |
|---|---|
| `--polygons FILE` | Pixels whose middle lies inside the polygons of a GeoJSON file or Shapefile |
| `--area W,S,E,N` | Pixels that touch this area. `--area-crs EPSG` when it is in another system than the file |
| `--pixel COLUMN,ROW` | One pixel, counted from 0 from the top left corner |
| `--everywhere` | All of them |

`--bands 1,3` leaves the other bands as they are. Overviews in the file or beside it follow the pixels.

A file that cannot say which pixels have no data learns to: it gets a nodata value that no pixel has, or a mask when there is none
or when the file holds JPEG. The command says which.

**Description.** It is changed before the pixels are.

| Option | Changes |
|---|---|
| `--assign-crs EPSG` | The system that the coordinates are in, when the file names a wrong one or none. The pixels stay: `convert --crs` converts them |
| `--nodata VALUE` or `none` | The value that marks pixels without data. With `--replace-nodata`, those that have the old one get the new one, otherwise they count as data |
| `--scale`, `--offset`, `--unit` | For all bands, or for one: `--scale 2=0.1` |
| `--name 1=red` | The name of a band |
| `--metadata NAME=TEXT` | An entry of the metadata. Without a text, it is taken away |

The last four can be given several times.

**JPEG.** In a GeoTIFF file that holds JPEG, the blocks with changed pixels are compressed again, and lose a little detail. The others
stay as they are. If it was cloud-optimized it is not any more, since that would take compressing all of it again. This is the same
for a new file, and a note on stderr says so.

**Size.** What the changed blocks took before stays in the file as unused space, so it never gets smaller. `convert` writes a compact
one.

## merge

Makes one file from several. The last name is that of the result. A file lies over those before it, and where it holds no data
they show through. Whole pixels are taken: when any of its bands holds data, all of them count.

- The result has the coordinate system of the first file, and the pixels of the file with the smallest ones. `--crs` and
  `--pixel-size` choose others. Files with other pixels or another coordinate system are converted.
- The files must have the same number of bands, the same kind of number (unless `--numbers` names one for the result), and the
  same palette, scale and unit. Otherwise it is an error that names the file.
- Places that no file covers get the nodata value of the first file that has one. Without one, a fraction becomes NaN there and
  a whole number is hidden by a mask. When that value is a real one in another file, such as a class 0, it stays: NaN, a mask or
  another number that no pixel holds then says where data is missing.
- All files are open at the same time, so the number of files that the system allows is the limit.

All options of `convert` work here too. Before the result gets its name every block is read back, and its size, position,
coordinate system, bands and nodata value are checked. Its pixels are not compared with the sources.

## stack

Makes the bands of several files the bands of one, in the order of the files. The rules of `merge` apply, but the files may have
any number of bands, names and units of their own. An opacity band does not become a band: it hides the pixels of the others of
its file.

A pixel can hold data in some bands only, which a mask cannot say. So without a nodata value, whole numbers get one when
something can be missing: the highest that their kind holds, or the lowest for a kind with negative numbers. A pixel with data that
holds this value gets the one beside it. When the nodata value of one file is a real value in another, the result gets another
nodata value that no pixel holds, and it is an error when neither the highest nor the lowest is free: `--numbers` then names a
larger kind.

Files without a position can be stacked when they have the same size.

## fill

Makes a new file in which pixels without data get a value from those around them: the mean of the nearest in each of four
quarters, the nearer ones counting more. `--distance` is how far away they may lie, in pixels: 100 by default and at most 1000.
Gaps that are farther from any data stay. Classes and palettes get the nearest value instead.

In a large gap that leaves seams, where one nearest pixel gives way to the next. `--smooth PIXELS`, from 1 to 50, evens them out: each
filled pixel gets the mean of those at most that many pixels away, the nearer counting more (a bell curve whose standard deviation is half
that). Pixels that had data count, but stay exactly as they were. 10 is a good start. Classes and palettes cannot be smoothed.

All options of `convert` work here too. The gaps are filled last, in the pixels of the result.

## calculate

Works out a formula for every pixel and writes the results to a new file with one band. The formula comes first, in quotes, then
the files, then the result.

```
geotiffy calculate "A - B" surface.tif ground.tif height.tif
geotiffy calculate "(A@4 - A@1) / (A@4 + A@1)" photo.tif ndvi.tif
geotiffy calculate "if(surface - ground > 2, 1, 0)" surface.tif ground.tif high.tif
geotiffy calculate "\"first survey@1\" + 0.5" "first survey.tif" raised.tif
```

**Files.** `A` is the first file, `B` the second, and so on. A file also goes by its name without the ending, in quotes when it
is not only letters, digits and `_`. Windows PowerShell 5.1 takes such inner quotes away: use the letters there. `A@2` is the second band of the first file; without `@` it is the first one.

**Values** are those that a click on the map shows, with the scale and the offset that the file names. Where one of the values
is missing, the result is missing too. Only the part of `if()` that is taken has to be there, and `ifmissing(B, 0)` gives
missing values another one. Division by zero, and roots and logarithms of negative numbers, give no data.

| In a formula | Meaning |
|---|---|
| `+` `-` `*` `/` `^` | `^` is "to the power of" and comes first: `-2^2` is -4 |
| `<` `<=` `>` `>=` `=` `<>` | 1 when it is true, otherwise 0. `==` and `!=` work too |
| `AND` `OR` `NOT` | Everything but 0 is true |
| `if(test, then, else)` | One of two values |
| `ifmissing(a, other)` | The other value where there is no data |
| `min(a, b, ...)` `max(a, b, ...)` | The lowest, the highest |
| `abs(a)` `sqrt(a)` `exp(a)` `ln(a)` `log10(a)` | Without its sign, the root, e to the power of it, the logarithms |
| `sin(a)` `cos(a)` `tan(a)` `asin(a)` `acos(a)` `atan(a)` `atan2(y, x)` | Angles in radians |
| `round(a)` `round(a, step)` | To whole numbers, or to multiples of the step |
| `rescale(a, low, high, newlow, newhigh)` | Moves the range from low to high onto the new one |
| `pi` `nodata` | 3.14159..., and no value |

**The result** lies where the formula can have values: for `A - B` that is where the files overlap. It has the coordinate system
of the first file that the formula uses, and the pixels of the one with the smallest. `--crs` and `--pixel-size` choose others.
It holds 32-bit fractions, 64-bit ones when a file has whole numbers of 32 bits or 64-bit numbers, and 8-bit whole numbers when
the formula ends in a comparison. `--numbers` chooses another kind. A result without a single value is an error.

A mistake in the formula is an error that says at which character it is. A formula has 10,000 characters at most.

## reclassify

Gives the values of a band new ones, by a table.

- `--row FROM,TO,NEW`: values from the first number up to the second one become the third. A value on a limit belongs to the row
  that begins there. A limit that is left empty is none, so `--row ,100,1` is about all values below 100. Where both limits are
  the same, the row is about that value alone. A limit means the number that the file stores for it: 0.3 finds the 0.3 of a file
  with 32-bit fractions, or a 3 in a band with the scale 0.1. `nodata` as the new value removes values. Can be given many times, up to 1,000.
- `--table FILE`: a CSV file with such rows instead, or with two columns, an old value and a new one. The first line may hold
  titles. With semicolons or tabs between the cells, numbers may have a decimal comma.
- `--others`: what happens to values that no row is about: `keep` (the default) or `nodata`.
- `--band`: counted from 1, which is the default.

The result has the smallest kind of number that holds all new values, unless `--numbers` names one. Rows that are about the same
values are an error.

## sieve

Removes small patches of equal values, such as specks in classes. Each gets the value of the largest patch beside it, if that one is
large enough to stay. A patch that has only other small ones or pixels without data beside it stays as it is, so an area that
consists of specks keeps them.

- `--smallest PIXELS`: patches with fewer pixels than this go. 2 or more.
- `--corners`: pixels that share only a corner belong to one patch too.
- `--band`: counted from 1, which is the default.

It takes whole numbers. For fractions, name a kind of whole number with `--numbers`, or reclassify the file first. Pixels
without data stay as they are. A file with more than 80 million patches is refused, since they would need several gigabytes of
memory.

All three commands take the options of `convert`, but for `--bands`. Before the result gets its name every block is read back,
as with `merge`.

## terrain

Works out the shape of the ground from the heights in a band: each pixel from its own height and those of the eight around it.

| | Result |
|---|---|
| `slope` | How steep the ground is, in degrees, or with `--percent` in percent, where 100 is as steep as 45 degrees |
| `aspect` | The direction in which the ground falls, in degrees clockwise from the top of the map. Level ground has none |
| `hillshade` | Light and shadow, from 1 to 255, and 0 for no data |
| `ruggedness` | How much the heights around a pixel differ from its own: the root of the sum of the squares (Riley, 1999) |
| `roughness` | The highest of the nine heights, less the lowest |
| `position` | How much higher a pixel lies than the mean of those around it. Negative in hollows |

- `--direction`, `--height` and `--exaggeration` are for `hillshade`: where the light comes from (315, the top left), how high it
  stands above the horizon (45 degrees), and how many times higher the ground is made (1).
- `--band`: counted from 1, which is the default.

Distances are metres on the ground, also for files in degrees or in Web Mercator. Heights count in the [unit](#units) that the band
names. The outermost pixels, and those beside gaps, get values too: the ground is taken to go on there
as it does on the other side.

## colours

Writes a file as it looks on the map, in red, green and blue, with every pixel it has. `--style` names a style that the window has
saved. Without it, the style beside the file is used, or else the look that a file has when it is first opened. Where pixels can
be without data or hidden by the style, a fourth band holds the opacity.

`terrain` and `colours` take the options of `convert`, but for `--bands`.

## contours

Draws lines along which a band has the same height. The ending of the result says what it becomes:

| Ending | Result |
|---|---|
| `.geojson` `.json` | GeoJSON, in longitudes and latitudes of WGS 84, as its standard asks |
| `.shp` | A Shapefile, in the coordinate system of the file. It is several files that belong together |
| `.dxf` | A drawing for CAD programs, with the unit of the coordinate system. DXF has no place for the system itself |

- `--interval`: the height from one line to the next. `--base` is a height that has a line, from which the others are counted (0).
- `--at`: lines at these heights alone, with commas between them.
- `--band`: counted from 1, which is the default.
- `--area`, `--area-crs`, `--polygons`, `--crs`, `--pixel-size` and `--resampling` work as in `convert`. A larger pixel size gives
  smoother and fewer lines.
- `--overwrite` replaces a result that exists, with all files of a Shapefile.

Each line has its height in the field `ELEV` (not in DXF, where the lines are in the layer `CONTOURS`), and as the third coordinate
of its points. Heights are those at the middle of each pixel, so lines end half a pixel before the edge of the data. More than
10,000 heights are an error, and so is a result without a line. The program notes it when a drawing is in degrees.

## overviews

Builds smaller copies of a file beside it (`map.tif.ovr`), so that programs show it quickly at every size. The file itself is
not changed. `--overwrite` replaces those that are beside it already. Without it, that is an error. The window does this by itself
for a file of 50 million pixels or more.

## picture

Draws the whole file as a PNG picture, in the file's own coordinate system. Places without data are see-through. The name of the
picture ends in `.png`.

Given a [project](#projects) (a name ending in `.geotiffy`), it draws the project's shown layers over each other, each with its style
and opacity, over the part of the map the project shows, in the map's coordinate system. `--style` is then an error. A layer whose file
is missing or cannot be read is an error too, which names the file.

Given a GeoJSON, Shapefile or DXF file, it draws all its points, lines and polygons in one colour, in the file's own coordinate
system, or by its bare numbers when it names none. `--size` is then the longer side itself, with a margin of a few pixels in it, so
that points and outlines at the edge are whole, and `--style` is an error. The file is read whole, so one that would take more than
1 GB of memory is an error, and so is one that holds nothing with a place. A project without a view is drawn with the same margin
around its vector layers.

On Windows, a project can name files on other computers (`\\server\maps\a.tif`), and opening one offers that computer your login. Such a
project is an error that names the computers, also when the layer is not shown, unless `--other-computers` is given. The computer that
the project itself lies on does not count.

- `--style`: a style saved in the window. Without it, the style kept beside the file (`map.tif.style.json`) is used, and
  without that one the look in which the window first opens the file.
- `--size`: the longer side of the picture in pixels, 2000 by default and at most 10000. The picture never has more pixels
  than the file, or than the finest layer of a project.
- `--basemap`: map tiles downloaded from a service and drawn under everything, in the coordinate system of the file or the map:
  `openstreetmap`, `sentinel-2-cloudless` (satellite pictures of 2025, for non-commercial use only), or the address of another
  service, with `{z}`, `{x}` and `{y}` where the level, column and row of a tile go
  (`https://tiles.example.com/{z}/{x}/{y}.png`). A file without a coordinate system is then an error.
- `--other-computers`: opens the files of a project that lie on other computers. Give it only for a project you trust.
- `--overwrite`: replaces an existing result. Without it, that is an error.

Tiles of a basemap are kept on the disk and used again while their service says they are fresh, so a tile is downloaded once:
in `%LOCALAPPDATA%\geotiffy\tiles` on Windows, `~/Library/Caches/geotiffy/tiles` on macOS and `$XDG_CACHE_HOME/geotiffy/tiles`
(or `~/.cache/geotiffy/tiles`) on Linux, or in `cache/tiles` beside the settings if those are kept elsewhere: in a folder
`geotiffy-settings` beside the program, or in the file that `GEOTIFFY_SETTINGS` names. The oldest are deleted past 500 MB. Without a network, kept tiles are used however old they are. A tile that cannot be had leaves its place
see-through, with a coarser tile enlarged when there is one, and a note on stderr says how many are missing; the exit code is still 0.
The picture carries the credit its services ask for in its `Copyright` text, and a note on stderr asks to show it wherever the
picture is shown. A service is asked for at most two tiles at once, and left alone as long as it asks to be, or for a minute
when it did not answer 8 times in a row.

A style that is damaged, made by a later version, or names a band that the file does not have is an error, also when it is
the one beside the file. The window opens such a file in its first look instead, and says why.

Of a large file without overviews only samples are read, so the picture is rough. A note on stderr says so, and the exit code
is still 0. [`geotiffy overviews`](#overviews) builds them, and so does opening the file in the window.

## Projects

The window saves a map as a project: a JSON file ending in `.geotiffy`. It opens one given on the command line too
(`geotiffy map.geotiffy` or `geotiffy view map.geotiffy`). Other programs may write one:

```json
{
  "geotiffy_project": 3,
  "crs": { "name": "WGS 84 / UTM zone 17N", "epsg": 32617, "definition": { "type": "ProjectedCRS", "...": "PROJJSON" } },
  "view": { "west": 500050, "south": 4499500, "east": 500450, "north": 4499900 },
  "layers": [
    { "file": "data/fields.geojson", "name": "Fields", "shown": true, "opacity": 1, "vector": { "colour": "#e6194b", "line_width": 1.5, "point_size": 6, "fill": 0.25 } },
    { "file": "data/hills.tif", "name": "Hills", "shown": true, "opacity": 0.5, "style": { "geotiffy_style": 1, "...": "as in a style file" } },
    { "name": "Town map", "shown": true, "opacity": 1, "basemap": { "name": "Town map", "address": "https://tiles.example.com/{z}/{x}/{y}.png", "finest_level": 19, "credit": "Example town" } },
    { "name": "OpenStreetMap", "shown": true, "opacity": 1, "basemap": { "service": "openstreetmap" } }
  ]
}
```

- `layers` go from the top down, at most 1000.
- `file` is relative to the project's folder, with forward slashes, for a file inside that folder, and the full name for any other.
- `crs` is the map's coordinate system, as PROJJSON in `definition`, or else by its `epsg` code alone. `null` lets the first layer set it.
- `view` is the part of the map in view, in its coordinate system, or `null`.
- `style` is what a style file holds.
- A layer has either `file` and `style` (a raster), or `file` and `vector` (a GeoJSON, Shapefile or DXF file, known by the ending
  of its name), or `basemap`.
- `vector` is how points, lines and polygons look: `colour` as `#rrggbb`, `line_width` (0 to 100 pixels) for lines and outlines,
  `point_size` (0 to 100 pixels) across a point, and `fill`, how much of what lies below a polygon hides, from 0 to 1. For a file
  that names no coordinate system, `crs` (as that of the map) says what its numbers are in; without it they are taken to be in the
  system of the map.
- A basemap names a service Geotiffy lists by its word in `service`
  (`openstreetmap` or `sentinel-2-cloudless`), or another by `name`, `address`, `finest_level` (at most 22, 19 when left out)
  and `credit`. The address is kept without what follows its `?`, so a key there never goes into the project. A key before the `?`, as in a path, does.
- A project with a vector layer is version 3 and one with a basemap version 2; any other is still written as version 1, so that
  earlier versions of Geotiffy open what they can show.

`picture` draws the basemaps of listed services. A basemap of a service that a user added is left out, and a note on stderr
says so: the command line does not know the services added in the window, and the project holds no key.

A project that is damaged, made by a later version, or has a number out of its range is an error that names the project.
