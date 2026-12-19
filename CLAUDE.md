# CLAUDE.md

Geotiffy: one cross-platform program to view, edit and analyse GeoTIFF files, as a native desktop app, a CLI
and an SDK (Rust and Python). Windows and Linux come first, then macOS.

Stack: Rust, with GDAL and PROJ linked statically, and egui for the app.

## State

The stack is proven. [upcoming-changes.md](upcoming-changes.md) holds the phases, the stack research, the
decisions and the results so far.

## Working here

- Claude may push `main` and branches of this repository without asking (the user, 2026-12-12), once they are tested and checked for personal data. Tags, releases and
  force-pushes still need a yes each time.

## Environment

Building GDAL and PROJ from source needs more than Rust: a C++ compiler, CMake 3.22.1 or later, and the `sqlite3`
command on `PATH`. On Windows, use the MSVC Rust toolchain with the Visual Studio Build Tools (C++ workload).

```
cargo xtask fetch                            # once, and when downloads.rs changes: GDAL, PROJ and the datum grids
cargo build --release
cargo nextest run
cargo clippy --all-targets -- -D warnings
cargo fmt --all --check
cargo deny check
cargo xtask package --trial                  # the files of a release in dist, from the built program: zip and MSI, or tarball
cargo xtask notices                          # after a change of a library: writes THIRD-PARTY.txt (needs cargo-about, and says how to get it)
uv run --no-editable --project crates/python pytest crates/python    # builds the Python package, and tests it
uv run --no-editable --project crates/python ruff check crates/python    # and: ruff format crates/python
uv run --no-editable --project crates/python mypy --config-file crates/python/pyproject.toml crates/python/geotiffy
```

For quick loops, compile only our own crates without optimising, which takes seconds. One test times out that way, so finish with the plain command above:

```
cargo nextest run --release --locked --config profile.release.package.geotiffy.opt-level=0 --config profile.release.package.geotiffy-core.opt-level=0 -p geotiffy-core -E 'test(features)'
```

The first build of each profile compiles GDAL and PROJ and takes minutes; later ones take seconds. Run it in the background or
without a time limit, so that it is not cut off.

Linux builds and tests run in a container of the oldest supported system, from PowerShell or bash at the repo root:

```
docker build -t geotiffy-build:el9 docker/build-el9
docker run --rm -v "${PWD}:/src:ro" -v geotiffy-cargo-el9:/cache geotiffy-build:el9 cargo nextest run --release --locked
docker run --rm -v "${PWD}:/src:ro" -v geotiffy-cargo-el9:/cache geotiffy-build:el9 uv run --locked --no-editable --project crates/python pytest crates/python
```

The tarball for Linux is made there too: make `dist`, and add `-v "${PWD}/dist:/src/dist"` to `docker run` for `cargo xtask package`.

After a change to the app, use the `check-window` skill: the tests draw without a real window and miss driver crashes.

## Structure

- `crates/core`: the engine. No GDAL types in its public API. Long work reports through `job.rs`, every file is
  written through `new_file.rs`, and `web.rs` is the only place that uses the network.
- `crates/geotiffy`: the program: command line (`main.rs` and a file for each command) and window (`app/`).
- `crates/core/tests`: one program for all files (`main.rs` names them), since each program has GDAL in it and takes seconds to link and start.
- `docs/command-line.md`: the commands. Scripts depend on its JSON names and exit codes, so change them with care.
- `docs/python.md`: the guide to the Python package. A test runs its examples, and those of the README and of `crates/python/README.md`,
  which is the page of the package on PyPI.
- `CHANGELOG.md`: what changed for users. The section of a version is also the text of its release, and the tag needs one.
- `crates/gdal-src`: builds the official releases of GDAL and PROJ, with datum grids and a newer libpng inside, and replaces the
  crates.io package of that name. To update one, change its version and checksum in `downloads.rs`. `border.rs` changes two grids and
  PROJ's database: after an update of PROJ the build stops once and prints a new checksum for it, and check whether it still needs `reopen_after_fork`. After an update of GDAL, check whether it still needs
  `renew_png`, `repair_readers`, `refuse_named_files`, `repair_threads` and `repair_lerc` in `build.rs`.
