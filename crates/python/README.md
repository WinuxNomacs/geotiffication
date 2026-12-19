# Geotiffy

View, edit and analyse GeoTIFF files from Python. GDAL and PROJ are inside the package, so numpy is all that it brings along.

```
pip install geotiffy
```

It needs Python 3.11 or later, on Windows or on Linux with glibc 2.34 or newer (such as Ubuntu 22.04, Debian 12, Fedora 35 or
RHEL 9) with a 64-bit Intel or AMD processor, or on macOS 11 or newer with Apple silicon. There is no source package.

```python
import geotiffy

with geotiffy.open("surface.tif") as surface, geotiffy.open("ground.tif") as ground:
    print(surface.crs, surface.bounds)
    print(surface.at(13.4, 52.5, crs=4326).values)           # the values at a longitude and latitude

    heights = surface.read() - ground.read()                 # numpy arrays, with NaN where there is no data
    geotiffy.write("height.tif", heights, like=surface)      # in the same place as the surface

    surface.convert("small.tif", crs=4326, compression="zstd")
    surface.contours("lines.geojson", 5)
    surface.save_picture("surface.png", 2000)

with geotiffy.open("surface.tif") as surface, surface.edit() as edit:
    edit.set(98.5, polygons="lake.geojson")                  # with undo, and the file changes only here:
    edit.save(keep_old=True)
```

It also merges, calculates, reclassifies, fills gaps, measures volumes, profiles and zones, and draws maps with basemaps.

- [The guide](https://github.com/WinuxNomacs/geotiffy/blob/main/docs/python.md) goes through all of it.
- [The program](https://github.com/WinuxNomacs/geotiffy#install), with a window and a command line, has the same tools. It is a file of its
  own, and not part of this package.
- [What changed](https://github.com/WinuxNomacs/geotiffy/blob/main/CHANGELOG.md) in each version. Before 1.0, a new minor version
  can change the interface.
- [Questions and problems](https://github.com/WinuxNomacs/geotiffy/issues)

Licensed under the Apache License 2.0 or the MIT licence, at your option. `geotiffy.licences()` gives the notices of everything inside.
