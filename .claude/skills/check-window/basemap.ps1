# Puts OpenStreetMap under the file, saves the map as a picture and as a project, shows the world on satellite pictures, and opens the
# project with new settings, as on another computer. Downloads some dozens of real tiles, kept in $Out\cache for the next run.
# Captures each step. Run from the repository root.
param([Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$File)
function Tiles { (Get-ChildItem "$Out\cache\tiles" -Recurse -File -ErrorAction SilentlyContinue | Measure-Object).Count }
$project="$(Resolve-Path $Out)\town.geotiffy"; Remove-Item $project,"$Out\basemap-saved.png" -ErrorAction SilentlyContinue
. (Join-Path $PSScriptRoot 'drive-window.ps1')
try {
  Start-Sleep -Seconds 2; "kept tiles before: $(Tiles)"
  Press 'More for the panel Layers'; Press 'Add a basemap'; [Shot]::Save($h,"$Out\basemap-menu.png")
  Press 'OpenStreetMap'; Start-Sleep -Seconds 6; [Shot]::Save($h,"$Out\basemap.png"); "kept tiles: $(Tiles)"
  Press 'File'; Press 'Save picture'; Start-Sleep -Seconds 2
  if(-not [Shot]::SaveAs('Save the map as a picture', "$(Resolve-Path $Out)\basemap-saved")){ throw 'no dialog to save with' }
  Start-Sleep -Seconds 4; "basemap-saved.png exists: $(Test-Path "$Out\basemap-saved.png")"; [Shot]::Save($h,"$Out\basemap-message.png")
  Press 'File'; Press 'Save project'; Start-Sleep -Seconds 2
  if(-not [Shot]::SaveAs('Save the project', $project)){ throw 'no dialog to save a project with' }
  Start-Sleep -Seconds 2; "town.geotiffy exists: $(Test-Path $project)"
  Press 'More for the panel Layers'; Press 'Add a basemap'; Press 'Another service...'; [Shot]::Save($h,"$Out\basemap-form.png")
  Press 'Add the basemap'; [Shot]::Save($h,"$Out\basemap-form-empty.png")
  Press 'File'; Press 'New'; Start-Sleep 1
  Press 'More for the panel Layers'; Press 'Add a basemap'; Press 'Sentinel-2 cloudless 2025, non-commercial use only (CC BY-NC-SA 4.0)'
  Start-Sleep -Seconds 8; [Shot]::Save($h,"$Out\basemap-world.png"); "kept tiles: $(Tiles)"
} catch { "FAILED: $_"; [Shot]::Save($h,"$Out\failed.png") } finally { Stop-It }

$before=Tiles; $File=$project
. (Join-Path $PSScriptRoot 'drive-window.ps1')
try {
  Start-Sleep -Seconds 4; [Shot]::Save($h,"$Out\basemap-question.png"); "kept tiles before the answer: $((Tiles) - $before) new"
  Press 'Leave it out'; Start-Sleep 1; [Shot]::Save($h,"$Out\basemap-left-out.png")
  Press 'Show it'; Start-Sleep -Seconds 4; [Shot]::Save($h,"$Out\basemap-shown.png"); "kept tiles: $(Tiles)"
} catch { "FAILED: $_"; [Shot]::Save($h,"$Out\failed.png") } finally { Stop-It }
