#!/bin/sh
# Tries a program where it was unpacked: try-program.sh PROGRAM FILE.tif VERSION. Needs nothing but a shell, since it also runs
# on systems that have just been set up.
set -eu
program=$1 file=$2 version=$3
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT

"$program" --version
"$program" --version | grep -q "^geotiffy $version (GDAL " || { echo "not version $version"; exit 1; }
"$program" info "$file"
"$program" convert "$file" "$folder/converted.tif"
"$program" info "$folder/converted.tif" >/dev/null
"$program" picture "$file" "$folder/picture.png"
test -s "$folder/picture.png"
"$program" licences | grep -q "PROJ" || { echo "the notices are missing"; exit 1; }
echo "the program works"
