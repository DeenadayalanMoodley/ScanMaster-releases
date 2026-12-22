<#
.SYNOPSIS
    Checks Speech > Next Voice / Previous Voice in a hidden portable copy of the app: the commands step through the
    SAPI 5 voices, and while a document is read they do NOT stop the reading: it carries on from its position in the new
    voice (the log says so), a run of quick presses ends on the last voice with one restart, and with the reading
    paused the new voice plays on.
.DESCRIPTION
    Posted messages to the copy's own windows only (no global keyboard or mouse input), from a scratch folder with a
    portable.marker.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [string]$AppExe = '', [string]$Dll = '')
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
Start-Scratch -Dist $Dist -Name 'sm-voicestep-e2e'
if ($AppExe) { Copy-Item $AppExe "$script:dst\app\ScanMaster.exe" -Force }
if ($Dll) { Copy-Item $Dll "$script:dst\app\ScanMaster.Editor.QtHost.dll" -Force }
$paras = 1..30 | ForEach-Object { "<p>Paragraph $_ is here so that the reading goes on for a good while, and the voice can be changed in the middle of it.</p>" }
$html = Join-Path $script:work 'voices.html'
Set-Content -Encoding utf8 $html ('<html><body>' + ($paras -join '') + '</body></html>')
Seed-Setting 'prefs.speech_engine' 'sapi5'
Seed-Setting 'prefs.speech_live_preview' '0'
Seed-Setting 'prefs.speech_voice' 'HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech\Voices\Tokens\TTS_MS_EN-US_ZIRA_11.0'
$p = Open-App $html
function Count([string]$pattern) { ([regex]::Matches((Said), $pattern)).Count }
try {
  # Nothing read: the voice is stepped, remembered and said, and a Previous goes back.
  Run-Command 1649 800
  Check 'Next Voice changes the voice when nothing is read' ((Count 'Voice changed to ') -eq 1) (Said)
  Run-Command 1650 800
  Check 'Previous Voice changes it again' ((Count 'Voice changed to ') -eq 2)
  Check 'with nothing read there is no restart' ((Count 'carrying on from the current position') -eq 0)
  $m = [regex]::Matches((Said), 'Voice changed to [^\r\n]*, (\d+) of (\d+)\)')
  $total = [int]$m[0].Groups[2].Value; $gap = ([int]$m[1].Groups[1].Value - [int]$m[0].Groups[1].Value + $total) % $total
  Check 'Previous went back one voice (here: from the first round to the last)' ($m.Count -eq 2 -and $gap -eq $total - 1)
  Write-Host ("[info] " + $m[0].Value)

  # While reading: the voice changes and the reading carries on, with no stop.
  Run-Command 1600 7000                                  # Read All (a local voice, so it is well on its way)
  $started = Count 'Reading started:'
  Run-Command 1649 2500
  Check 'a voice change while reading restarts the reading in place' ((Count 'carrying on from the current position') -eq 1) (Said)
  Check 'the reading started again in the new voice' ((Count 'Reading started:') -eq $started + 1)
  $at = [regex]::Matches((Said), 'Read from Cursor: from offset (\d+)') | Select-Object -Last 1
  Check 'it carried on from where it was, not from the start' ($at -and [int]$at.Groups[1].Value -gt 100) ($at.Value)
  Check 'the reading was not stopped' ((Count 'Speech > Stop') -eq 0)
  # A run of quick presses: one restart, in the last voice.
  $restarts = Count 'carrying on from the current position'
  1..4 | ForEach-Object { Run-Command 1649 30 }
  Start-Sleep -Milliseconds 2500
  Check 'four quick presses give one restart' ((Count 'carrying on from the current position') -eq $restarts + 1)
  $voices = [regex]::Matches((Said), 'Voice changed to [^\r\n]*, (\d+) of (\d+)\)')
  $n = [int]$voices[0].Groups[2].Value
  $last4 = $voices | Select-Object -Last 4 | ForEach-Object { [int]$_.Groups[1].Value }
  Check 'the four presses went four voices on' ($last4.Count -eq 4 -and (($last4[3] - $last4[0] + $n) % $n) -eq 3)
  # Paused: the new voice takes over and plays.
  Run-Command 1600 1500                                  # Play / Pause: pause
  $before = Count 'carrying on from the current position'
  Run-Command 1650 2500
  Check 'with the reading paused the voice change carries the reading on' ((Count 'carrying on from the current position') -eq $before + 1)
  Run-Command 1603 1500                                  # Stop
} finally { Stop-App }
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
