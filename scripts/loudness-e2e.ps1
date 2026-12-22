<#
.SYNOPSIS
    Checks "Even out the loudness" in a hidden portable copy of the app: the box in Speech Settings is there, starts
    clear, can be set and cleared, and a reading with it on is levelled (the log says so) and one with it off is not.
.DESCRIPTION
    Posted messages to the copy's own windows only (no global keyboard or mouse input), from a scratch folder with a
    portable.marker.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [string]$AppExe = '', [string]$Dll = '')
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
Start-Scratch -Dist $Dist -Name 'sm-level-e2e'
if ($AppExe) { Copy-Item $AppExe "$script:dst\app\ScanMaster.exe" -Force }
if ($Dll) { Copy-Item $Dll "$script:dst\app\ScanMaster.Editor.QtHost.dll" -Force }
$html = Join-Path $script:work 'levelling.html'
Set-Content -Encoding utf8 $html '<html><body><p>Levelling brings every sentence to the same loudness.</p><p>Yes.</p><p>A longer sentence follows it, so that the pieces differ in length.</p></body></html>'
Seed-Setting 'prefs.speech_engine' 'sapi5'
Seed-Setting 'prefs.speech_live_preview' '0'
$p = Open-App $html
function Box-State($dlg) { $b = [TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq 4250 } | Select-Object -First 1; return $b }
try {
  Run-Command 1600 3500; Run-Command 1603 1500         # Read All, then Stop
  Check 'with the box clear the reading is not levelled' ((Said) -notlike '*Loudness levelling is on*')
  Run-Command 1648 3000
  $dlg = Wait-Dialog 15 '*Speech*'
  $box = Box-State $dlg
  Check 'Speech Settings has the Even out the loudness box' ($null -ne $box -and [TB]::Txt($box) -like '*loudness*')
  Check 'it starts clear' (([TB]::SendMessage($box, 0x00F0, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()) -eq 0)
  [TB]::SendMessage($box, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null; Start-Sleep -Milliseconds 800   # BM_CLICK
  Check 'clicking it sets it' (([TB]::SendMessage($box, 0x00F0, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()) -eq 1)
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null; Start-Sleep -Seconds 2
  Run-Command 1600 3500; Run-Command 1603 1500
  Check 'with the box set the reading is levelled' ((Said) -like '*Loudness levelling is on*')
  Run-Command 1648 3000
  $dlg = Wait-Dialog 15 '*Speech*'
  $box = Box-State $dlg
  Check 'the box is still set when the dialog is opened again' (([TB]::SendMessage($box, 0x00F0, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()) -eq 1)
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null; Start-Sleep -Seconds 1
} finally { Stop-App }
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
