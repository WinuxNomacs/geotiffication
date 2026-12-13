---
name: check-window
description: Open the real geotiffication window on Windows and in WSL, capture it and look at it. Use after any change to the app, its graphics or its dependencies, since the automated tests draw without a real window and miss driver crashes.
---

# Check the real window

The tests in `crates/geotiffication/src/app.rs` run the interface without a window. They passed while the program crashed
inside a graphics driver on start, so a change to the app is not done until the real window has been seen.

Put every output in a scratch folder (`$out` below), never in the repository. Run from the repository root.

## Windows

```powershell
cargo build --release
uv run --no-project --with rasterio==1.5.2 python -I .claude/skills/check-window/make_sample.py "$out\hills.tif"
powershell -NoProfile -ExecutionPolicy Bypass -File .claude/skills/check-window/check-windows.ps1 -Out "$out\view.png" -File "$out\hills.tif"
powershell -NoProfile -ExecutionPolicy Bypass -File .claude/skills/check-window/check-windows.ps1 -Out "$out\empty.png"
```

Expect `console windows: none` and `exit code 0x0`. `0xC0000005` is a crash: the Application event log names the module.
Then read both pictures: two bright hills, a round hole without data at the top right, and the description at the bottom.

## Linux

Build in the container, copying the program out of the cache volume to `$out`, then open it in WSL and capture it from
Windows at the same time:

```powershell
docker run --rm -v "${PWD}:/src:ro" -v geotiffication-cargo-el9:/cache -v "${out}:/out" geotiffication-build:el9 sh -c "cargo build --release --locked && cp /cache/target/release/geotiffication /out/"
```

- In WSL: `run-in-wsl.sh <program> <file.tif> 16`. Expect "still open when its time was up". Mesa's `libEGL` warnings are
  normal in WSL.
- In Windows: `capture.ps1 -Out "$out\wsl.png"`.

Delete `$out` afterwards.
