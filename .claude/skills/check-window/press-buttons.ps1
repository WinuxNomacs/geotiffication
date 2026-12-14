# Presses buttons in the real window through the accessibility interface of Windows, also the one that opens the file
# dialog, clicks on the map, and saves a picture as $Out\saved.png. The clicks are sent to the window itself, so the real
# mouse is left alone. Captures each step. Run from the repository root.
param([Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$File)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
Add-Type -ReferencedAssemblies System.Drawing @'
using System; using System.Drawing; using System.Runtime.InteropServices;
public static class Shot {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint message, IntPtr w, IntPtr l);
  delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string type, string title);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h, P p, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, System.Text.StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, uint message, IntPtr w, string text);
  // Writes the name into the one field of the dialog and presses its first button.
  public static bool SaveAs(string title, string file) { IntPtr d = FindWindow(null, title), field = IntPtr.Zero;
    if (d == IntPtr.Zero) return false;
    EnumChildWindows(d, (c, l) => { var s = new System.Text.StringBuilder(50); GetClassName(c, s, 50);
      if (s.ToString() == "Edit" && IsWindowVisible(c)) { field = c; return false; } return true; }, IntPtr.Zero);
    if (field == IntPtr.Zero) return false;
    SendMessage(field, 0xC, IntPtr.Zero, file); PostMessage(d, 0x111, (IntPtr)1, IntPtr.Zero); return true; }
  [DllImport("user32.dll")] static extern bool ScreenToClient(IntPtr h, ref Point p);
  public static Point Inside(IntPtr h, int x, int y) { var p = new Point(x, y); ScreenToClient(h, ref p); return p; }
  public static void Move(IntPtr h, int x, int y) { PostMessage(h, 0x200, IntPtr.Zero, (IntPtr)((y << 16) | x)); }
  // While the real mouse is elsewhere, Windows says right after a movement that the mouse has left the window, which ends a
  // click. So everything is sent at once.
  public static void Click(IntPtr h, int x, int y) { var at = (IntPtr)((y << 16) | x);
    Move(h, x, y); PostMessage(h, 0x201, (IntPtr)1, at); PostMessage(h, 0x202, IntPtr.Zero, at); }
  public static void Save(IntPtr h, string p) { R r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.Rt - r.L, r.B - r.T)) { using (var g = Graphics.FromImage(b)) { IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc); } b.Save(p); } }
}
'@
[Shot]::SetProcessDPIAware() | Out-Null
$A=[Windows.Automation.AutomationElement]; $T=[Windows.Automation.TreeScope]
$p=Start-Process (Join-Path $PWD 'target\release\geotiffy.exe') -ArgumentList "`"$File`"" -PassThru; $null=$p.Handle
$clock=[Diagnostics.Stopwatch]::StartNew()
while($p.MainWindowTitle -ne 'geotiffy' -and $clock.ElapsedMilliseconds -lt 15000){Start-Sleep -Milliseconds 25;$p.Refresh()}
"window after $($clock.ElapsedMilliseconds) ms"
$h=$p.MainWindowHandle; $w=$A::FromHandle($h)
function Find($n){ $c=New-Object Windows.Automation.PropertyCondition($A::NameProperty,$n); for($i=0;$i -lt 40;$i++){ $e=$w.FindFirst($T::Descendants,$c); if($e){return $e}; Start-Sleep -Milliseconds 100 }; throw "not found: $n" }
function Press($n){ $e=Find $n; $toggle=$null; if($e.TryGetCurrentPattern([Windows.Automation.TogglePattern]::Pattern,[ref]$toggle)){$toggle.Toggle()}else{$e.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()}; "pressed $n"; Start-Sleep -Milliseconds 700 }
function ClickOn($e){ $r=$e.Current.BoundingRectangle; $at=[Shot]::Inside($h,[int]($r.X+$r.Width/2),[int]($r.Y+$r.Height/2)); Click $at.X $at.Y }
# Opens the list behind a label, and chooses from it.
function Choose($list,$entry){ $type=New-Object Windows.Automation.PropertyCondition($A::ControlTypeProperty,[Windows.Automation.ControlType]::ComboBox)
  $name=New-Object Windows.Automation.PropertyCondition($A::NameProperty,$list); $both=New-Object Windows.Automation.AndCondition($type,$name)
  $e=$w.FindFirst($T::Descendants,$both); if(-not $e){throw "no list: $list"}; ClickOn $e
  [Shot]::Save($h,"$Out\list-$entry.png"); ClickOn (Find $entry); "chose $entry" }
function Click($x,$y){ [Shot]::Click($h,$x,$y); Start-Sleep -Milliseconds 700 }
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
  Press 'Save picture'; Start-Sleep -Seconds 2
  if(-not [Shot]::SaveAs('Save the map as a picture', (Join-Path (Resolve-Path $Out) 'saved'))){ throw 'no dialog to save with' }
  Start-Sleep -Seconds 2; "saved.png exists: $(Test-Path "$Out\saved.png")"; [Shot]::Save($h,"$Out\saved-message.png")
  Press 'Actual size'; [Shot]::Save($h,"$Out\actual.png")
  Press 'Move the panel Results'; [Shot]::Save($h,"$Out\menu.png"); Press 'Float'; [Shot]::Save($h,"$Out\float.png")
  Press 'Open'; Start-Sleep -Seconds 2
  $c=New-Object Windows.Automation.PropertyCondition($A::NameProperty,'Open files')
  $d=$w.FindFirst($T::Descendants,$c); if(-not $d){$d=$A::RootElement.FindFirst($T::Children,$c)}
  if($d){ "dialog: $($d.Current.Name), process is ours: $($d.Current.ProcessId -eq $p.Id)"; $d.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close(); Start-Sleep 1; 'dialog closed' } else {'no dialog found'}
  [Shot]::Save($h,"$Out\after.png")
} catch { "FAILED: $_" } finally {
  if($d){ try { $d.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close(); Start-Sleep 1 } catch {} }
  $p.CloseMainWindow()|Out-Null
  if(-not $p.WaitForExit(6000)){'had to be stopped';Stop-Process -Id $p.Id;$p.WaitForExit()}
  'exit code 0x{0:X}' -f $p.ExitCode
}
