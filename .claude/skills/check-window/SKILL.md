---
name: check-window
description: Open the real Geotiffy window on Windows, in WSL and on macOS, capture it and look at it. Use after any change to the app, its graphics or its dependencies, since the automated tests draw without a real window and miss driver crashes.
---

# Check the real window

The tests in `crates/geotiffy/src/app/` run the interface without a window. They passed while the program crashed
inside a graphics driver on start, so a change to the app is not done until the real window has been seen.

Put every output in a scratch folder (`$out` below), never in the repository. Run from the repository root.

## Settings

Every script sets `GEOTIFFY_SETTINGS` to a file in its scratch folder, so the program never reads or writes the user's own settings
(`%APPDATA%\geotiffy\data\app.ron` on Windows, `~/.local/share/geotiffy/app.ron` on Linux), and each check starts as a new user
would. The runs of `check-windows.ps1` share `settings.ron` beside the picture, so the second lists under "Opened last:" the file the
first opened. `press-buttons.ps1`, `edit.ps1` and `basemap.ps1` start from no settings, since their steps expect the panels where they first are. A
program started by hand writes the user's settings: set `GEOTIFFY_SETTINGS` first.

## Windows

```powershell
cargo build --release
uv run --no-project --with rasterio==1.5.2 python -I .claude/skills/check-window/make_sample.py "$out\hills.tif"
powershell -NoProfile -ExecutionPolicy Bypass -File .claude/skills/check-window/check-windows.ps1 -Out "$out\view.png" -File "$out\hills.tif"
powershell -NoProfile -ExecutionPolicy Bypass -File .claude/skills/check-window/check-windows.ps1 -Out "$out\empty.png"
powershell -NoProfile -ExecutionPolicy Bypass -File .claude/skills/check-window/press-buttons.ps1 -Out $out -File "$out\hills.tif"
powershell -NoProfile -ExecutionPolicy Bypass -File .claude/skills/check-window/edit.ps1 -Out $out -File "$out\hills.tif"
powershell -NoProfile -ExecutionPolicy Bypass -File .claude/skills/check-window/basemap.ps1 -Out $out -File "$out\hills.tif"
```

Expect `console windows: none` and `exit code 0x0`. `0xC0000005` is a crash: the Application event log names the module.
Then read the pictures: two bright hills, the grid around them and through a round hole at the top right, the panels
"Layers" and "Results" on the left. `press-buttons.ps1` clicks on the map (`values.png`), gives the hills the ramp
batlow in the panel "Style" (`style.png`, and the lists it opens in `list-*.png`), shades them (`shaded.png`), shows
them as classes, unique values (grey, since nearly every pixel has its own) and relief (`as-*.png`), opens "Finishing" (`finishing.png`), saves
the style beside the file (`kept.png`) and elsewhere, loads it again (`loaded.png`, the relief), exports a drawn rectangle
(`export.png`, `export-rectangle.png`) that becomes a layer in grey on top (`exported.png`), shows a histogram and a profile
below the map, each with the values under the pointer (`histogram.png`, `profile.png`), tries to count the values, which are too
many (`counted.png`), measures the volume inside a drawn outline (`volume.png`) and sums up the values in it (`zones.png`), calculates the square root of the hills (`functions.png`, `calculate.png`) into a file that becomes a layer in
grey on top (`calculated.png`), shows the tools for a table of new values (`reclassify.png`) and for small patches (`patches.png`, which
says that only whole numbers form them), shows the tool for colours (`colours.png`), draws contours into a DXF file and says how
many (`contours.png`, `drawn.png`), makes a hillshade (`terrain.png`) that becomes a layer on top (`shade.png`), measures an area (`area.png`),
saves a picture from the menu "File" (`file-menu.png`, `saved.png`, see-through around the hills), saves the map as a project,
empties the map (`new.png`), opens the project again (`project.png`, the hills as they were), shows "About Geotiffy" with the icon (`about.png`, `licences.png`) and opens the file dialog. Expect "style file exists: True", "roots.tif exists: True",
"lines.dxf exists: True", "shade.tif exists: True",
"style saved elsewhere: True", "exported.tif exists: True", "saved.png exists: True", "hills.geotiffy exists: True" and
"dialog: Open files", and "Results" floating at the end (`after.png`).

`edit.ps1` edits a copy of the hills, `edited.tif`, in the panel "Edit" (`edit.png`): it gives one pixel the value 400 (`edit-pixel.png`), takes
the data out of a drawn triangle, through which the grid shows (`edit-outline.png`), undoes that (`edit-undone.png`) and does it again, paints a
light line across the hills with the brush while the map stays where it is (`edit-brush.png`), fills a drawn square from around it (`edit-filled.png`,
whose fill shows a cross of seams, as GDAL's does without smoothing), fills it once more with "Smooth what is filled" (`edit-filled-smooth.png`, the
seams are soft), saves it with the old file
kept (`edit-saved.png`), undoes it once more and closes the window, which then asks (`edit-question.png`). Expect "True" in all of its lines.

