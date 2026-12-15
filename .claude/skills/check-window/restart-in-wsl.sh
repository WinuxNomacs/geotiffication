#!/bin/bash
# Checks that the window keeps its settings: opens a file, closes the window as a window manager does, then starts empty
# and captures the list of files opened last. Settings go to a scratch folder, never to those of the user.
# Usage: restart-in-wsl.sh <program> <file.tif> <picture.png>
here=$(dirname "$(realpath "$0")")
picture=$(realpath "$3")
folder=$(mktemp -d)
trap 'rm -r "${folder:?}"' EXIT
cp "$1" "$folder/geotiffy" && cp "$2" "$folder/hills.tif" && chmod +x "$folder/geotiffy" || exit 1
cd "$folder" || exit 1
export XDG_DATA_HOME="$folder/data"
WAYLAND_DISPLAY= timeout 30 ./geotiffy view hills.tif &
sleep 8
python3 -I "$here/close-x11.py"
wait $!
code=$?
[ $code = 0 ] && echo "closed when asked: good" || echo "did not close when asked, exit code $code"
grep -o 'recent:\[[^]]*\]' "$XDG_DATA_HOME/geotiffy/app.ron" || echo "no settings were saved"
WAYLAND_DISPLAY= timeout 12 ./geotiffy &
sleep 8
python3 -I "$here/capture-x11.py" "$picture"
wait $!
