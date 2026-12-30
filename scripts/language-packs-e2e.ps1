<#
.SYNOPSIS
    Optional Phonon language packs in the Plugin Manager, with the real downloads: install two (Italian, Swedish),
    check the file and its hash, start the engine program (Speech Settings lists its voices) so it unpacks them, then
    uninstall one and check that the pack and what was made from it are gone and the other stays.
.DESCRIPTION
    A scratch portable copy, driven by posted messages and the dialogs' own controls (no global keys or mouse).
    -Catalog is a folder with catalog.json and catalog.json.sig made by `scripts\publish-catalog.ps1 -OutDir <folder>`
    (signed with the release key, so the program accepts it). -Speech is a folder with a working phonon\ (program,
    bin and model; no language packs). Downloads about 200 MB from the phonon-host release.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [string]$AppExe = '', [string]$Dll = '', [string]$HostExe = '', [Parameter(Mandatory)][string]$Speech, [Parameter(Mandatory)][string]$Catalog, [string[]]$Codes = @('it', 'sv'))
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
Start-Scratch -Dist $Dist -Name 'sm-packs-e2e'
if ($AppExe) { Copy-Item $AppExe "$script:dst\app\ScanMaster.exe" -Force }
if ($Dll) { Copy-Item $Dll "$script:dst\app\ScanMaster.Editor.QtHost.dll" -Force }
Copy-Item $Speech "$script:dst\speech" -Recurse
if ($HostExe) { Copy-Item $HostExe "$script:dst\speech\phonon\phonon-host.exe" -Force }
Remove-Item "$script:dst\speech\phonon\languages", "$script:dst\speech\phonon\language-packs" -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$script:dst\addons-catalog" | Out-Null
Copy-Item "$Catalog\catalog.json", "$Catalog\catalog.json.sig" "$script:dst\addons-catalog"
Seed-Setting 'prefs.speech_engine' 'host:phonon'
# Packs downloaded in NVDA (in %LOCALAPPDATA%\Phonon) would be copied by the engine program: give the copy an empty one,
# so what is unpacked can only come from what was installed through the Plugin Manager.
$realLocal = $env:LOCALAPPDATA
New-Item -ItemType Directory "$script:dst\localappdata" | Out-Null
$env:LOCALAPPDATA = "$script:dst\localappdata"
$p = Open-App
$env:LOCALAPPDATA = $realLocal
$phonon = "$script:dst\speech\phonon"
$names = @{ it = 'Italian'; sv = 'Swedish'; fi = 'Finnish'; nl = 'Dutch' }
$pins = @{ it = '71f14e2eef76833c97525aa16ccf06afe7dd541e507aeb126d42768bbcd79336'; sv = 'e8b6f8cc672672e957573a95bffe0a0cacf673aa83dbe083c8ed5da28fdf3cd7'; fi = '4e3c27dc9849b5849af4609ab0e31bc3b389d064cfac6c34b45c866ccef754d2'; nl = 'bf954884f1149aa8a9834a888be7834e9a4a5f066b350fcedf7cf920abb46fe7' }

