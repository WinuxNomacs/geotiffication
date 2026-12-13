# Upcoming changes

## Phases (current and upcoming)

**Up next**

1. Core library and CLI: open and inspect

**Then**

2. Viewer
3. Analysis
4. Editing and safe writes

**Later**

5. Projects: several layers saved together
6. Python SDK
7. Packaging and first release (Windows, Linux)
8. macOS
9. Remote files (cloud-optimized GeoTIFF over HTTP)

**Done**

- Proof of the stack (2026-12-12): one program, on Windows and Linux, that opens a GeoTIFF with nothing else installed.
  Code in `crates/`, tests in `crates/core/tests` and `crates/geotiffication/tests`, results
  [below](#done-proof-of-the-stack).
- Project setup and stack research (2026-12-12): this file, `CLAUDE.md`, `README.md`.

The order and content of the open phases are a proposal. Each is planned with the user before it is built.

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

## Done: proof of the stack

**Goal:** show that the recommended stack delivers the one-file promise, or find out cheaply that it does not.

**Build:** a Cargo workspace with a core library and one program. `geotiffication info <file>` prints size, bands,
type, CRS and bounds. `geotiffication view <file>` opens a window that shows it. With no arguments (as when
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
`crates/geotiffication` (the program: CLI and app).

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

- `geotiffication info <file>` describes a file. Exit codes: 0 for success, 1 for a failure, 2 for a wrong command line.
- Every pixel reads back exactly in all eight lossless compressions, and files written by rasterio (GDAL 3.12.2) are
  described correctly.
- Damaged and truncated files give one error line: no crash and no hang in about 9,000 damaged variants, the slowest
  0.6 s. A file claiming 2,000,000,000 pixels a side is refused before memory is reserved.
- Not supported by this build: WebP, LZMA and JPEG XL compression, each of which needs one more library. Such a file
  gives an error that names the codec (seen with WebP). Decide with the user when planning the CLI.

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

- No "Open file" button yet, and a hole without data looks like a dark area (viewer).
- The program carries egui's fonts and other libraries whose notices must ship with it (packaging).
- PROJ can no longer read datum grids from disk, so conversions that need one (such as NAD27) can be less
  accurate. Decide with the user before the editing phase how to offer grids.
- Error messages inside the program hold source paths from the build machine. Release builds must not run in a folder
  with a personal name (packaging).

**Windows tools checked 2026-12-12:** Rust 1.100.1, Visual Studio Build Tools 18.13 (MSVC 19.52), CMake 4.4.4 and
SQLite 3.55.0.

## Open phases: proposed content

1. **Core library and CLI.** `info`, `stats` and `validate`, with readable and JSON output and documented exit codes.
2. **Viewer.** Pan and zoom on files larger than memory, overviews, band choice, stretch, colour maps, nodata, and the
   value and coordinates under the cursor.
3. **Analysis.** Histogram, profile along a line, band maths, hillshade, slope and aspect, zonal statistics.
4. **Editing and safe writes.** Metadata, CRS and nodata; crop, resample and reproject; pixel edits with undo; COG
   output.
5. **Projects.** Several rasters with their order, styling and view saved in one file. The format is open.
6. **Python SDK.** The core library is the Rust SDK from phase 1, with an API kept easy to wrap. This phase adds the
   Python package.
7. **Packaging and first release.** Downloads, checksums, signing and the release workflow. Signing can cost money, and
   workflows need the user's approval.
8. **macOS.** Needs a Mac to check the app by hand.
9. **Remote files.** Reading by HTTP range. Needs limits on where it may connect, since a file or project could name
    an internal address.

## Open decisions

- What a "project" contains (phase 5).

## Decisions

- 2026-12-12: Rust with GDAL built in, over Rust without GDAL and Go with GDAL.
- 2026-12-12: the SDK serves Rust first, then Python.
- 2026-12-12: licensed under MIT or Apache-2.0, at the user's choice.
- 2026-12-12: go ahead with this stack; the proof passed its checks on Windows and Linux.
