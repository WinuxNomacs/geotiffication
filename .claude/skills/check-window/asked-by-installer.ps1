# Asks the window to close in the way of an installer that replaces the program (Restart Manager), while it has edits that are
# not saved. Nothing is installed. Uses a copy of the program and of the file in $Out, so that no other Geotiffy is asked. Run
# from the repository root.
param([Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$File)
$drive=Join-Path $PSScriptRoot 'drive-window.ps1'
$Out=(Resolve-Path $Out).Path; $place=Join-Path $Out 'copy'; $null=New-Item -ItemType Directory -Force (Join-Path $place 'target\release')
$program=Join-Path $place 'target\release\geotiffy.exe'; Copy-Item 'target\release\geotiffy.exe' $program -Force
Copy-Item $File (Join-Path $Out 'edited.tif') -Force; $File=Join-Path $Out 'edited.tif'
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class Installer {
  [DllImport("rstrtmgr.dll", CharSet = CharSet.Unicode)] static extern int RmStartSession(out uint session, int flags, StringBuilder key);
  [DllImport("rstrtmgr.dll", CharSet = CharSet.Unicode)] static extern int RmRegisterResources(uint session, uint files, string[] names, uint n, IntPtr a, uint m, string[] b);
  [DllImport("rstrtmgr.dll")] static extern int RmShutdown(uint session, uint flags, IntPtr status);
  [DllImport("rstrtmgr.dll")] static extern int RmEndSession(uint session);
  public static int AskToClose(string file) { uint session; int wrong = RmStartSession(out session, 0, new StringBuilder(40));
    if (wrong != 0) throw new Exception("no session: " + wrong);
    wrong = RmRegisterResources(session, 1, new[] { file }, 0, IntPtr.Zero, 0, null);
    if (wrong == 0) wrong = RmShutdown(session, 0, IntPtr.Zero);
    RmEndSession(session); return wrong; }
}
'@
Push-Location $place
try {
  . $drive
  Start-Sleep -Seconds 2
  Press 'More for edited'; Press 'Edit'; Start-Sleep 1; Click 900 600; Enter-Number 'Value:' '400'; Press 'Change the pixels'; Start-Sleep 1
  "answer to the installer: $([Installer]::AskToClose($program))"
  "window stays open: $(-not $p.HasExited)"; Start-Sleep 1; [Shot]::Save($h,"$Out\asked.png")
  # It no longer drew anything when winit's invisible window was gone.
  Press 'Close without saving'; "closes when told so: $($p.WaitForExit(6000))"
} catch { "FAILED: $_" } finally {
  Pop-Location
  if($p.HasExited){ 'exit code 0x{0:X}' -f $p.ExitCode } else { Stop-It }
}
