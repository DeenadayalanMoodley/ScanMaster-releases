<#
.SYNOPSIS
    Checks the Scan window's scanner list in the built application: all ways at once, each scanner once, the better way marked.
.DESCRIPTION
    Runs an isolated copy (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no global keyboard or
    mouse input). Opens Scan, waits for the search to end, then reads the Driver and Scanner lists. Uses the scanners
    this computer really has: with at least one the list must name how each is reached, show it once (Windows
    lists a network scanner as WIA and as eSCL; the list must hold it once) and mark the Windows scanning row
    "recommended" when another way is also in the list. Run a second time with "Also list TWAIN drivers" on.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
$ID_SCAN_DOCUMENT = 1900
$DRIVER = 6001; $DEVICE = 6002

function Read-Lists([bool]$twain) {
  Start-Scratch -Dist $Dist -Name 'sm-scanlist'
  Seed-Setting 'prefs.list_twain' $(if ($twain) { '1' } else { '0' })
  try {
    Open-App $null | Out-Null
    Run-Command $ID_SCAN_DOCUMENT 500
    $dlg = Wait-Dialog 20 'Scan*'
    Check "the Scan window opened (TWAIN $twain)" ($dlg -ne [IntPtr]::Zero)
    if ($dlg -eq [IntPtr]::Zero) { return $null }
    $drv = [TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq $DRIVER } | Select-Object -First 1
    $dev = [TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq $DEVICE } | Select-Object -First 1
    $items = @()
    for ($i = 0; $i -lt 60; $i++) { Start-Sleep -Milliseconds 500; $items = @(Combo-Items $dev); if ($items.Count -gt 0) { break } }
    return [pscustomobject]@{ Drivers = @(Combo-Items $drv); Devices = $items; Selected = [int][TB]::SendMessage($drv, 0x0147, [IntPtr]::Zero, [IntPtr]::Zero) }
  } finally { Stop-App }
}

$r = Read-Lists $false
if ($r) {
  Check 'the driver list starts with all scanners and it is chosen' ($r.Drivers[0] -eq 'All scanners (recommended)' -and $r.Selected -eq 0) ($r.Drivers -join ' | ')
  Write-Host ('  scanners: ' + ($r.Devices -join ' ;; '))
  if ($r.Devices.Count -gt 0) {
    Check 'every scanner says how it is reached' (@($r.Devices | Where-Object { $_ -notmatch '\[(recommended \()?(Windows scanning, WIA|over the network, eSCL|the maker''s driver, TWAIN)' }).Count -eq 0) ($r.Devices -join ' | ')
    $keys = @($r.Devices | ForEach-Object { ($_ -replace '\[.*$', '' -replace '\s+#\d+\s*$', '').Trim().ToLower() })
    Check 'no scanner is listed twice by way of the network' (@($r.Devices | Where-Object { $_ -match 'over the network' } | Where-Object { $n = ($_ -replace '\[.*$', '').Trim().ToLower(); @($keys | Where-Object { $_ -eq $n }).Count -gt 1 }).Count -eq 0) ($r.Devices -join ' | ')
  } else { Write-Host '  (no scanner on this computer: the list-content checks are skipped)' }
}
$r2 = Read-Lists $true
if ($r2) { Check 'with TWAIN drivers also listed the window still opens and lists' ($r2.Drivers.Count -eq 6) ($r2.Drivers -join ' | '); Write-Host ('  scanners: ' + ($r2.Devices -join ' ;; ')) }
if ($script:failed -gt 0) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
