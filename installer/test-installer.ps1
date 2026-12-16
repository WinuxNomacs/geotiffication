# Installs, upgrades and uninstalls Geotiffy, for one user and for everyone, and looks at what Windows then knows about it. It
# changes the machine it runs on, so it runs only on GitHub's, which are thrown away. Wants in dist the installer of this
# version, and as a trial that of 0.0.1. Pictures of the pages go to $Out.
param([Parameter(Mandatory)][string]$Version, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'This installs programs. It runs only on the machines of GitHub.' }

$null = New-Item -ItemType Directory -Force $Out; $Out = (Resolve-Path $Out).Path
$new = (Resolve-Path "dist\geotiffy-$Version-windows-x64.msi").Path
$old = (Resolve-Path 'dist\trial-geotiffy-0.0.1-windows-x64.msi').Path
$ofUser = "$env:LOCALAPPDATA\Programs\geotiffy"; $ofEveryone = "$env:ProgramFiles\geotiffy"
$script:wrong = 0

function Test-That([string]$what, [bool]$isTrue) {
  if ($isTrue) { "  good   $what" } else { $script:wrong++; "  WRONG  $what"; "::error::$what" }
}
# Runs Windows Installer without its pages. Expects this answer, and where it refuses, this reason in what it writes down.
function Invoke-Installer([string]$what, [string]$arguments, [int]$expected, [string]$reason) {
  $log = Join-Path $Out (($what -replace '[^\w]+', '-') + '.log')
  $p = Start-Process msiexec.exe -ArgumentList "$arguments /qn /norestart /l*v `"$log`"" -PassThru -Wait
  Test-That "$what (answer $($p.ExitCode))" ($p.ExitCode -eq $expected)
  if ($reason) { Test-That "the reason is: $reason" ([bool](Select-String -LiteralPath $log -SimpleMatch $reason -Quiet)) }
}
function Get-Installed {
  $places = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*'
  @(Get-ItemProperty $places -ErrorAction SilentlyContinue | Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -ceq 'Geotiffy' } | ForEach-Object DisplayVersion)
}
function Get-Value([string]$key, [string]$name) {
  $item = Get-Item -LiteralPath "Registry::$key" -ErrorAction SilentlyContinue
  if ($item) { $item.GetValue($name) } else { $null }
}
# What has to be there for one user or for everyone, or must be gone.
function Test-Installation([string]$scope, [string]$version, [bool]$withDesktop) {
  $isUser = $scope -eq 'user'
  $folder = if ($isUser) { $ofUser } else { $ofEveryone }
  $root = if ($isUser) { 'HKEY_CURRENT_USER' } else { 'HKEY_LOCAL_MACHINE' }
  $links = if ($isUser) { 'Programs', 'DesktopDirectory' } else { 'CommonPrograms', 'CommonDesktopDirectory' }
  $program = "$folder\geotiffy.exe"
  $path = [Environment]::GetEnvironmentVariable('PATH', $(if ($isUser) { 'User' } else { 'Machine' }))
  $inPath = @("$path" -split ';' | Where-Object { $_.TrimEnd('\') -eq $folder }).Count
  $start = Join-Path ([Environment]::GetFolderPath($links[0])) 'Geotiffy.lnk'
  $desktop = Join-Path ([Environment]::GetFolderPath($links[1])) 'Geotiffy.lnk'
  $classes = "$root\Software\Classes"
  $installed = @(Get-Installed)

  if (-not $version) {
    Test-That 'it is in no list of programs' ($installed.Count -eq 0)
    Test-That 'its folder is gone' (-not (Test-Path $folder))
    Test-That 'the shortcuts are gone' (-not (Test-Path $start) -and -not (Test-Path $desktop))
    Test-That 'it is no longer in the PATH' ($inPath -eq 0)
    $left = foreach ($key in "$classes\geotiffy.Project", "$classes\geotiffy.GeoTIFF", "$root\Software\geotiffy") { if (Test-Path -LiteralPath "Registry::$key") { $key } }
    foreach ($ending in '.tif', '.tiff') { if ($null -ne (Get-Value "$classes\$ending\OpenWithProgids" 'geotiffy.GeoTIFF')) { $left = @($left) + $ending } }
    if ($null -ne (Get-Value "$root\Software\RegisteredApplications" 'geotiffy')) { $left = @($left) + 'RegisteredApplications' }
    if ((Get-Value "$classes\.geotiffy" '') -eq 'geotiffy.Project') { $left = @($left) + '.geotiffy' }
    Test-That "nothing is left in the registry $left" (-not $left)
    return
  }
  Test-That "version $version alone is in the list of programs: $installed" ($installed.Count -eq 1 -and $installed[0] -eq $version)
  Test-That 'the program starts' ([bool]((& $program --version) -match '^geotiffy '))
  Test-That 'the licences are beside it' ((Test-Path "$folder\THIRD-PARTY.txt") -and (Test-Path "$folder\LICENSE-MIT.txt") -and (Test-Path "$folder\LICENSE-APACHE.txt"))
  $shell = New-Object -ComObject WScript.Shell
  Test-That 'the Start menu leads to it' ((Test-Path $start) -and $shell.CreateShortcut($start).TargetPath -eq $program)
  Test-That "a shortcut on the desktop: $withDesktop" ((Test-Path $desktop) -eq $withDesktop)
  Test-That 'it is in the PATH once' ($inPath -eq 1)
  Test-That 'projects belong to it' ((Get-Value "$classes\.geotiffy" '') -eq 'geotiffy.Project')
  Test-That 'projects open with it' ((Get-Value "$classes\geotiffy.Project\shell\open\command" '') -eq "`"$program`" `"%1`"")
  foreach ($ending in '.tif', '.tiff') { Test-That "it is offered for $ending" ($null -ne (Get-Value "$classes\$ending\OpenWithProgids" 'geotiffy.GeoTIFF')) }
  Test-That 'it does not take GeoTIFF files over' ((Get-Value "$classes\.tif" '') -ne 'geotiffy.GeoTIFF')
  Test-That 'it is among the default apps' ((Get-Value "$root\Software\RegisteredApplications" 'geotiffy') -eq 'Software\geotiffy\Capabilities')
}

Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class Pages {
  delegate bool Each(IntPtr window, IntPtr given);
  [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr given);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr window, Each each, IntPtr given);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int length);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder text, int length);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr window);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
  static string Text(IntPtr window) { var text = new StringBuilder(500); GetWindowText(window, text, 500); return text.ToString(); }
  static string Class(IntPtr window) { var text = new StringBuilder(100); GetClassName(window, text, 100); return text.ToString(); }
  // Presses a button on the page that is open. False while there is none of this name.
  public static bool Press(string name) { bool done = false;
    EnumWindows((page, a) => { if (!IsWindowVisible(page) || Class(page) != "MsiDialogCloseClass") return true;
      EnumChildWindows(page, (button, b) => {
        if (Class(button) == "Button" && IsWindowVisible(button) && IsWindowEnabled(button) && Text(button).Replace("&", "").StartsWith(name)) {
          PostMessage(button, 0xF5, IntPtr.Zero, IntPtr.Zero); done = true; return false; }
        return true; }, IntPtr.Zero);
      return !done; }, IntPtr.Zero);
    return done; }
}
'@
function Save-Screen([string]$name) {
  $size = [Windows.Forms.Screen]::PrimaryScreen.Bounds.Size
  $picture = New-Object Drawing.Bitmap $size.Width, $size.Height
  $graphics = [Drawing.Graphics]::FromImage($picture)
  try { $graphics.CopyFromScreen(0, 0, 0, 0, $size); $picture.Save((Join-Path $Out "$name.png")) } catch { "  no picture ${name}: $_" } finally { $graphics.Dispose(); $picture.Dispose() }
}
# Goes through the pages as a person does.
function Invoke-Pages([string]$name, [string]$file, [string[]]$buttons) {
  $p = Start-Process msiexec.exe -ArgumentList "/i `"$file`" /l*v `"$Out\$name.log`"" -PassThru
  $n = 0
  foreach ($button in $buttons) {
    $n++
    for ($i = 0; $i -lt 240; $i++) {
      Start-Sleep -Milliseconds 500
      if ($i -eq 2) { Save-Screen "$name-$n-before-$($button -replace '\W', '-')" }
      if ($i -ge 2 -and [Pages]::Press($button)) { break }
    }
    if ($i -eq 240) { Save-Screen "$name-stuck"; Test-That "${name}: there is a button $button" $false; Stop-Process -Id $p.Id; return }
  }
  Test-That "${name}: the pages come to an end" $p.WaitForExit(60000)
  Test-That "$name (answer $($p.ExitCode))" ($p.ExitCode -eq 0)
}
# A copy of an installer that fails after it has put its files in. 1058 is a command (34) that runs while the changes are made (1024).
function New-BrokenInstaller([string]$file) {
  $broken = Join-Path $env:RUNNER_TEMP 'broken.msi'; Copy-Item $file $broken -Force
  $installer = New-Object -ComObject WindowsInstaller.Installer
  $database = $installer.OpenDatabase($broken, 1)
  foreach ($change in "INSERT INTO ``CustomAction`` (``Action``, ``Type``, ``Source``, ``Target``) VALUES ('Fail', 1058, 'APPLICATIONFOLDER', '[SystemFolder]cmd.exe /c exit 1')",
    "INSERT INTO ``InstallExecuteSequence`` (``Action``, ``Sequence``) VALUES ('Fail', 6550)") {
    $view = $database.OpenView($change); $null = $view.Execute(); $null = $view.Close(); $null = [Runtime.InteropServices.Marshal]::ReleaseComObject($view)
  }
  $null = $database.Commit()
  $null = [Runtime.InteropServices.Marshal]::ReleaseComObject($database); $null = [Runtime.InteropServices.Marshal]::ReleaseComObject($installer)
  $broken
}

