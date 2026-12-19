-- Drives a widget of the program by its accessible name, through Accessibility (System Events).
-- Usage: osascript ax-macos.applescript <pid> press|has|set|frame <name> [value]
on run argv
	set thePid to (item 1 of argv) as integer
	set doing to item 2 of argv
	set wanted to item 3 of argv
	tell application "System Events"
		set p to (first process whose unix id is thePid)
		set frontmost of p to true
		set es to entire contents of window 1 of p
		repeat with e in es
			set n to missing value
			try
				set n to name of e
			end try
			if n is not missing value and (n as text) is wanted then
				if doing is "press" then
					perform action "AXPress" of e
					return "pressed " & wanted
				else if doing is "has" then
					return "yes"
				else if doing is "set" and (role of e) is "AXTextField" then
					set value of e to (item 4 of argv)
					return "set " & wanted
				else if doing is "frame" then
					set {x, y} to position of e
					set {w, h} to size of e
					return (x as text) & " " & (y as text) & " " & (w as text) & " " & (h as text)
				end if
			end if
		end repeat
	end tell
	return "not found: " & wanted
end run