function Child-Id([IntPtr]$dlg, [int]$id) { foreach ($k in [TB]::Kids($dlg)) { if ([TB]::GetDlgCtrlID($k) -eq $id) { return $k } }; return [IntPtr]::Zero }
function Select-Entry([IntPtr]$dlg, [string]$prefix) {
  $list = Child-Id $dlg 4101
  $at = [int][TB]::SendText($list, 0x018F, [IntPtr](-1), $prefix)   # LB_FINDSTRING
  if ($at -lt 0) { return $false }
  [TB]::SendMessage($list, 0x0186, [IntPtr]$at, [IntPtr]::Zero) | Out-Null   # LB_SETCURSEL
  [TB]::SendMessage($dlg, 0x0111, [IntPtr](1 * 65536 + 4101), $list) | Out-Null   # LBN_SELCHANGE
  Start-Sleep -Milliseconds 400
  return $true
}
function Entry-Text([IntPtr]$dlg, [int]$id) { [TB]::Txt((Child-Id $dlg $id)) }
function Click([IntPtr]$dlg, [int]$id) { [TB]::SendMessage((Child-Id $dlg $id), 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null }
# The Plugin Manager says how an install or removal went in a message box; this answers it and returns its text.
function Answer-Box([int]$seconds) {
  for ($i = 0; $i -lt $seconds * 2; $i++) {
    foreach ($h in [TB]::Tops([uint32]$script:proc.Id)) {
      if ($h -ne $script:main -and [TB]::IsWindowVisible($h) -and [TB]::Cls($h) -eq '#32770' -and [TB]::Txt($h) -like 'Plugin Manager*') {
        $text = (([TB]::Kids($h) | Where-Object { [TB]::Cls($_) -eq 'Static' } | ForEach-Object { [TB]::Txt($_) }) -join ' ')
        [TB]::PostMessage($h, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null
        Start-Sleep -Milliseconds 400
        return $text
      }
    }
    Start-Sleep -Milliseconds 500
  }
  return ''
}
function Restart-App {   # what the user does: close ScanMaster and start it again
  Stop-App
  $env:LOCALAPPDATA = "$script:dst\localappdata"
  $null = Open-App
  $env:LOCALAPPDATA = $realLocal
}
function Wait-Until([scriptblock]$test, [int]$seconds) { for ($i = 0; $i -lt $seconds; $i++) { if (& $test) { return $true }; Start-Sleep -Seconds 1 }; return $false }
function Start-Engine {   # Speech Settings starts the engine program and lists its voices
  Run-Command 1648 3000
  $ss = Wait-Dialog 30 'Speech*'
  Start-Sleep -Seconds 20
  if ($ss -ne [IntPtr]::Zero) { [TB]::PostMessage($ss, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null; Start-Sleep -Seconds 1 }
}
try {
  Run-Command 1511 1500
  $pm = Wait-Dialog 20 'Plugin Manager*'
  if ($pm -eq [IntPtr]::Zero) { throw 'no Plugin Manager' }
  foreach ($code in $Codes) {
    $label = "Phonon language pack: $($names[$code])"
    Check "the list offers '$label'" (Select-Entry $pm $label)
    $detail = Entry-Text $pm 4102
    Check "${code}: the size is shown and it needs Phonon" ($detail -match 'Size: 10\d\.\d MB' -and $detail -match 'Needs: Phonon') $detail
    Click $pm 4103     # Install
    $say = Answer-Box 400
    Check "${code}: the install was reported" ($say -match 'installed successfully') $say
    $zip = "$phonon\language-packs\phonon-$code.zip"
    Check "${code}: the pack file is there with the published hash" (Wait-Until { (Test-Path $zip) -and ((Get-FileHash $zip -Algorithm SHA256).Hash.ToLower() -eq $pins[$code]) } 30)
    Select-Entry $pm $label | Out-Null
    Check "${code}: the list now says Installed" ((Entry-Text $pm 4103) -like '*Uninstall*')
  }
  # The engine program unpacks the packs when it next starts.
  Restart-App
  Start-Engine
  foreach ($code in $Codes) {
    Check "${code}: the engine program unpacked the pack" (Wait-Until { (Test-Path "$phonon\languages\$code\model.safetensors") -and (Test-Path "$phonon\languages\$code\.pack-sha256") } 60)
    Check "${code}: it is the published pack" ((Get-Content "$phonon\languages\$code\.pack-sha256" -Raw).Trim() -eq $pins[$code])
  }
  # Remove the first: the Plugin Manager takes its file away; the engine program drops what it made from it when it next starts.
  $first = $Codes[0]; $second = $Codes[1]
  Run-Command 1511 1500
  $pm = Wait-Dialog 20 'Plugin Manager*'
  Select-Entry $pm "Phonon language pack: $($names[$first])" | Out-Null
  Check 'the button says Uninstall' ((Entry-Text $pm 4103) -like '*Uninstall*')
  Click $pm 4103
  $null = Answer-Box 5   # removal may or may not show a message
  Check "${first}: the pack file is removed" (Wait-Until { -not (Test-Path "$phonon\language-packs\phonon-$first.zip") } 20)
  Restart-App
  Start-Engine
  Check "${first}: the unpacked pack is removed" (Wait-Until { -not (Test-Path "$phonon\languages\$first") } 40)
  Check "${second}: its pack and unpacked files stay" ((Test-Path "$phonon\language-packs\phonon-$second.zip") -and (Test-Path "$phonon\languages\$second\model.safetensors"))
  Check 'the engine program and its model stay' ((Test-Path "$phonon\phonon-host.exe") -and (Test-Path "$phonon\model\model.safetensors"))
  Run-Command 1511 1500
  $pm = Wait-Dialog 20 'Plugin Manager*'
  Select-Entry $pm "Phonon language pack: $($names[$first])" | Out-Null
  Check "${first}: the list offers it again (Install)" ((Entry-Text $pm 4103) -like '*Install*' -and (Entry-Text $pm 4103) -notlike '*Uninstall*')
} finally { Stop-App }
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
