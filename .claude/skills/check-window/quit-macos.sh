#!/bin/bash
# Checks on macOS that quitting asks before edits are lost: Cmd+Q and logging out, with an edit and without. Run from the
# repository root, with the built program. Needs the permissions to record the screen and to control the computer
# (Accessibility) for the program that runs this.
# Usage: quit-macos.sh <folder for scratch files> <file.tif>
set -u
folder=$(cd "$1" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
cp "$2" "$folder/edited.tif"
export GEOTIFFY_SETTINGS="$folder/settings.ron"
failures=0
check() { if [ "$2" = "$3" ]; then echo "ok: $1"; else echo "FAILED: $1 ($2)"; failures=$((failures + 1)); fi; }
ax() { osascript "$here/ax-macos.applescript" "$pid" "$@"; }
alive() { kill -0 "$pid" 2>/dev/null && echo alive || echo ended; }
start() {
    rm -f "$GEOTIFFY_SETTINGS"
    target/release/geotiffy view "$folder/edited.tif" >"$folder/quit.log" 2>&1 &
    pid=$!
    for _ in $(seq 1 60); do
        [ "$(ax has edited 2>/dev/null)" = yes ] && return
        sleep 0.25
    done
}
quit() { osascript -e 'tell application "System Events" to keystroke "q" using command down'; sleep 2; }
# Waits up to five seconds for the program to end.
ended() { for _ in $(seq 1 20); do kill -0 "$pid" 2>/dev/null || break; sleep 0.25; done; alive; }
edit() {
    ax press "More for edited" >/dev/null && sleep 0.5 && ax press Edit >/dev/null && sleep 1
    ax set "Value:" 400 >/dev/null
    read -r x y w h <<<"$(ax frame Map)"
    swift "$here/click-macos.swift" $((x + w / 2)) $((y + h / 2))
    sleep 1
    ax press "Change the pixels" >/dev/null
    sleep 1
}

start
edit
quit
check "Cmd+Q with an edit asks" "$(alive) $(ax has 'Close without saving')" "alive yes"
ax press Cancel >/dev/null; sleep 1
check "Cancel keeps the window" "$(alive)" alive
swift "$here/logout-macos.swift" "$pid"; sleep 2
check "logging out with an edit asks" "$(alive) $(ax has 'Close without saving')" "alive yes"
ax press "Close without saving" >/dev/null
check "Close without saving ends the program" "$(ended)" ended

start
quit
check "Cmd+Q without edits ends the program" "$(ended)" ended
check "and writes the settings" "$([ -s "$GEOTIFFY_SETTINGS" ] && echo yes)" yes

start
swift "$here/logout-macos.swift" "$pid"
check "logging out without edits ends the program" "$(ended)" ended

if kill -0 "$pid" 2>/dev/null; then kill "$pid"; fi
echo "$failures failed"
[ "$failures" = 0 ]