`basemap.ps1` uses the network: it downloads some dozens of real tiles, as the user allowed for this, and keeps them in `$out\cache`, so keep
`$out` between runs. It puts OpenStreetMap under the hills (`basemap-menu.png`, `basemap.png`: the map around them and in the round hole, with
writing that can be read and the credit at the bottom right), saves that as a picture (`basemap-saved.png`, `basemap-message.png`) and a project,
shows the window for another service (`basemap-form.png`, and `basemap-form-empty.png` with what is wrong) and the world on satellite pictures
(`basemap-world.png`). Then it opens the project with new settings, which asks (`basemap-question.png`). Expect the
hills alone after "Leave it out" (`basemap-left-out.png`) and the map under them after "Show it" (`basemap-shown.png`).
After a failure, `failed.png` shows the window as it was. The scripts share `drive-window.ps1`, which starts the program and presses its buttons.

After a change to how the window closes, or to the version of eframe or winit, also ask it to close as an installer does. Expect
"answer to the installer: 351" (it stays open), "window stays open: True" and "closes when told so: True":

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .claude/skills/check-window/asked-by-installer.ps1 -Out $out -File "$out\hills.tif"
```

After a change to comparing two layers:

```powershell
crates\python\.venv\Scripts\python -I .claude/skills/check-window/make_two.py $out
powershell -NoProfile -ExecutionPolicy Bypass -File .claude/skills/check-window/compare.ps1 -Out $out -File "$out\two.geotiffy"
```

Expect the line right of the middle in `compare-dragged.png`, one range for both layers in `compare-same.png`, "new minus old" under "Results" in
`compare-values.png`, "compare-saved.png exists: True", "They differ." with numbers in `compare-panel.png`, and a whole layer in each of `compare-space-1.png` (old) and `-2.png` (new). When the line has
not moved, run it again with the real mouse outside the window: Windows then sometimes says that the mouse has left.

## macOS

Visual Studio Code, or the terminal that runs the checks, needs the permission to record the screen (System Settings > Privacy & Security >
Screen & System Audio Recording): without it a window has no title, and `screencapture` cannot take it. Pressing keys and clicking also needs
Accessibility there; `osascript` says "not allowed to send keystrokes" without it. Swift comes with Xcode's command line tools.

```bash
cargo build --release
uv run --no-project --with rasterio==1.5.2 python -I .claude/skills/check-window/make_sample.py "$out/hills.tif"
bash .claude/skills/check-window/check-macos.sh "$out/view.png" "$out/hills.tif"
bash .claude/skills/check-window/check-macos.sh "$out/empty.png"
```

The file may also be a vector file (GeoJSON, Shapefile, DXF) or a project: after a change to vector layers, capture a GeoJSON alone (its
shapes in one colour, its line under "Layers") and a project of a raster with a vector layer above it (the shapes on the raster, in the
raster's coordinate system). The Python package writes such a project: `geotiffy.Project([geotiffy.Layer(shapes), geotiffy.Layer(raster)]).save(...)`.

Expect "captured 2400 1664" on a Retina screen (twice the points), "still open: good" and an empty log, then the same pictures as on Windows,
with sharp text. `window-macos.swift <pid>` lists the windows of a process for `screencapture -l`. The script ends the program with a signal,
so it saves no settings, and the second picture lists nothing under "Opened last:". `$!` of a plain command started in the background is the
program itself; the shell line that `ps` may show for an instant becomes the program.

After a change to closing, quitting, the menu bar or what asks before work is lost, also check the keys of the menu bar. macOS sends quitting
to the program and not to its window:

```bash
bash .claude/skills/check-window/keys-macos.sh "$out" "$out/hills.tif"
```

Expect twelve lines "ok:" and "0 failed". It edits a copy of the file through Accessibility, then quits with Cmd+Q and with the event that
logging out sends and closes with Cmd+W, each with an edit and without, and tries Cmd+M and Ctrl+Cmd+F. Accessibility's `AXFullScreen` can read
false in full screen: the script looks for the windows of the menu bar's height that full screen adds instead. `ax-macos.applescript <pid> press|has|set|frame <name>` drives a widget by the name egui gives
it (AccessKit). It works only on the frontmost window: keep other windows from coming to the front meanwhile. Accessibility's own click
does not reach the map, so `click-macos.swift` clicks as a mouse does.

## Linux

Build in the container, copying the program out of the cache volume to `$out`:

```powershell
docker run --rm -v "${PWD}:/src:ro" -v geotiffy-cargo-el9:/cache -v "${out}:/out" geotiffy-build:el9 sh -c "cargo build --release --locked && cp /cache/target/release/geotiffy /out/"
```

Then in WSL: `run-in-wsl.sh <program> <file.tif> <picture.png>`. Expect "still open when its time was up" twice, and the
same picture as on Windows. After a change to what the window remembers, also
`restart-in-wsl.sh <program> <file.tif> <picture.png>`: expect "closed when asked: good", the file in `recent`, and the picture of
an empty map that lists it under "Opened last:". Mesa's `libEGL` warnings are normal in WSL. Don't capture WSL's windows from Windows: that
once kept showing the first frame while the program had long gone on.

Delete `$out` afterwards.
