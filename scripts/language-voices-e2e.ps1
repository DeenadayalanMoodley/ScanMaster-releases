<#
.SYNOPSIS
    Checks "Switch voice by paragraph language" in a hidden portable copy of the app: a document with a French and a
    German paragraph is read through SAPI 5 and the log must say the reading used voices of those languages; with the
    Speech Settings box cleared it must not; and the box itself must exist and keep its state.
.DESCRIPTION
    Posted messages to the copy's own windows only (no global keyboard or mouse input). The copy runs from a
    scratch folder with a portable.marker. Needs SAPI 5 voices for French and German installed (Windows has them as
    language packs); skips what it cannot check and says so.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [string]$AppExe = '', [string]$Dll = '')
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
Start-Scratch -Dist $Dist -Name 'sm-langvoice-e2e'
if ($AppExe) { Copy-Item $AppExe "$script:dst\app\ScanMaster.exe" -Force }
if ($Dll) { Copy-Item $Dll "$script:dst\app\ScanMaster.Editor.QtHost.dll" -Force }
Copy-Item "$Dist\ScanMaster.exe", "$Dist\ScanMaster.UpdateHelper.exe" $script:dst -ErrorAction SilentlyContinue
$html = Join-Path $script:work 'languages.html'
Set-Content -Encoding utf8 $html '<html><body><p>The weather is fine today.</p><p lang="fr">Il fait beau aujourd''hui.</p><p>Back in English.</p><p lang="de-DE">Das Wetter ist schoen.</p></body></html>'
Seed-Setting 'prefs.speech_engine' 'sapi5'
Seed-Setting 'prefs.speech_voice' ''
Seed-Setting 'prefs.speech_language_voices' '1'
Seed-Setting 'prefs.speech_live_preview' '0'
$p = Open-App $html
try {
  Check 'document opened' ((Editor-Text) -like '*Il fait beau*') (Editor-Text)
  Run-Command 1600 4000                                  # Speech > Read All
  Run-Command 1603 1500                                  # Speech > Stop
  $log = Said
  $m = [regex]::Match($log, 'sapi5: (\d+) paragraph language tag\(s\) in the text, read with ([^\r\n]+)')
  Check 'reading found the two language tags' ($m.Success -and $m.Groups[1].Value -eq '2') $log
  Check 'a voice for each of French and German was picked' ($m.Success -and $m.Groups[2].Value -like 'voice(s) *,*') $m.Value
  Write-Host ("[info] " + $m.Value)
  # Speech Settings has the box, on
  Run-Command 1648 3000
  $dlg = Wait-Dialog 15 '*Speech*'
  $box = [TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq 4249 } | Select-Object -First 1
  Check 'Speech Settings has the Switch voice by paragraph language box' ($null -ne $box -and [TB]::Txt($box) -like '*language*')
  if ($box) { Check 'the box is checked' (([TB]::SendMessage($box, 0x00F0, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()) -eq 1)
    [TB]::SendMessage($box, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null; Start-Sleep -Milliseconds 800   # BM_CLICK
    Check 'clicking it clears it' (([TB]::SendMessage($box, 0x00F0, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()) -eq 0) }
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null; Start-Sleep -Seconds 2
  $before = ([regex]::Matches((Said), 'paragraph language tag')).Count
  Run-Command 1600 4000; Run-Command 1603 1500
  $after = ([regex]::Matches((Said), 'paragraph language tag')).Count
  Check 'with the box cleared the reading does not switch voices' ($after -eq $before) "before $before after $after"
} finally { Stop-App }
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
