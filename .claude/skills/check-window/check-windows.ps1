# Opens the real program as Explorer would, captures its window only, and closes it. Run from the repository root.
param([Parameter(Mandatory)][string]$Out, [string]$File)
$ErrorActionPreference = 'Stop'
Add-Type -ReferencedAssemblies System.Drawing @'
using System; using System.Drawing; using System.Runtime.InteropServices;
public static class Shot {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public static string Save(IntPtr h, string p) {
    R r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.Rt - r.L, r.B - r.T)) {
      using (var g = Graphics.FromImage(b)) { IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc); }
      b.Save(p); return b.Width + " x " + b.Height;
    }
  }
}
'@
[Shot]::SetProcessDPIAware() | Out-Null
$exe = Join-Path $PWD 'target\release\geotiffy.exe'
# Settings go beside the picture, never to those of the user.
$env:GEOTIFFY_SETTINGS = Join-Path (Resolve-Path (Split-Path -Parent $Out)) 'settings.ron'
$clock = [Diagnostics.Stopwatch]::StartNew()
$p = if ($File) { Start-Process $exe -ArgumentList "`"$File`"" -PassThru } else { Start-Process $exe -PassThru }
$null = $p.Handle   # keeps the exit code readable
while ($p.MainWindowTitle -ne 'geotiffy' -and -not $p.HasExited -and $clock.ElapsedMilliseconds -lt 15000) {
  Start-Sleep -Milliseconds 25; $p.Refresh()
}
"window after $($clock.ElapsedMilliseconds) ms"
Start-Sleep -Seconds 3
if (-not $p.HasExited) {
  $hosts = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($p.Id)" | ForEach-Object Name)
  "console windows: $(if ($hosts) { $hosts -join ', ' } else { 'none' })"
  $p.Refresh(); "memory: $([int]($p.WorkingSet64 / 1MB)) MB"
  "captured $([Shot]::Save($p.MainWindowHandle, $Out))"
  $p.CloseMainWindow() | Out-Null
  if (-not $p.WaitForExit(5000)) { 'it did not close, so it was stopped'; Stop-Process -Id $p.Id; $p.WaitForExit() }
}
'exit code 0x{0:X}' -f $p.ExitCode
