<#
.SYNOPSIS
    Cancel works while Windows' scanner driver is slow, and a scanner that is switched off is called offline.
.DESCRIPTION
    Uses a real Windows (WIA) scanner of this computer that is OFF or off the network: Windows takes about half a
    minute to find that out, which is a real slow driver call. Runs an isolated copy (scripts\app-e2e-lib.ps1: posted
    messages to the copy's own windows, no global keyboard or mouse input). Skips itself when there is no Windows
    scanner, and says so when the scanner answers (then it is not a slow call and nothing is checked).
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
$ID_SCAN_DOCUMENT = 1900
$DEVICE = 6002; $SCAN = 6012; $STATUS = 6013; $CANCEL = 6015

function Status([IntPtr]$dlg) { [TB]::Txt(([TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq $STATUS } | Select-Object -First 1)) }
function Wait-Status([IntPtr]$dlg, [string]$pattern, [int]$seconds) {
  for ($i = 0; $i -lt $seconds * 5; $i++) { if ((Status $dlg) -match $pattern) { return $true }; Start-Sleep -Milliseconds 200 }
  return $false
}
function Open-Scan {
  Open-App $null | Out-Null
  Run-Command $ID_SCAN_DOCUMENT 500
  $dlg = Wait-Dialog 20 'Scan*'
  if ($dlg -eq [IntPtr]::Zero) { throw 'no Scan window' }
  $dev = [TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq $DEVICE } | Select-Object -First 1
  $at = -1
  for ($i = 0; $i -lt 120 -and $at -lt 0; $i++) {
    Start-Sleep -Milliseconds 500
    $items = @(Combo-Items $dev)
    for ($k = 0; $k -lt $items.Count; $k++) { if ($items[$k] -match 'Windows scanning') { $at = $k; Write-Host "       scanner: $($items[$k])" } }
  }
  if ($at -lt 0) { return $null }
  [TB]::SendMessage($dev, 0x014E, [IntPtr]$at, [IntPtr]::Zero) | Out-Null
  return $dlg
}

Start-Scratch -Dist $Dist -Name 'sm-scanoffline'
try {
  $dlg = Open-Scan
  if (-not $dlg) { Write-Host 'No Windows scanner on this computer: nothing to check.'; return }
  # Cancel 4 seconds into the slow call.
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]$SCAN, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Seconds 4
  if ((Status $dlg) -match 'Scan failed|Scan complete') { Write-Host "       the scanner answered at once ($(Status $dlg)): this computer's scanner is on, nothing to check."; return }
  $cancelled = Get-Date
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]$CANCEL, [IntPtr]::Zero) | Out-Null
  Check 'Cancel ends a slow Windows scanner call' (Wait-Status $dlg '^Scan cancelled' 10) (Status $dlg)
  $took = ((Get-Date) - $cancelled).TotalSeconds
  Write-Host ('       cancelled in {0:n1} s' -f $took)
  Check 'within a few seconds' ($took -lt 5) $took

  # The abandoned call is still waiting on the scanner; a new scan finds the scanner busy or offline, in words.
  Start-Sleep -Seconds 1
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]$SCAN, [IntPtr]::Zero) | Out-Null
  $began = Get-Date
  Check 'a second scan ends in words about the scanner' (Wait-Status $dlg '^Scan failed: The scanner (is offline|is busy)' 150) (Status $dlg)
  Write-Host ("       after {0:n0} s: {1}" -f ((Get-Date) - $began).TotalSeconds, (Status $dlg))
}
finally { Stop-App }
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 }
Write-Host 'All offline-scanner checks passed.'
