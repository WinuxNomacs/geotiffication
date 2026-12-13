# Command line

```
geotiffication                                 opens an empty window
geotiffication map.tif                         opens a file in the window
geotiffication info map.tif [--json]
geotiffication stats map.tif [--json]
geotiffication validate map.tif [--json]
geotiffication convert map.tif copy.tif [--compression ...] [--layout ...] [--overwrite]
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

## info

What the file says about itself. Its pixels are not read.

| Field | Meaning |
|---|---|
| `file`, `file_size` | Full path, and size in bytes |
| `width`, `height` | In pixels |
| `compression` | Such as `DEFLATE`, or `null` for none |
| `crs` | `name` and `epsg` (`null` when the file gives no code). `null` without a coordinate system |
| `placement` | `west`, `south`, `east`, `north`, `pixel_width` and `pixel_height`, in the units of the coordinate system, and `centre` with its `longitude` and `latitude` in WGS 84. `null` without a position |
| `bands` | For each band: `type`, `nodata`, `block_width`, `block_height`, the number of `overviews`, and `opacity`: whether the band says how opaque the pixels are |
| `mask` | Whether a mask that is not a band marks pixels without data |

## stats

Reads the whole file, part by part, so its size does not matter. Pixels that hold no data (the nodata value, NaN or an
infinity) or are fully transparent do not count.

`bands` holds, for each band: `pixels`, `pixels_with_data`, `lowest`, `highest`, `mean` and `standard_deviation`. The
last four are `null` when no pixel counts. The standard deviation is that of the pixels themselves (divided by their
number, as GDAL does).

## validate

Reads every block (a tile or strip) of the bands, overviews and mask, and lists the damaged ones.

- With Deflate compression, nearly any change is found, through the checksum in each block.
- Other kinds of compression have no checksum, so damage shows only when a block no longer decodes. A changed pixel can
  go unnoticed.

`blocks` and `damaged` are counts. `damage` describes the first 100: `band` (`null` when the block holds all bands),
`overview` (0 for the band itself), `mask`, the pixels it holds (`x`, `y`, `width`, `height`), and a `message`.

## convert

Copies a GeoTIFF with another compression or layout. The pixels stay exactly the same: every one is compared with the
source before the copy gets its name.

- `--compression`: `deflate` (the default), `zstd` (quicker, but older programs cannot read it), `lzw` or `none`.
- `--layout`: `tiles` (the default), `strips`, or `cog` for a cloud-optimized GeoTIFF with overviews.
- `--overwrite`: replaces an existing result. Without it, that is an error.

The source is only read. The copy is written in a folder named `geotiffication-unfinished-...` beside the result, and
moved into place when it is complete, so a failure or Ctrl+C leaves an existing result as it was. Only when the program
is killed or the computer loses power does that folder stay behind. It can be deleted.

A file that holds several images is refused, since only the first would be copied.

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
