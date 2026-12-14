# Command line

```
geotiffication                                 opens an empty window
geotiffication map.tif                         opens a file in the window
geotiffication info map.tif [--json]
geotiffication stats map.tif [--json]
geotiffication validate map.tif [--json]
geotiffication convert map.tif new.tif [--area ...] [--crs ...] [--numbers ...] [--compression ...] [--overwrite]
geotiffication merge below.tif above.tif ... new.tif [the options of convert]
geotiffication stack red.tif green.tif ... new.tif [the options of convert]
geotiffication fill map.tif new.tif [--distance ...] [the options of convert]
geotiffication overviews map.tif [--overwrite]
geotiffication picture map.tif map.png [--style ...] [--size ...] [--overwrite]
geotiffication help convert                    describes a command and its options
```

Results go to stdout. Errors and progress go to stderr, and progress only appears in a terminal.

| Exit code | Meaning |
|---|---|
| 0 | Done |
| 1 | It failed, or `validate` found damage. One line on stderr says why |
| 2 | The command line is wrong |
| 130 | Stopped with Ctrl+C |

In JSON, the values `NaN`, `Infinity` and `-Infinity` are written as text, since JSON has no such numbers. What is not
known is `null`.

Every command reads GeoTIFF, PNG, JPEG, ERDAS Imagine (`.img`) and ASCII grid (`.asc`) files, whatever their names are. New
files are always GeoTIFF files.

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
| `bands` | For each band: `type`, `nodata`, `block_width`, `block_height`, the number of `overviews`, and `opacity`: whether the band says how opaque the pixels are |
| `mask` | Whether a mask that is not a band marks pixels without data |

`centre` holds the `longitude` and `latitude` in WGS 84, and the `accuracy` of their conversion: about how many metres they can
be off, 0 when it is exact and `null` when it is not known. `missing_grid` is a correction grid that is not part of the
program and would make it more than twice as accurate: its `name` (the first one, if it takes several), and the `accuracy`
with it. It is `null` when there is none.

## stats

Reads the whole file, part by part, so its size does not matter. Pixels that hold no data (the nodata value, NaN or an
infinity) or are fully transparent do not count.

`bands` holds, for each band: `pixels`, `pixels_with_data`, `lowest`, `highest`, `mean` and `standard_deviation`. The
last four are `null` when no pixel counts. The standard deviation is that of the pixels themselves (divided by their
number, as GDAL does).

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

The source is only read. The result is written in a folder named `geotiffication-unfinished-...` beside the result, and
moved into place when it is complete, so a failure or Ctrl+C leaves an existing result as it was. Only when the program
is killed or the computer loses power does that folder stay behind. It can be deleted.

A file that holds several images is refused, since only the first would be copied.

## merge

Makes one file from several. The last name is that of the result. A file lies over those before it, and where it holds no data
they show through. Whole pixels are taken: when any of its bands holds data, all of them count.

- The result has the coordinate system of the first file, and the pixels of the file with the smallest ones. `--crs` and
  `--pixel-size` choose others. Files with other pixels or another coordinate system are converted.
- The files must have the same number of bands, the same kind of number (unless `--numbers` names one for the result), and the
  same palette, scale and unit. Otherwise it is an error that names the file.
- Places that no file covers get the nodata value of the first file that has one. Without one, a fraction becomes NaN there and
  a whole number is hidden by a mask.
- All files are open at the same time, so the number of files that the system allows is the limit.

All options of `convert` work here too. Before the result gets its name every block is read back, and its size, position,
coordinate system, bands and nodata value are checked. Its pixels are not compared with the sources.

## stack

Makes the bands of several files the bands of one, in the order of the files. The rules of `merge` apply, but the files may have
any number of bands, names and units of their own. An opacity band does not become a band: it hides the pixels of the others of
its file.

A pixel can hold data in some bands only, which a mask cannot say. So without a nodata value, whole numbers get one when
something can be missing: the highest that their kind holds, or the lowest for a kind with negative numbers.

Files without a position can be stacked when they have the same size.

## fill

Makes a new file in which pixels without data get a value from those around them: the mean of the nearest in each of four
quarters, the nearer ones counting more. `--distance` is how far away they may lie, in pixels: 100 by default and at most 1000.
Gaps that are farther from any data stay. Classes and palettes get the nearest value instead.

All options of `convert` work here too. The gaps are filled last, in the pixels of the result.

## overviews

Builds smaller copies of a file beside it (`map.tif.ovr`), so that programs show it quickly at every size. The file itself is
not changed. `--overwrite` replaces those that are beside it already. Without it, that is an error. The window does this by itself
for a file of 50 million pixels or more.

## picture

Draws the whole file as a PNG picture, in the file's own coordinate system. Places without data are see-through.

- `--style`: a style saved in the window. Without it, the style kept beside the file (`map.tif.style.json`) is used, and
  without that one the look in which the window first opens the file.
- `--size`: the longer side of the picture in pixels, 2000 by default and at most 10000. The picture never has more pixels
  than the file.
- `--overwrite`: replaces an existing result. Without it, that is an error.

A style that is damaged, made by a later version, or names a band that the file does not have is an error, also when it is
the one beside the file. The window opens such a file in its first look instead, and says why.

Of a large file without overviews only samples are read, so the picture is rough. A note on stderr says so, and the exit code
is still 0. Opening the file in the window once builds its overviews.
