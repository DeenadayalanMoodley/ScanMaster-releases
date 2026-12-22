<#
.SYNOPSIS
    Next/Previous Voice with a slow engine program (Phonon, from a scratch copy of the models): many quick presses while
    reading, then Stop (F4). Stop must always win: no reading may start after it, and the reading must end promptly.
.DESCRIPTION
    Posted messages to the copy's own windows only. Needs the engine's files in a scratch speech folder: pass
    -Speech with a folder that holds phonon\ (the program and its models).
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [string]$AppExe = '', [string]$Dll = '', [string]$Speech = '', [string]$Catalog = '', [int]$Presses = 14)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
Start-Scratch -Dist $Dist -Name 'sm-voicestep-phonon'
if ($AppExe) { Copy-Item $AppExe "$script:dst\app\ScanMaster.exe" -Force }
if ($Dll) { Copy-Item $Dll "$script:dst\app\ScanMaster.Editor.QtHost.dll" -Force }
Copy-Item $Speech "$script:dst\speech" -Recurse
if ($Catalog) { Copy-Item $Catalog "$script:dst\addons-catalog" -Recurse }
$paras = 1..60 | ForEach-Object { "<p>Paragraph $_ is here so that the reading goes on for a good while, and the voice can be changed in the middle of it.</p>" }
$html = Join-Path $script:work 'voices.html'
Set-Content -Encoding utf8 $html ('<html><body>' + ($paras -join '') + '</body></html>')
Seed-Setting 'prefs.speech_engine' 'host:phonon'
Seed-Setting 'prefs.speech_live_preview' '0'
$p = Open-App $html
function Count([string]$pattern) { ([regex]::Matches((Said), $pattern)).Count }
try {
  Run-Command 1600 9000                                  # Read All
  Check 'reading with the engine program' ((Count 'Reading started: host:phonon') -ge 1) (Said)
  1..$Presses | ForEach-Object { Run-Command 1649 350 }
  $changed = Count 'Voice changed to '
  Write-Host "[info] $changed voice changes, $(Count 'carrying on from the current position') restarts, $(Count 'Reading started:') readings started"
  Run-Command 1603 0                                     # Stop (F4)
  $started = Count 'Reading started:'; $stopped = Count 'stopped after'
  Start-Sleep -Seconds 8
  Check 'nothing started reading after Stop' ((Count 'Reading started:') -eq $started)
  Check 'every reading that started has ended (promptly)' ((Count 'stopped after') -eq (Count 'Reading started:')) ("started " + (Count 'Reading started:') + ", ended " + (Count 'stopped after'))
  $left = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$script:dst*" }
  Run-Command 1649 3000                                  # a voice change after Stop must not start reading
  Check 'a voice change after Stop does not start reading' ((Count 'Reading started:') -eq $started)
} finally { Stop-App }
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
