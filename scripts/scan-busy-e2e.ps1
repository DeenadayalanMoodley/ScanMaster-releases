<#
.SYNOPSIS
    The Scan window waits for a busy network scanner, says so, stops at Cancel, and scans when it frees up.
.DESCRIPTION
    Runs an isolated copy (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no global keyboard or
    mouse input) against a fake network scanner on this computer (scripts\fake-escl-scanner.py, listed through the
    test hook SCANMASTER_TEST_ESCL_URL). One fake is busy for its first two requests, the other always.
    What cannot be checked here: that the first "busy" notice is spoken by a screen reader (the app hands it to its
    announce path; only the status line is read back), and a real scanner or a driver that hangs.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
$ID_SCAN_DOCUMENT = 1900
$DEVICE = 6002; $SCAN = 6012; $STATUS = 6013; $CANCEL = 6015
$py = 'C:\Users\blind\AppData\Local\Programs\Python\Python312\python.exe'

function Status([IntPtr]$dlg) { [TB]::Txt(([TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq $STATUS } | Select-Object -First 1)) }
function Wait-Status([IntPtr]$dlg, [string]$pattern, [int]$seconds) {
  for ($i = 0; $i -lt $seconds * 5; $i++) { if ((Status $dlg) -match $pattern) { return $true }; Start-Sleep -Milliseconds 200 }
  return $false
}
function Start-Fake([int]$port, [int]$busy, [string]$log) {
  Remove-Item $log -ErrorAction SilentlyContinue
  $p = Start-Process $py -ArgumentList @('-I', (Join-Path $PSScriptRoot 'fake-escl-scanner.py'), $port, $busy, "`"$log`"") -PassThru -WindowStyle Hidden
  for ($i = 0; $i -lt 50; $i++) { try { (New-Object Net.Sockets.TcpClient('127.0.0.1', $port)).Close(); return $p } catch { Start-Sleep -Milliseconds 100 } }
  throw 'the fake scanner did not start'
}
function Open-Scan([int]$port) {
  $env:SCANMASTER_TEST_ESCL_URL = "http://127.0.0.1:$port/eSCL"
  Open-App $null | Out-Null
  Run-Command $ID_SCAN_DOCUMENT 500
  $dlg = Wait-Dialog 20 'Scan*'
  if ($dlg -eq [IntPtr]::Zero) { throw 'no Scan window' }
  $dev = [TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq $DEVICE } | Select-Object -First 1
  $at = -1
  for ($i = 0; $i -lt 120 -and $at -lt 0; $i++) {
    Start-Sleep -Milliseconds 500
    $items = @(Combo-Items $dev)
    for ($k = 0; $k -lt $items.Count; $k++) { if ($items[$k] -like 'Fake test scanner*') { $at = $k } }
  }
  if ($at -lt 0) { throw 'the fake scanner is not in the list' }
  [TB]::SendMessage($dev, 0x014E, [IntPtr]$at, [IntPtr]::Zero) | Out-Null
  return $dlg
}

Start-Scratch -Dist $Dist -Name 'sm-scanbusy'
$log = Join-Path $script:work 'fake.log'
$servers = @()
try {
  # Busy twice, then free: the scan waits, says so, and gives the page.
  $servers += Start-Fake 18765 2 $log
  $dlg = Open-Scan 18765
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]$SCAN, [IntPtr]::Zero) | Out-Null
  Check 'a busy scanner is waited for and said so' (Wait-Status $dlg 'The scanner is busy\. Waiting' 15) (Status $dlg)
  Check 'and the scan then completes' (Wait-Status $dlg 'Scan complete' 30) (Status $dlg)
  $posts = @(Get-Content $log | Where-Object { $_ -like 'POST *' }).Count
  Check 'the job was asked for three times' ($posts -eq 3) "$posts"
  Stop-App

  # Always busy: Cancel ends the wait at once.
  Stop-Process -Id $servers[0].Id -Force
  $servers += Start-Fake 18766 -1 $log
  $dlg = Open-Scan 18766
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]$SCAN, [IntPtr]::Zero) | Out-Null
  Check 'the wait starts' (Wait-Status $dlg 'The scanner is busy\. Waiting' 15) (Status $dlg)
  $cancelled = Get-Date
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]$CANCEL, [IntPtr]::Zero) | Out-Null
  Check 'Cancel ends it' (Wait-Status $dlg '^Scan cancelled' 10) (Status $dlg)
  Check 'within a few seconds' (((Get-Date) - $cancelled).TotalSeconds -lt 5) (((Get-Date) - $cancelled).TotalSeconds)

  # Left alone it gives up after about 15 seconds and says how long it waited.
  Stop-App
  $dlg = Open-Scan 18766
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]$SCAN, [IntPtr]::Zero) | Out-Null
  $began = Get-Date
  Check 'a scanner that stays busy is given up on' (Wait-Status $dlg 'Scan failed: The scanner is busy\..*still busy after 15 seconds' 30) (Status $dlg)
  $waited = ((Get-Date) - $began).TotalSeconds
  Write-Host ('       gave up after {0:n1} s' -f $waited)
  Check 'after about 15 seconds' ($waited -gt 12 -and $waited -lt 25) $waited
}
finally {
  Remove-Item Env:SCANMASTER_TEST_ESCL_URL -ErrorAction SilentlyContinue
  Stop-App
  $servers | ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
}
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 }
Write-Host 'All busy-scanner checks passed.'
