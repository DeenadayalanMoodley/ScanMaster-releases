<#
.SYNOPSIS
    Checks the menu bar self-check: no false alarm at normal scaling, and the repair leaves the menu intact.
.DESCRIPTION
    Runs an isolated copy of dist\ScanMaster-rust twice - normally, and with SCANMASTER_FORCE_MENU_REPAIR=1,
    which makes it take the menu off the window and put it back every time it looks. Each time the window is
    maximized and restored (posted system commands only), then the [Frame] lines of its log are shown, the
    menu is counted through its window handle, and a picture of the top of the window is saved if -ShotDir is given.
#>
param(
    [string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust',
    [string]$ShotDir = ''
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public class MB {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern IntPtr GetMenu(IntPtr h);
  [DllImport("user32.dll")] public static extern int GetMenuItemCount(IntPtr m);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint f);
}
'@
function Run-Once([string]$label, [string]$force) {
  $dst = Join-Path $env:TEMP 'sm-menubar'
  if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
  New-Item -ItemType Directory $dst | Out-Null
  Copy-Item "$Dist\ScanMaster.exe", "$Dist\ScanMaster.UpdateHelper.exe" $dst
  Copy-Item "$Dist\app" "$dst\app" -Recurse
  Set-Content "$dst\portable.marker" 'portable'
  if ($force) { $env:SCANMASTER_FORCE_MENU_REPAIR = $force }
  $proc = Start-Process "$dst\ScanMaster.exe" -PassThru
  Remove-Item Env:SCANMASTER_FORCE_MENU_REPAIR -ErrorAction SilentlyContinue
  Start-Sleep -Seconds 9
  $app = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
  if (-not $app) { Write-Host "[$label] no window"; return }
  try {
    $h = $app.MainWindowHandle
    foreach ($cmd in 0xF030, 0xF120) {   # SC_MAXIMIZE, SC_RESTORE
      [MB]::PostMessage($h, 0x0112, [IntPtr]$cmd, [IntPtr]::Zero) | Out-Null
      Start-Sleep -Seconds 2
    }
    $menu = [MB]::GetMenu($h)
    Write-Host ("[$label] top-level menu items: " + [MB]::GetMenuItemCount($menu))
    if ($ShotDir) {
      New-Item -ItemType Directory -Force $ShotDir | Out-Null
      $r = New-Object MB+RECT; [MB]::GetWindowRect($h, [ref]$r) | Out-Null
      $bmp = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
      $g = [System.Drawing.Graphics]::FromImage($bmp); $hdc = $g.GetHdc(); [MB]::PrintWindow($h, $hdc, 2) | Out-Null; $g.ReleaseHdc($hdc); $g.Dispose()
      $crop = $bmp.Clone((New-Object System.Drawing.Rectangle -ArgumentList 0, 0, ([Math]::Min($bmp.Width, 900)), ([Math]::Min($bmp.Height, 130))), $bmp.PixelFormat)
      $crop.Save((Join-Path $ShotDir "$label.png"))
    }
    Get-Content "$dst\scanmaster.log" | Where-Object { $_ -match '\[Frame\]' } | ForEach-Object { Write-Host ("[$label] " + $_.Substring(24)) }
  } finally {
    Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
    Start-Sleep 1
    Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue
  }
}
Run-Once 'normal' ''
Run-Once 'forced-repair' '1'
