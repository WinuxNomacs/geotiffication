# Presses buttons in the real window through the accessibility interface of Windows, also the one that opens the file
# dialog, and captures each step. Run from the repository root.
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
  public static void Save(IntPtr h, string p) { R r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.Rt - r.L, r.B - r.T)) { using (var g = Graphics.FromImage(b)) { IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc); } b.Save(p); } }
}
'@
[Shot]::SetProcessDPIAware() | Out-Null
$A=[Windows.Automation.AutomationElement]; $T=[Windows.Automation.TreeScope]
$p=Start-Process (Join-Path $PWD 'target\release\geotiffication.exe') -ArgumentList "`"$File`"" -PassThru; $null=$p.Handle
$clock=[Diagnostics.Stopwatch]::StartNew()
while($p.MainWindowTitle -ne 'geotiffication' -and $clock.ElapsedMilliseconds -lt 15000){Start-Sleep -Milliseconds 25;$p.Refresh()}
"window after $($clock.ElapsedMilliseconds) ms"
$h=$p.MainWindowHandle; $w=$A::FromHandle($h)
function Find($n){ $c=New-Object Windows.Automation.PropertyCondition($A::NameProperty,$n); for($i=0;$i -lt 40;$i++){ $e=$w.FindFirst($T::Descendants,$c); if($e){return $e}; Start-Sleep -Milliseconds 100 }; throw "not found: $n" }
function Press($n){ $e=Find $n; $e.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke(); "pressed $n"; Start-Sleep -Milliseconds 700 }
try {
  Start-Sleep -Seconds 2
  Press 'Actual size'; [Shot]::Save($h,"$Out\actual.png")
  Press 'Move the panel Results'; [Shot]::Save($h,"$Out\menu.png"); Press 'Float'; [Shot]::Save($h,"$Out\float.png")
  Press 'Open'; Start-Sleep -Seconds 2
  $c=New-Object Windows.Automation.PropertyCondition($A::NameProperty,'Open GeoTIFF files')
  $d=$w.FindFirst($T::Descendants,$c); if(-not $d){$d=$A::RootElement.FindFirst($T::Children,$c)}
  if($d){ "dialog: $($d.Current.Name), process is ours: $($d.Current.ProcessId -eq $p.Id)"; $d.GetCurrentPattern([Windows.Automation.WindowPattern]::Pattern).Close(); Start-Sleep 1; 'dialog closed' } else {'no dialog found'}
  [Shot]::Save($h,"$Out\after.png")
} catch { "FAILED: $_" } finally {
  $p.CloseMainWindow()|Out-Null
  if(-not $p.WaitForExit(6000)){'had to be stopped';Stop-Process -Id $p.Id;$p.WaitForExit()}
  'exit code 0x{0:X}' -f $p.ExitCode
}
