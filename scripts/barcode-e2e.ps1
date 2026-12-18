<#
.SYNOPSIS
    Checks barcode and QR reading, Scan > Page Information and the global scan key in the built application.
.DESCRIPTION
    Runs an isolated copy (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no global keyboard
    or mouse input). Opens a picture holding a QR code (made by the ignored core test write_sample_qr_page, or
    scripts\_sample\qr.png), checks the Page Information notes through the SCANMASTER_TEST_PAGE_INFO_PATH hook, and
    posts WM_HOTKEY to the copy's own main window (no real global key is sent) to check the scan key reaches
    the quick scan and says so when no scanner is found.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
$ID_PAGE_INFO = 1914
Start-Scratch -Dist $Dist -Name 'sm-barcode'
$png = Join-Path $PSScriptRoot '_sample\qr.png'
$info = Join-Path $script:work 'pageinfo.txt'
$env:SCANMASTER_TEST_PAGE_INFO_PATH = $info
try {
  $p = Open-App $png
  $dlg = Wait-Dialog 20 '*'
  Check 'the picture import window opened' ($dlg -ne [IntPtr]::Zero)
  if ($dlg -ne [IntPtr]::Zero) { [TB]::PostMessage($dlg, 0x0111, [IntPtr]6712, [IntPtr]::Zero) | Out-Null }
  for ($i = 0; $i -lt 60; $i++) { Start-Sleep -Milliseconds 500; if ((Said) -match 'looked at a \d+ byte picture') { break } }
  Check 'the page was looked at for codes' ((Said) -match 'Barcodes.*1 code\(s\)') ((Said) -split "`n" | Select-String 'Barcodes' | Select-Object -First 3)
  Run-Command $ID_PAGE_INFO 1500
  $text = if (Test-Path $info) { Get-Content $info -Raw } else { '' }
  Check 'Page Information lists the QR code as a web address' ($text -match 'QR code 1 of 1: Web address, not opened: example.com') $text
  Check 'the note holds the contents' ($text -match 'Contents: https://example.com/scanmaster-e2e') $text
  # The scan key: WM_HOTKEY posted to our own window.
  [TB]::PostMessage($script:main, 0x0312, [IntPtr]0x5343, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Seconds 6
  Check 'the scan key reached the quick scan' ((Said) -match 'scan key pressed')
} finally {
  Stop-App
  Remove-Item Env:\SCANMASTER_TEST_PAGE_INFO_PATH -ErrorAction SilentlyContinue
}
if ($script:failed -gt 0) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