# Work of the user, in a folder with a space and letters of other alphabets.
$work = Join-Path $env:RUNNER_TEMP "My maps $([char]0xE4)$([char]0x5730)"; $null = New-Item -ItemType Directory -Force $work
$project = Join-Path $work 'survey.geotiffy'
python -m venv "$env:RUNNER_TEMP\python"; & "$env:RUNNER_TEMP\python\Scripts\pip" install --quiet (Get-Item 'dist\geotiffy-*.whl').FullName
Copy-Item 'crates\core\tests\data\aukerman\dsm.tif' $work
& "$env:RUNNER_TEMP\python\Scripts\python" -c "import sys, geotiffy; geotiffy.Project([geotiffy.Layer(sys.argv[1])]).save(sys.argv[2])" (Join-Path $work 'dsm.tif') $project
$hash = (Get-FileHash $project).Hash

'== For one user: the older version'
Invoke-Installer 'install the older version' "/i `"$old`"" 0
Test-Installation 'user' '0.0.1' $false

'== A project opens with a double-click, and settings are kept'
Start-Process $project
$window = $null
for ($i = 0; $i -lt 60 -and -not $window; $i++) { Start-Sleep -Milliseconds 500; $window = Get-Process geotiffy -ErrorAction SilentlyContinue | Where-Object MainWindowTitle -Match 'survey' }
Start-Sleep 3; Save-Screen 'project'
Test-That "the window shows the project: $($window.MainWindowTitle)" ([bool]$window)
if ($window) { $null = $window.CloseMainWindow(); Test-That 'the window closes' $window.WaitForExit(15000) }
$settings = @(Get-ChildItem "$env:APPDATA\geotiffy" -Recurse -File -ErrorAction SilentlyContinue)
Test-That "there are settings: $($settings.Name)" ($settings.Count -gt 0)

'== An upgrade that fails halfway puts everything back'
Invoke-Installer 'a failing upgrade' "/i `"$(New-BrokenInstaller $new)`"" 1603 'CustomAction Fail returned actual error code 1'
Test-Installation 'user' '0.0.1' $false

