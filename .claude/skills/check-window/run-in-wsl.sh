#!/bin/bash
# Opens the Linux program in WSL and captures it. Usage: run-in-wsl.sh <program> <file.tif> <picture.png> [seconds]
here=$(dirname "$(realpath "$0")")
picture=$(realpath "$3")
folder=$(mktemp -d)
trap 'rm -r "${folder:?}"' EXIT
cp "$1" "$folder/geotiffy" && cp "$2" "$folder/sample.tif" && chmod +x "$folder/geotiffy" || exit 1
cd "$folder" || exit 1
export GEOTIFFY_SETTINGS="$folder/settings.ron"
# First on Wayland, as most desktops run it, then on X11, where a window can be captured from here.
timeout 8 ./geotiffy view sample.tif
code=$?
[ $code = 124 ] && echo "Wayland: still open when its time was up: good" || echo "Wayland: ended by itself, exit code $code"
WAYLAND_DISPLAY= timeout "${4:-12}" ./geotiffy view sample.tif &
sleep 8
python3 -I "$here/capture-x11.py" "$picture"
wait $!
code=$?
[ $code = 124 ] && echo "X11: still open when its time was up: good" || echo "X11: ended by itself, exit code $code"
