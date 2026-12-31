<#
.SYNOPSIS
    Detect Speakers suggests accents and voices; Apply gives the styles voices; Speaker Voice Report lists them.
.DESCRIPTION
    An isolated copy (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no global input, nothing
    heard). Uses a local Ollama model for the AI, and a copy of the Phonon engine program (which has German and French
    voices) as the engine. Opens a short story with a German banker and a Lyon-born apprentice, runs Detect Speakers
    with accents, checks the review list says the accent and a voice of that language, applies, and checks the
    voices are in the active profile in the database (a voice set beforehand for one style is kept), and that the
    report (written to a file by SCANMASTER_TEST_VOICE_REPORT_PATH instead of a window) lists each style with its voice.
    -Speech: a folder with a working phonon\ (program, bin, model); -Catalog: the signed catalog files.
#>
param(
    [string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [string]$AppExe = '', [string]$Dll = '',
    [string]$Model = 'qwen3.5:latest',
    [Parameter(Mandatory)][string]$Speech, [Parameter(Mandatory)][string]$Catalog
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
$ID_TOOLS_DETECT_SPEAKERS = 1515; $ID_TOOLS_SPEAKER_VOICES = 1516
$ID_SCOPE = 7403; $ID_START = 7406; $ID_LIST = 7408; $ID_APPLY = 7414; $ID_STATUS = 7405
Start-Scratch -Dist $Dist -Name 'sm-accents-e2e'
if ($AppExe) { Copy-Item $AppExe "$script:dst\app\ScanMaster.exe" -Force }
if ($Dll) { Copy-Item $Dll "$script:dst\app\ScanMaster.Editor.QtHost.dll" -Force }
Copy-Item $Speech "$script:dst\speech" -Recurse
Remove-Item "$script:dst\speech\phonon\languages", "$script:dst\speech\phonon\language-packs" -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$script:dst\addons-catalog" | Out-Null
Copy-Item "$Catalog\catalog.json", "$Catalog\catalog.json.sig" "$script:dst\addons-catalog"
Seed-Setting 'prefs.speech_engine' 'host:phonon'
Seed-Setting 'prefs.ai_enabled' '1'
Seed-Setting 'prefs.ai_provider' 'ollama'
Seed-Setting 'prefs.ai_model_ollama' $Model
Seed-Setting 'prefs.ai_model' $Model
$report = Join-Path $script:dst 'report.txt'
$env:SCANMASTER_TEST_VOICE_REPORT_PATH = $report
$story = Join-Path $script:work 'bakery.txt'
Set-Content $story -Encoding UTF8 -Value @'
Anna ran the little bakery on the corner, and on Mondays the German banker Hans Meier came in for his bread.
"Good morning, Hans," said Anna. "The usual?"
"Ja, the usual, please," said Hans in his heavy German accent. "Und a little cake for my wife."
Pierre, the baker's apprentice, grinned from the back room. "Mon ami, the cake is for me!" he called, in the soft accent of his native Lyon.
"Be quiet, Pierre," said Anna. "Here you are, Hans."
Old Tom, who had lived on the corner all his life, only nodded. "Fine weather," he said.
'@
function Child([IntPtr]$dlg, [int]$id) { foreach ($k in [TB]::Kids($dlg)) { if ([TB]::GetDlgCtrlID($k) -eq $id) { return $k } }; return [IntPtr]::Zero }
function List-Items([IntPtr]$list) {
  $n = [int][TB]::SendMessage($list, 0x018B, [IntPtr]::Zero, [IntPtr]::Zero)   # LB_GETCOUNT
  for ($i = 0; $i -lt $n; $i++) { $sb = New-Object System.Text.StringBuilder 600; [TB]::SendSb($list, 0x0189, [IntPtr]$i, $sb) | Out-Null; $sb.ToString() }   # LB_GETTEXT
}
function Profile-Voices { $py = 'C:\Users\blind\AppData\Local\Programs\Python\Python312\python.exe'; $copy = Join-Path $script:dst 'db-copy.db'; Copy-Item "$script:dst\scan_master.db" $copy -Force; & $py -I -c "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); [print(r[0]+'='+r[1]) for r in c.execute('select element, voice_id from element_speech_styles where voice_id<>\'\'')]" $copy }
try {
  Open-App $story | Out-Null
  $py = 'C:\Users\blind\AppData\Local\Programs\Python\Python312\python.exe'
  Run-Command $ID_TOOLS_DETECT_SPEAKERS 1500
  $dlg = Wait-Dialog 20 'Detect Speakers*'
  Check 'the Detect Speakers window opened' ($dlg -ne [IntPtr]::Zero)
  [TB]::SendMessage((Child $dlg $ID_START), 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null   # BM_CLICK
  $list = [IntPtr]::Zero
  for ($i = 0; $i -lt 400; $i++) { $l = Child $dlg $ID_LIST; if ($l -ne [IntPtr]::Zero -and [TB]::IsWindowVisible($l)) { $list = $l; break }; Start-Sleep -Seconds 3 }
  Check 'the characters were listed' ($list -ne [IntPtr]::Zero) ([TB]::Txt((Child $dlg $ID_STATUS)))
  $items = @(if ($list -ne [IntPtr]::Zero) { List-Items $list })
  $items | ForEach-Object { Write-Host "  list: $_" }
  $hans = $items | Where-Object { $_ -like 'Hans*' } | Select-Object -First 1
  $anna = $items | Where-Object { $_ -like 'Anna*' } | Select-Object -First 1
  $pierre = $items | Where-Object { $_ -like 'Pierre*' } | Select-Object -First 1
  Check 'Hans is listed with a German accent and a voice' ($hans -match 'accent German, voice \S') $hans
  Check 'Pierre is listed with a French accent and a voice' ($pierre -match 'accent French, voice \S') $pierre
  Check 'Anna has no accent and no voice (the text gives none)' ($anna -and $anna -notmatch 'accent' -and $anna -notmatch 'voice') $anna
  [TB]::PostMessage((Child $dlg $ID_APPLY), 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null   # posted: the button opens a message box
  # The summary asks whether to show the report: Yes.
  $box = [IntPtr]::Zero
  for ($i = 0; $i -lt 60 -and $box -eq [IntPtr]::Zero; $i++) {
    foreach ($h in [TB]::Tops([uint32]$script:proc.Id)) { if ($h -ne $script:main -and [TB]::IsWindowVisible($h) -and [TB]::Cls($h) -eq '#32770') { $box = $h } }
    Start-Sleep -Milliseconds 500
  }
  $said = if ($box -ne [IntPtr]::Zero) { (([TB]::Kids($box) | Where-Object { [TB]::Cls($_) -eq 'Static' } | ForEach-Object { [TB]::Txt($_) }) -join ' ') } else { '' }
  Write-Host "  said: $said"
  Check 'the summary says voices were given and offers the report' ($said -match 'Gave voices' -and $said -match 'voice report') $said
  if ($box -ne [IntPtr]::Zero) { [TB]::PostMessage($box, 0x0111, [IntPtr]6, [IntPtr]::Zero) | Out-Null }   # IDYES
  Start-Sleep -Seconds 3
  $voices = @(Profile-Voices)
  $voices | ForEach-Object { Write-Host "  profile: $_" }
  Check 'two styles were given voices in the active profile' ($voices.Count -eq 2) ($voices -join '; ')
  Check 'the report was written when Yes was chosen' (Test-Path $report)
  $text = if (Test-Path $report) { Get-Content $report -Raw } else { '' }
  Write-Host $text
  Check 'the report names the German banker with his voice, language and accent' ($text -match 'Speaker \d: Hans Meier' -and $text -match 'Voice language: German' -and $text -match 'Suggested accent: German') $text
  Check 'the report names the apprentice with a French voice' ($text -match 'Speaker \d: Pierre' -and $text -match 'Voice language: French') $text
  Check 'the report lists the narrator' ($text -match 'Narrator') $text
  Check 'the report says where no voice is assigned' ($text -match "none assigned; the narrator's voice is used") $text
  # From the menu at any time: the same report again.
  Remove-Item $report -ErrorAction SilentlyContinue
  Run-Command $ID_TOOLS_SPEAKER_VOICES 1500
  Check 'the menu command gives the report too' (Test-Path $report)
} finally { Stop-App }
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
