# Compares the two layers "old" and "new" of a project: the line, dragging it, the same colours, a click, the space bar, a level line, and
# a saved picture, and the tool in the panel "Analyse". Captures each step. Run from the repository root.
param([Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$File)
Remove-Item "$Out\compare-saved.png" -ErrorAction SilentlyContinue
. (Join-Path $PSScriptRoot 'drive-window.ps1')
try {
  Start-Sleep -Seconds 2
  Press 'More for old'; Press 'Compare with'; [Shot]::Save($h,"$Out\compare-menu.png")
  $c=New-Object Windows.Automation.PropertyCondition($A::NameProperty,'new'); $found=$w.FindAll($T::Descendants,$c); ClickOn $found[$found.Count-1]
  [Shot]::Save($h,"$Out\compare.png")
  $r=(Find 'Line between the layers').Current.BoundingRectangle; $at=[Shot]::Inside($h,[int]($r.X+$r.Width/2),[int]($r.Y+$r.Height*0.7))
  [Shot]::Drag($h,$at.X,$at.Y,$at.X+120,$at.Y); Start-Sleep -Milliseconds 700; [Shot]::Save($h,"$Out\compare-dragged.png")
  Press 'Same colours'; Start-Sleep 1; [Shot]::Save($h,"$Out\compare-same.png")
  Click ($at.X-60) $at.Y; Start-Sleep 1; [Shot]::Save($h,"$Out\compare-values.png")
  Press 'File'; Press 'Save picture'; Start-Sleep -Seconds 2
  if(-not [Shot]::SaveAs('Save the map as a picture', "$(Resolve-Path $Out)\compare-saved")){ throw 'no dialog to save with' }
  Start-Sleep -Seconds 3; "compare-saved.png exists: $(Test-Path "$Out\compare-saved.png")"
  Press 'Level line'; [Shot]::Save($h,"$Out\compare-level.png")
  # A button that was pressed through the accessibility interface keeps the keys. A click on the map gives them back.
  Click ($at.X-60) $at.Y
  foreach($n in 1,2){ [Shot]::Key($h,0x20); Start-Sleep -Milliseconds 700; [Shot]::Save($h,"$Out\compare-space-$n.png") }
  Press 'End comparing'; [Shot]::Save($h,"$Out\compare-ended.png")
  Press 'More for old'; Press 'Analyse'; Choose 'Tool:' 'Compare'; Press 'Compare them'; Start-Sleep -Seconds 2; [Shot]::Save($h,"$Out\compare-panel.png")
} catch { "FAILED: $_"; [Shot]::Save($h,"$Out\failed.png") } finally { Stop-It }
