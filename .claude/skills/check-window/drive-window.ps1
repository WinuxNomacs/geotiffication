# Starts the program with a file, and offers functions to press its buttons through the accessibility interface of Windows. The
# clicks are sent to the window itself, so the real mouse is left alone. Dot-sourced by the other scripts, which set $Out and
# $File, and run from the repository root.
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
  // With the left button down, in steps, so that the program sees the pointer move between frames. It is pressed at once, as in Click.
  public static void Drag(IntPtr h, int x0, int y0, int x1, int y1) {
    Move(h, x0, y0);
    PostMessage(h, 0x201, (IntPtr)1, (IntPtr)((y0 << 16) | x0)); System.Threading.Thread.Sleep(50);
    for (int i = 1; i <= 20; i++) { int x = x0 + (x1 - x0) * i / 20, y = y0 + (y1 - y0) * i / 20;
      PostMessage(h, 0x200, (IntPtr)1, (IntPtr)((y << 16) | x)); System.Threading.Thread.Sleep(30); }
    PostMessage(h, 0x202, IntPtr.Zero, (IntPtr)((y1 << 16) | x1)); }
  [DllImport("user32.dll")] static extern uint MapVirtualKey(uint key, uint kind);
  // Windows puts the character at the end of the queue, and the program looks for it right behind the key. So the key goes up later.
  public static void Key(IntPtr h, int key) { int scan = (int)MapVirtualKey((uint)key, 0) << 16;
    PostMessage(h, 0x100, (IntPtr)key, (IntPtr)(scan | 1)); System.Threading.Thread.Sleep(60); PostMessage(h, 0x101, (IntPtr)key, (IntPtr)(scan | 1 | unchecked((int)0xC0000000))); }
  public static void Save(IntPtr h, string p) { R r; GetWindowRect(h, out r);
    using (var b = new Bitmap(r.Rt - r.L, r.B - r.T)) { using (var g = Graphics.FromImage(b)) { IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc); } b.Save(p); } }
}
'@
[Shot]::SetProcessDPIAware() | Out-Null
$A=[Windows.Automation.AutomationElement]; $T=[Windows.Automation.TreeScope]
# Settings go to $Out, never to those of the user, and start new: the steps expect the panels where they first are.
$env:GEOTIFFY_SETTINGS=Join-Path (Resolve-Path $Out) 'settings.ron'; Remove-Item $env:GEOTIFFY_SETTINGS -ErrorAction SilentlyContinue
$p=Start-Process (Join-Path $PWD 'target\release\geotiffy.exe') -ArgumentList "`"$File`"" -PassThru; $null=$p.Handle
$clock=[Diagnostics.Stopwatch]::StartNew()
while($p.MainWindowTitle -ne 'Geotiffy' -and $clock.ElapsedMilliseconds -lt 15000){Start-Sleep -Milliseconds 25;$p.Refresh()}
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
# Types numbers into a field, with their digits, point and minus.
function Enter-Number($field,$text){ $type=New-Object Windows.Automation.PropertyCondition($A::ControlTypeProperty,[Windows.Automation.ControlType]::Edit)
  $name=New-Object Windows.Automation.PropertyCondition($A::NameProperty,$field); $both=New-Object Windows.Automation.AndCondition($type,$name)
  $e=$w.FindFirst($T::Descendants,$both); if(-not $e){throw "no field: $field"}; ClickOn $e
  foreach($c in $text.ToCharArray()){ [Shot]::Key($h, $(switch($c){ '.' {0xBE} '-' {0xBD} default {[int]$c} })) }; Start-Sleep -Milliseconds 500; "typed $text" }
function Click($x,$y){ [Shot]::Click($h,$x,$y); Start-Sleep -Milliseconds 700 }
function Stop-It {
  $p.CloseMainWindow()|Out-Null
  if(-not $p.WaitForExit(6000)){'had to be stopped';Stop-Process -Id $p.Id;$p.WaitForExit()}
  'exit code 0x{0:X}' -f $p.ExitCode
}