- `crates/python`: the Python package, with PyO3 and maturin. It only translates between Python and the engine.
- `THIRD-PARTY.txt`: the notices of everything built in, which every copy of the program carries (`licences.rs` in the core). The lists in
  `crates/xtask/src/notices.rs` name what is not written in Rust.
- `assets`: the icon, and the pictures of the installer. After a change to `icon.svg`, run `make_icons.py`.
- `installer`: what the packages hold besides the program: the Windows installer (`geotiffy.wxs`, whose upgrade code must never change),
  the files for Linux desktops, and `Geotiffy.app`'s `Info.plist` for macOS (whose identifier must never change either). `crates/xtask/src/package.rs` makes the packages. Never install a trial on the user's machine without asking.
- `crates/test-files`: writes the synthetic GeoTIFFs the tests use.
- `crates/xtask`: development commands.
- `cmake/toolchain.cmake`: settings for every C and C++ library, read through `.cargo/config.toml`.

## Rules for this repo

- **The name is Geotiffy, with a capital G,** wherever people read it as a name: window, menus, messages, installer, shortcuts, documents.
  Code keeps its own conventions, which is `geotiffy`: the command and its `--version`, packages, files, folders, identifiers, project files.
- **One engine.** Raster logic lives in the core library. The app, CLI and SDK call it and hold no raster logic of
  their own, so a feature in one is reachable from the others.
- **One file to run.** A dependency that makes the user install something, or ship a file beside the program, needs
  the user's agreement first.
- **Never load a whole raster by default.** Files can be larger than memory: read by window or tile, and use
  overviews for display.
- **Never damage the source file.** Edits are written to a new file, checked, then swapped in. An interrupted or
  failed write leaves the original as it was.
- **Wait for threads in a way a forked process can use.** Join them (`join_all` in `compute.rs`), or wait on a `Condvar` made for the
  wait. Never let the end of `thread::scope` or a channel wait: on macOS they park on a semaphore that each thread makes once, and a process
  forked by Python is stopped by the system when it waits on its copy.
- **Rasters are untrusted input.** Bound sizes and allocations taken from headers; a malformed file is an error
  message, never a crash.
- **Test data is synthetic and generated by the tests.** This repo is public: never commit a real raster, since its
  georeferencing and metadata identify real places. Local samples go in `data/` (ignored). One exception, allowed by
  the user: files from the Aukerman drone dataset, which is already public under CC0
  (`crates/core/tests/data/README.md`). Commit small pieces, not the full files.
- **Check results against a reference:** compare raster and CRS output with GDAL and PROJ, with the tolerance
  written in the test.

## What a push publishes

The repo is public, so a push publishes the code and its whole history. An ordinary push starts no workflow.

- A tag `v*` starts `.github/workflows/release.yml`: it builds, tests and packages, installs the Windows installer on a throwaway machine
  (`installer/test-installer.ps1`), and makes a draft release. The tag has to be that of the version in `Cargo.toml`.
- Started by hand (`gh workflow run release.yml --ref <branch>`), it does the same without the draft: do so after a change to what it runs.
  `gh workflow run pypi.yml --ref <branch> -f run=<number>` then uploads the packages of that run to TestPyPI, which needs the user's yes.
- The macOS job signs and notarizes with the secrets `MACOS_CERTIFICATE` (the Developer ID as a .p12, in base64), `MACOS_CERTIFICATE_PASSWORD`,
  `MACOS_NOTARY_KEY` (a key of App Store Connect), `MACOS_NOTARY_KEY_ID` and `MACOS_NOTARY_ISSUER`, which the user keeps. Without GitHub's Macs,
  the skill `macos-release-by-hand` makes those files on a Mac.
- Publishing the draft, which only the user does, starts `pypi.yml`: it uploads the Python packages to PyPI, where a version can never be replaced.
