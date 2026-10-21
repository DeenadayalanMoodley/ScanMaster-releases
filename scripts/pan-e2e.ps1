<#
.SYNOPSIS
    Checks the pan (left-right position) controls in Speech Settings: the sliders exist with the right range, move
    their labels, and the profile's pan is saved.
.DESCRIPTION
    Runs an isolated portable copy of dist\ScanMaster-rust (never your own install). Uses posted messages to
    specific windows only (no global keyboard or mouse input).
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
$dst = Join-Path $env:TEMP 'sm-pan-e2e'
if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
New-Item -ItemType Directory $dst | Out-Null
Copy-Item "$Dist\ScanMaster.exe", "$Dist\ScanMaster.UpdateHelper.exe" $dst
Copy-Item "$Dist\app" "$dst\app" -Recurse
Set-Content "$dst\portable.marker" 'portable'

Add-Type -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class PN {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, StringBuilder l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, string l);
  public static List<IntPtr> Tops(uint pid) { var l = new List<IntPtr>(); EnumWindows((h, x) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static string Cls(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  public static string Text(IntPtr h) { int n = SendMessage(h, 0x000E, IntPtr.Zero, IntPtr.Zero).ToInt32(); var s = new StringBuilder(n + 2); SendMessage(h, 0x000D, (IntPtr)(n + 1), s); return s.ToString(); }
}
'@

function Find-Window([uint32]$procId, [string]$class, [int]$seconds = 20) {
  for ($i = 0; $i -lt $seconds * 2; $i++) {
    foreach ($h in [PN]::Tops($procId)) { if ([PN]::Cls($h) -eq $class -and [PN]::IsWindowVisible($h)) { return $h } }
    Start-Sleep -Milliseconds 500
  }
  return [IntPtr]::Zero
}
function Slider($dlg, [int]$id, [int]$position, [int]$labelId) {
  $s = [PN]::GetDlgItem($dlg, $id)
  if ($s -eq [IntPtr]::Zero) { throw "slider $id not found" }
  $min = [PN]::SendMessage($s, 0x0401, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()   # TBM_GETRANGEMIN
  $max = [PN]::SendMessage($s, 0x0402, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()   # TBM_GETRANGEMAX
  [PN]::SendMessage($s, 0x0405, [IntPtr]1, [IntPtr]$position) | Out-Null         # TBM_SETPOS
  [PN]::SendMessage($dlg, 0x0114, [IntPtr]4, $s) | Out-Null                       # WM_HSCROLL (a slider moved)
  Write-Host ("[slider $id] range $min..$max, set $position, label '" + [PN]::Text([PN]::GetDlgItem($dlg, $labelId)) + "'")
}

$app = Start-Process "$dst\ScanMaster.exe" -PassThru
Start-Sleep -Seconds 9
$real = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $real) { 'no app window'; exit 1 }
try {
  [PN]::PostMessage($real.MainWindowHandle, 0x0111, [IntPtr]1648, [IntPtr]::Zero) | Out-Null    # Speech > Speech Settings
  $dlg = Find-Window $real.Id 'ScanMasterSpeechSettingsDialogClass' 20
  if ($dlg -eq [IntPtr]::Zero) { throw 'Speech Settings did not open' }
  Start-Sleep -Seconds 2
  Slider $dlg 4240 -5 4241      # profile pan: left 50%
  Slider $dlg 4242 7 4243       # element pan: right 70%
  Slider $dlg 4240 0 4241
  Slider $dlg 4240 -5 4241
  # Save the profile with that pan
  [PN]::SendMessage([PN]::GetDlgItem($dlg, 4216), 0x000C, [IntPtr]::Zero, 'Pan test') | Out-Null     # profile name
  [PN]::PostMessage($dlg, 0x0111, [IntPtr]4217, [PN]::GetDlgItem($dlg, 4217)) | Out-Null            # Save profile
  Start-Sleep -Seconds 2
  Write-Host ('[app alive] ' + (-not $real.HasExited))
} catch {
  Write-Host ('ERROR: ' + $_.Exception.Message)
  throw
} finally {
  Start-Sleep 1
  Stop-Process -Id $real.Id -Force -ErrorAction SilentlyContinue
  Start-Sleep 1
  $db = "$dst\scan_master.db"
  if (Test-Path $db) {
    Copy-Item $db "$env:TEMP\pan-e2e.db" -Force
    python -c "import sqlite3; c=sqlite3.connect(r'$env:TEMP\pan-e2e.db'); print('[profiles]', c.execute('select name, pan from speech_profiles').fetchall())"
  }
  Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue
}
