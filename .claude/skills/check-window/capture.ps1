# Waits for a window whose title starts with "geotiffication" and captures that window only. Also finds WSL's windows.
param([Parameter(Mandatory)][string]$Out, [int]$Seconds = 12)
Add-Type -ReferencedAssemblies System.Drawing @'
using System; using System.Text; using System.Drawing; using System.Runtime.InteropServices;
public static class Find {
  delegate bool P(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public static string Shoot(string path) {
    IntPtr found = IntPtr.Zero; string title = "";
    EnumWindows((h, l) => {
      var s = new StringBuilder(300); GetWindowText(h, s, 300); string t = s.ToString();
      if (IsWindowVisible(h) && (t == "geotiffication" || t.StartsWith("geotiffication ("))) { found = h; title = t; }
      return true; }, IntPtr.Zero);
    if (found == IntPtr.Zero) return null;
    R r; GetWindowRect(found, out r);
    using (var b = new Bitmap(r.Rt - r.L, r.B - r.T)) {
      using (var g = Graphics.FromImage(b)) { IntPtr dc = g.GetHdc(); PrintWindow(found, dc, 2); g.ReleaseHdc(dc); }
      b.Save(path); return "captured '" + title + "', " + b.Width + " x " + b.Height; }
  }
}
'@
[Find]::SetProcessDPIAware() | Out-Null
foreach ($try in 1..($Seconds * 2)) {
  if ([Find]::Shoot($Out)) { Start-Sleep -Seconds 3; [Find]::Shoot($Out); return }
  Start-Sleep -Milliseconds 500
}
'no window appeared'
