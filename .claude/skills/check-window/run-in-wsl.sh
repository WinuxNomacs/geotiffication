#!/bin/bash
# Opens the Linux program in WSL for some seconds. Usage: run-in-wsl.sh <program> <file.tif> [seconds]
folder=$(mktemp -d)
trap 'rm -r "${folder:?}"' EXIT
cp "$1" "$folder/geotiffication" && cp "$2" "$folder/sample.tif" && chmod +x "$folder/geotiffication" || exit 1
cd "$folder" || exit 1
timeout "${3:-12}" ./geotiffication view sample.tif
code=$?
[ $code = 124 ] && echo "still open when its time was up: good" || echo "ended by itself, exit code $code"
