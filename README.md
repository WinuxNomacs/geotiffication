# geotiffication

View, edit and analyse GeoTIFF files from one self-contained program: a native desktop app, a command line for
automation, and an SDK for Rust and then Python, all on the same engine.

**Status: early development.** There are no downloads yet. So far it can describe a GeoTIFF from the command line
and show it in a window. The design and the order of work are in [upcoming-changes.md](upcoming-changes.md).

```
geotiffication info elevation.tif
geotiffication view elevation.tif
```

## Build it

You need [Rust](https://rustup.rs) 1.95 or later, a C++ compiler, CMake 3.22.1 or later, and the `sqlite3` command. On
Windows the compiler comes with the Visual Studio Build Tools (C++ workload).

```
cargo xtask fetch
cargo build --release
```

The first command downloads GDAL's source code. The first build compiles it and takes a few minutes. The program is then
in `target/release`.

## Goals

- **One file to run.** No GDAL, Python or runtime to install first.
- **Three ways in, one engine.** Anything the app can do to a raster is also available to scripts.
- **Platforms, in order of priority:** Windows and Linux, then macOS.

## Licence

Licensed under either the [Apache License 2.0](LICENSE-APACHE) or the [MIT licence](LICENSE-MIT), at your option.