'== Upgrade while the window is open'
$open = Start-Process "$ofUser\geotiffy.exe" -PassThru; Start-Sleep 5
Invoke-Installer 'upgrade with an open window' "/i `"$new`"" 0
Test-That 'the window was closed' $open.WaitForExit(5000)
if (-not $open.HasExited) { Stop-Process -Id $open.Id }
Test-Installation 'user' $Version $false
Test-That 'the settings are still there' (-not ($settings | Where-Object { -not (Test-Path $_.FullName) }))

'== An older version, and one for everyone beside it, are refused'
Invoke-Installer 'an older version over a newer one' "/i `"$old`"" 1603 'A newer version of Geotiffy is already installed'
Invoke-Installer 'for everyone beside that of the user' "/i `"$old`" ALLUSERS=1" 1603 'Geotiffy is already installed for you alone'
# The same installer once more repairs what is there, whatever it is told.
Invoke-Installer 'the same installer for everyone' "/i `"$new`" ALLUSERS=1" 0
Test-That 'nothing is in the folder for everyone' (-not (Test-Path $ofEveryone))
Test-Installation 'user' $Version $false

'== Uninstall'
Invoke-Installer 'uninstall' "/x `"$new`"" 0
Test-Installation 'user' '' $false
Test-That 'settings and projects stay' ((Test-Path $settings[0].FullName) -and (Get-FileHash $project).Hash -eq $hash)

'== For everyone, with all parts'
Invoke-Installer 'install for everyone' "/i `"$old`" ALLUSERS=1 ADDLOCAL=ALL" 0
Test-Installation 'everyone' '0.0.1' $true
Invoke-Installer 'for one user beside that of everyone' "/i `"$new`"" 1603 'Geotiffy is already installed for everyone'
Invoke-Installer 'upgrade for everyone' "/i `"$new`" ALLUSERS=1" 0
Test-Installation 'everyone' $Version $true
Invoke-Installer 'uninstall for everyone' "/x `"$new`"" 0
Test-Installation 'everyone' '' $false

'== Through the pages'
Invoke-Pages 'pages-for-me' $new 'I accept', 'Install', 'Finish'
Test-Installation 'user' $Version $false
Invoke-Installer 'uninstall after the pages' "/x `"$new`"" 0
Invoke-Pages 'pages-for-everyone' $new 'I accept', 'Advanced', 'Install for all', 'Next', 'Next', 'Install', 'Finish'
Test-Installation 'everyone' $Version $false
Invoke-Installer 'uninstall at the end' "/x `"$new`"" 0

if ($script:wrong) { throw "$script:wrong checks went wrong" }
'All is good.'
