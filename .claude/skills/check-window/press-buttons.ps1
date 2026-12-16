# Presses buttons in the real window, also the one that opens the file dialog, clicks on the map, and saves a picture as
# $Out\saved.png. Captures each step. Run from the repository root.
param([Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$File)
. (Join-Path $PSScriptRoot 'drive-window.ps1')
try {
  Start-Sleep -Seconds 2
  Click 1200 700; [Shot]::Save($h,"$Out\values.png"); 'clicked on the map'
  Press 'More for hills'; Press 'Style'; Choose 'Colours:' 'batlow'; Choose 'Range:' 'Lowest to highest'; [Shot]::Save($h,"$Out\style.png")
  Press 'Shade the relief'; [Shot]::Save($h,"$Out\shaded.png")
  foreach($kind in 'Classes','Unique values','Relief (hillshade)'){ Choose 'Show as:' $kind; Start-Sleep 1; [Shot]::Save($h,"$Out\as-$kind.png") }
  ClickOn (Find 'Finishing'); Start-Sleep 1; [Shot]::Save($h,"$Out\finishing.png"); Press 'Save'; Start-Sleep 1
  "style file exists: $(Test-Path "$File.style.json")"; [Shot]::Save($h,"$Out\kept.png"); Remove-Item "$File.style.json"; Press 'Close'
  Remove-Item "$Out\mine.json" -ErrorAction SilentlyContinue; $mine=Join-Path (Resolve-Path $Out) 'mine'
  Press 'Save as'; Start-Sleep -Seconds 2; if(-not [Shot]::SaveAs('Save the style', $mine)){ throw 'no dialog to save a style with' }
  Start-Sleep -Seconds 2; "style saved elsewhere: $(Test-Path "$mine.json")"; Press 'Close'; Choose 'Show as:' 'Classes'
  Press 'Load'; Start-Sleep -Seconds 2; if(-not [Shot]::SaveAs('Load a style', "$mine.json")){ throw 'no dialog to load a style with' }
  Start-Sleep -Seconds 2; [Shot]::Save($h,"$Out\loaded.png")
  # Classes have a range, from which the tool for contours takes its distance.
  Choose 'Show as:' 'Classes'
  Press 'Close the panel Style'
  Press 'More for hills'; Press 'Export'; Start-Sleep 1; [Shot]::Save($h,"$Out\export.png")
  Choose 'Keep:' 'A drawn rectangle'; Click 900 500; Click 1300 800; Start-Sleep 1
  [Shot]::Save($h,"$Out\export-rectangle.png"); Remove-Item "$Out\exported.tif" -ErrorAction SilentlyContinue
  Press 'Export to a file'; Start-Sleep -Seconds 2
  if(-not [Shot]::SaveAs('Export to a GeoTIFF file', (Join-Path (Resolve-Path $Out) 'exported'))){ throw 'no dialog to export with' }
  Start-Sleep -Seconds 2; "exported.tif exists: $(Test-Path "$Out\exported.tif")"; [Shot]::Save($h,"$Out\exported.png")
  Choose 'Keep:' 'Everything'; Choose 'Use:' 'Several layers, merged'; Start-Sleep 1; [Shot]::Save($h,"$Out\merge.png")
  Remove-Item "$Out\merged.tif" -ErrorAction SilentlyContinue; Press 'Export to a file'; Start-Sleep -Seconds 2
  if(-not [Shot]::SaveAs('Export to a GeoTIFF file', (Join-Path (Resolve-Path $Out) 'merged'))){ throw 'no dialog to merge with' }
  Start-Sleep -Seconds 2; "merged.tif exists: $(Test-Path "$Out\merged.tif")"; [Shot]::Save($h,"$Out\merged.png")
  Press 'Close the panel Export'
  Press 'More for hills'; Press 'Analyse'; Start-Sleep 1
  $chart=(Find 'Histogram of hills').Current.BoundingRectangle; $at=[Shot]::Inside($h,[int]($chart.X+$chart.Width/3),[int]($chart.Y+$chart.Height/2))
  [Shot]::Move($h,$at.X,$at.Y); Start-Sleep -Milliseconds 300; [Shot]::Save($h,"$Out\histogram.png")
  Choose 'Tool:' 'Profile along a line'; Click 900 300; Click 1300 450; Press 'Measure area'; Press 'Measure area'
  Press 'Draw a line'; Click 900 300; Click 1300 450; Click 1400 300; Start-Sleep 1
  [Shot]::Move($h,$at.X,$at.Y); Start-Sleep -Milliseconds 300; [Shot]::Save($h,"$Out\profile.png")
  Choose 'Tool:' 'Count values'; Press 'Count'; Start-Sleep 1; [Shot]::Save($h,"$Out\counted.png")
  # The tool begins with drawing. Two clicks at once end the outline.
  Choose 'Tool:' 'Volume'; Click 900 250; Click 1300 250; Click 1300 500; [Shot]::Click($h,900,500); [Shot]::Click($h,900,500); Start-Sleep 1
  Press 'Measure'; Start-Sleep 1; [Shot]::Save($h,"$Out\volume.png")
  Choose 'Tool:' 'Zones'; Choose 'Zones:' 'A drawn outline'; Press 'Sum up'; Start-Sleep 1; [Shot]::Save($h,"$Out\zones.png")
  Choose 'Tool:' 'Calculate'; Press 'Functions'; [Shot]::Save($h,"$Out\functions.png"); Press 'sqrt(a)'; Press 'Use the values of hills'
  ClickOn (Find 'Area, pixels and storage'); Start-Sleep 1; [Shot]::Save($h,"$Out\calculate.png"); ClickOn (Find 'Area, pixels and storage')
  Remove-Item "$Out\roots.tif" -ErrorAction SilentlyContinue; Press 'Write to a file'; Start-Sleep -Seconds 2
  if(-not [Shot]::SaveAs('Write to a file', (Join-Path (Resolve-Path $Out) 'roots'))){ throw 'no dialog to write with' }
  Start-Sleep -Seconds 2; "roots.tif exists: $(Test-Path "$Out\roots.tif")"; [Shot]::Save($h,"$Out\calculated.png")
  Choose 'Tool:' 'Reclassify'; Press 'Add a row'; Press 'Add a row'; [Shot]::Save($h,"$Out\reclassify.png")
  Choose 'Tool:' 'Remove small patches'; Start-Sleep 1; [Shot]::Save($h,"$Out\patches.png")
  Choose 'Tool:' 'Colours of the style'; Start-Sleep 1; [Shot]::Save($h,"$Out\colours.png")
  Choose 'Tool:' 'Contours'; Choose 'File:' 'DXF, for CAD'; Start-Sleep 1; [Shot]::Save($h,"$Out\contours.png")
  Remove-Item "$Out\lines.dxf" -ErrorAction SilentlyContinue; Press 'Write to a file'; Start-Sleep -Seconds 2
  if(-not [Shot]::SaveAs('Write to a file', (Join-Path (Resolve-Path $Out) 'lines'))){ throw 'no dialog to write lines with' }
  Start-Sleep -Seconds 3; "lines.dxf exists: $(Test-Path "$Out\lines.dxf")"; [Shot]::Save($h,"$Out\drawn.png"); Press 'Close'
  Choose 'Tool:' 'Terrain'; Choose 'Find:' 'Hillshade'; Start-Sleep 1; [Shot]::Save($h,"$Out\terrain.png")
  Remove-Item "$Out\shade.tif" -ErrorAction SilentlyContinue; Press 'Write to a file'; Start-Sleep -Seconds 2
  if(-not [Shot]::SaveAs('Write to a file', (Join-Path (Resolve-Path $Out) 'shade'))){ throw 'no dialog to write the terrain with' }
  Start-Sleep -Seconds 3; "shade.tif exists: $(Test-Path "$Out\shade.tif")"; [Shot]::Save($h,"$Out\shade.png")
  Press 'Close the panel Analyse'
  Press 'Measure area'; Click 900 500; Click 1300 500; Click 1300 800; [Shot]::Move($h,900,800); Start-Sleep -Milliseconds 400
  [Shot]::Save($h,"$Out\area.png"); Press 'Measure area'
  Remove-Item "$Out\saved.png" -ErrorAction SilentlyContinue
  Press 'File'; [Shot]::Save($h,"$Out\file-menu.png"); Press 'Save picture'; Start-Sleep -Seconds 2
  if(-not [Shot]::SaveAs('Save the map as a picture', (Join-Path (Resolve-Path $Out) 'saved'))){ throw 'no dialog to save with' }
  Start-Sleep -Seconds 2; "saved.png exists: $(Test-Path "$Out\saved.png")"; [Shot]::Save($h,"$Out\saved-message.png")
  Remove-Item "$Out\hills.geotiffy" -ErrorAction SilentlyContinue
  Press 'File'; Press 'Save project'; Start-Sleep -Seconds 2
  if(-not [Shot]::SaveAs('Save the project', (Join-Path (Resolve-Path $Out) 'hills'))){ throw 'no dialog to save a project with' }
  Start-Sleep -Seconds 2; "hills.geotiffy exists: $(Test-Path "$Out\hills.geotiffy")"
  Press 'File'; Press 'New'; Start-Sleep 1; [Shot]::Save($h,"$Out\new.png")
  Press 'File'; Press 'Open'; Start-Sleep -Seconds 2
  if(-not [Shot]::SaveAs('Open files', (Join-Path (Resolve-Path $Out) 'hills.geotiffy'))){ throw 'no dialog to open a project with' }
  Start-Sleep -Seconds 3; [Shot]::Save($h,"$Out\project.png")
  Press 'Actual size'; [Shot]::Save($h,"$Out\actual.png")
  Press 'File'; Press 'About Geotiffy'; [Shot]::Save($h,"$Out\about.png"); Press 'Licences'; [Shot]::Save($h,"$Out\licences.png"); Press 'Close'
  Press 'Move the panel Results'; [Shot]::Save($h,"$Out\menu.png"); Press 'Float'; [Shot]::Save($h,"$Out\float.png")
  Press 'File'; Press 'Open'; Start-Sleep -Seconds 2
  $c=New-Object Windows.Automation.PropertyCondition($A::NameProperty,'Open files')
  $d=$w.FindFirst($T::Descendants,$c); if(-not $d){$d=$A::RootElement.FindFirst($T::Children,$c)}
  if($d){ "dialog: $($d.Current.Name), process is ours: $($d.Current.ProcessId -eq $p.Id)"; $d.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close(); Start-Sleep 1; 'dialog closed' } else {'no dialog found'}
  [Shot]::Save($h,"$Out\after.png")
} catch { "FAILED: $_" } finally {
  if($d){ try { $d.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close(); Start-Sleep 1 } catch {} }
  Stop-It
}
