# Runs Swarf on a made-up disk, clicks through it and saves pictures. Needs Windows, Python and admin rights.
param([string]$Exe, [string]$Out)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = Resolve-Path $Out

# A small virtual disk, so that the pictures show no real files.
$disk = "$env:TEMP\swarf.vhdx"
@"
create vdisk file="$disk" maximum=6144 type=expandable
attach vdisk
create partition primary
format fs=ntfs label="Media" quick
assign letter=S
"@ | Set-Content "$env:TEMP\disk.txt" -Encoding ascii
diskpart /s "$env:TEMP\disk.txt" | Out-Host
python "$PSScriptRoot\sample.py" S:\
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class W {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll", CharSet = CharSet.Ansi)] public static extern bool EnumDisplaySettingsA(string d, int i, ref M m);
  [DllImport("user32.dll", CharSet = CharSet.Ansi)] public static extern int ChangeDisplaySettingsA(ref M m, int f);
  public struct P { public int X, Y; } public struct R { public int L, T, Rr, B; }
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Ansi)] public struct M {
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Name;
    public short V1, V2, Size, Extra; public int Fields, X, Y, O, F; public short C, D, Y2, T, Co;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Form;
    public short Log; public int Bits, Width, Height, Flags, Hz, I1, I2, I3, I4, I5, I6, I7, I8;
  }
}
"@
[W]::SetProcessDPIAware() | Out-Null

# The largest screen this machine offers, up to 1920 x 1200.
$best = $null; $m = New-Object W+M; $m.Size = [Runtime.InteropServices.Marshal]::SizeOf($m)
for ($i = 0; [W]::EnumDisplaySettingsA([NullString]::Value, $i, [ref]$m); $i++) {
  if ($m.Width -le 1920 -and $m.Height -le 1200 -and (-not $best -or $m.Width * $m.Height -gt $best.Width * $best.Height)) { $best = $m }
}
if ($best) { "screen: $($best.Width) x $($best.Height), result $([W]::ChangeDisplaySettingsA([ref]$best, 0))"; Start-Sleep 2 }
function Set-Light($on) { Set-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize AppsUseLightTheme $on -Type DWord }

function Start-Swarf($argument) {
  $script:p = if ($argument) { Start-Process $Exe $argument -PassThru } else { Start-Process $Exe -PassThru }
  for ($i = 0; $i -lt 50 -and $p.MainWindowHandle -eq 0; $i++) { Start-Sleep -Milliseconds 100; $p.Refresh() }
  $script:h = $p.MainWindowHandle
  [W]::MoveWindow($h, 40, 20, 1240, 800, $true) | Out-Null
  [W]::SetForegroundWindow($h) | Out-Null
  Start-Sleep -Milliseconds 1500
}
function Get-Area { $c = New-Object W+P; $r = New-Object W+R; [W]::ClientToScreen($h, [ref]$c) | Out-Null; [W]::GetClientRect($h, [ref]$r) | Out-Null; @($c.X, $c.Y, $r.Rr, $r.B) }
function Click([int]$x, [int]$y) {
  $a = Get-Area
  if ($x -lt 0) { $x += $a[2] }; if ($y -lt 0) { $y += $a[3] }
  [W]::SetCursorPos($a[0] + $x, $a[1] + $y) | Out-Null; Start-Sleep -Milliseconds 150
  [W]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); [W]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 500
}
function Save($name) {
  $r = New-Object W+R; [W]::GetWindowRect($h, [ref]$r) | Out-Null
  $b = New-Object Drawing.Bitmap ($r.Rr - $r.L), ($r.B - $r.T)
  $g = [Drawing.Graphics]::FromImage($b); $dc = $g.GetHdc()
  [W]::PrintWindow($h, $dc, 2) | Out-Null  # 2: also what Direct2D drew
  $g.ReleaseHdc($dc); $b.Save("$Out\$name.png"); $g.Dispose(); $b.Dispose()
}
function Keys($k) { [Windows.Forms.SendKeys]::SendWait($k); Start-Sleep -Milliseconds 400 }

Set-Light 0
Start-Swarf
Save 1-start
"memory at the start: $([math]::Round($p.WorkingSet64 / 1MB)) MB"
$p.Kill()

Start-Swarf 'S:\'
Save 2-map
Click 300 250
Keys '{DELETE}'
Save 3-question
Keys '{TAB}'; Keys '{ENTER}'
Start-Sleep -Seconds 2
Save 4-deleted
Get-ChildItem 'S:\$Recycle.Bin' -Recurse -Force -File -ErrorAction SilentlyContinue | ForEach-Object { "in the bin: $($_.Name) $($_.Length)" }
$p.Refresh(); "memory with the map: $([math]::Round($p.WorkingSet64 / 1MB)) MB"
Click -178 29     # Colour by age
Save 5-age
Click -178 29
Click -208 135    # Copies
Click -306 244    # Find copies
Start-Sleep -Seconds 2
Click -290 206    # Tick all but the oldest
Save 8-copies
$p.Kill()

Set-Light 1
Start-Swarf 'S:\Users\Sam'
Save 6-light
$p.Kill()
Set-Light 0

# The whole system drive.
Start-Swarf 'C:\'
Start-Sleep -Seconds 15
Save 7-system-drive
$p.Refresh(); "memory with C: $([math]::Round($p.WorkingSet64 / 1MB)) MB, highest $([math]::Round($p.PeakWorkingSet64 / 1MB)) MB"
$p.Kill()
