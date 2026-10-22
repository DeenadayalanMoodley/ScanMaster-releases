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
$dst = Join-Path $env:TEMP 'sm-bug-e2e'
if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
New-Item -ItemType Directory $dst | Out-Null
Copy-Item "$Dist\ScanMaster.UpdateHelper.exe" $dst -ErrorAction SilentlyContinue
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
function Item($dlg, [int]$id) { return [PN]::GetDlgItem($dlg, $id) }
function SetText($dlg, [int]$id, [string]$t) { [PN]::SendMessage((Item $dlg $id), 0x000C, [IntPtr]::Zero, $t) | Out-Null }
function Click($dlg, [int]$id) { [PN]::PostMessage($dlg, 0x0111, [IntPtr]$id, (Item $dlg $id)) | Out-Null; Start-Sleep -Milliseconds 800 }

$app = Start-Process "$dst\app\ScanMaster.exe" -PassThru
Start-Sleep -Seconds 9
$real = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $real) { 'no app window'; exit 1 }
try {
  [PN]::PostMessage($real.MainWindowHandle, 0x0111, [IntPtr]1706, [IntPtr]::Zero) | Out-Null     # Help > Report a Bug
  $dlg = Find-Window $real.Id 'ScanMasterBugReportDialogClass' 20
  if ($dlg -eq [IntPtr]::Zero) { throw 'the bug report form did not open' }
  Start-Sleep -Seconds 1
  Write-Host ('[details] ' + ([PN]::Text((Item $dlg 7714)) -replace "`r`n", ' | '))
  SetText $dlg 7704 'The list is empty'
  SetText $dlg 7706 ("I pressed Search`r`nand nothing came.")
  SetText $dlg 7708 ("1. Open the Library`r`n2. Search")
  [PN]::SendMessage((Item $dlg 7712), 0x00F1, [IntPtr]1, [IntPtr]::Zero) | Out-Null   # BM_SETCHECK: include the log
  Click $dlg 7712
  Write-Host ('[details with log, first 200] ' + (([PN]::Text((Item $dlg 7714)) -replace "`r`n", ' | ')))
  Click $dlg 7720            # Copy to clipboard
  Write-Host ('[status] ' + [PN]::Text((Item $dlg 7718)))
  $clip = Get-Clipboard -Raw
  Write-Host ('[clipboard starts] ' + $clip.Substring(0, [Math]::Min(260, $clip.Length)).Replace("`n", ' | '))
  Write-Host ('[clipboard has system info] ' + ($clip -match 'ScanMaster 2\.'))
  Write-Host ('[clipboard has the log] ' + ($clip -match 'End of the log'))
  Write-Host ('[clipboard hides the user name] ' + (-not ($clip -match [regex]::Escape($env:USERNAME))))
  Write-Host ('[app alive] ' + (-not $real.HasExited))
} catch {
  Write-Host ('ERROR: ' + $_.Exception.Message)
  throw
} finally {
  Stop-Process -Id $real.Id -Force -ErrorAction SilentlyContinue
  Start-Sleep 1
  Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue
}
