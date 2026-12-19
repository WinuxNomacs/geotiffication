#!/bin/bash
# Opens the real program on macOS, captures its window only, and closes it. Run from the repository root.
# Usage: check-macos.sh <picture.png> [file]
# The file is a raster, a vector file or a project, whose window is called "<name> - Geotiffy".
# Needs the permission to record the screen for the program that runs this (System Settings > Privacy & Security).
set -u
picture=$1
file=${2:-}
here=$(dirname "$0")
# Settings go beside the picture, never to those of the user.
GEOTIFFY_SETTINGS="$(cd "$(dirname "$picture")" && pwd)/settings.ron"
export GEOTIFFY_SETTINGS
log="${picture%.png}.log"
if [ -n "$file" ]; then
    target/release/geotiffy view "$file" >"$log" 2>&1 &
else
    target/release/geotiffy >"$log" 2>&1 &
fi
pid=$!
window=
for _ in $(seq 1 60); do
    window=$(swift "$here/window-macos.swift" "$pid" 2>/dev/null | awk '$NF == "Geotiffy" { print $1; exit }')
    [ -n "$window" ] && break
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.25
done
if [ -z "$window" ]; then
    echo "no window whose title ends in Geotiffy (without the permission to record the screen, titles are hidden)"
else
    sleep 3
    screencapture -x -o -l "$window" "$picture" && echo "captured $(sips -g pixelWidth -g pixelHeight "$picture" | awk '/pixel/ { printf "%s ", $2 }')"
fi
if kill -0 "$pid" 2>/dev/null; then
    echo "still open: good"
    # Only the program started here, by its own number: `$!` of a plain command is the program itself.
    [ "$(ps -o comm= -p "$pid")" = "target/release/geotiffy" ] && kill "$pid"
    wait "$pid" 2>/dev/null
else
    wait "$pid"
    echo "ended by itself, exit code $?"
fi
echo "log: $(wc -l <"$log" | tr -d ' ') lines"
