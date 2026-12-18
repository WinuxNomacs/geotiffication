#!/bin/bash
# Checks on macOS the keys of the menu bar: that quitting and closing ask before edits are lost (Cmd+Q, Cmd+W and logging out,
# with an edit and without), and that Cmd+M and Ctrl+Cmd+F work. Run from the repository root, with the built program. Needs the permissions to record the screen and to control the computer
# (Accessibility) for the program that runs this.
# Usage: keys-macos.sh <folder for scratch files> <file.tif>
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
# Presses Cmd and a key, with more keys if given ("control down").
key() { osascript -e "tell application \"System Events\" to keystroke \"$1\" using {command down${2:+, $2}}"; sleep 2; }
quit() { key q; }
# Full screen adds windows of the menu bar's height to the program's.
full_screen() { swift "$here/window-macos.swift" "$pid" | awk '{ split($2, size, "x"); if (size[2] < 50) found = 1 } END { print found ? "yes" : "no" }'; }
minimized() { osascript -e "tell application \"System Events\" to tell (first process whose unix id is $pid) to get value of attribute \"AXMinimized\" of window 1"; }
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
key w
check "Cmd+W with an edit asks" "$(alive) $(ax has 'Close without saving')" "alive yes"
ax press Cancel >/dev/null; sleep 1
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

start
ax has edited >/dev/null
key m
check "Cmd+M minimizes" "$(minimized)" true
osascript -e "tell application \"System Events\" to tell (first process whose unix id is $pid) to set value of attribute \"AXMinimized\" of window 1 to false"
sleep 1
ax has edited >/dev/null
key f "control down"; sleep 1
check "Ctrl+Cmd+F enters full screen" "$(full_screen)" yes
key f "control down"; sleep 1
check "and leaves it" "$(full_screen)" no
key w
check "Cmd+W without edits ends the program" "$(ended)" ended

if kill -0 "$pid" 2>/dev/null; then kill "$pid"; fi
echo "$failures failed"
[ "$failures" = 0 ]
