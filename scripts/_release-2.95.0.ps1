$ErrorActionPreference = 'Stop'
$env:Path = 'C:\Users\blind\AppData\Local\Programs\Python\Python312;' + $env:Path
$v = '2.95.0'
Set-Location D:\Projects\ScanMaster
python scripts\build-help.py
python scripts\build-help.py --check; if ($LASTEXITCODE) { throw 'help check failed' }
# The editor library is rebuilt first (it must come out the same as the one already staged): the staged one is compared with this one.
& native\qt_host\build.ps1
if ($LASTEXITCODE) { throw 'the editor library did not build' }
foreach ($t in 'word_move_test', 'eq_nav_test') {
  $dir = Join-Path $env:TEMP "sm-2950-$t"; if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
  Copy-Item dist\ScanMaster-rust\app $dir -Recurse
  Copy-Item native\qt_host\build\ScanMaster.Editor.QtHost.dll, "native\qt_host\build\$t.exe" $dir -Force
  # The tests send their keys straight to the editor widget (no real keyboard), but a heavily loaded machine can make the long
  # many-paragraph walks stop early (seen only with several copies running at once), so a run that fails is repeated.
  foreach ($try in 1..3) {
    $out = & "$dir\$t.exe" 2>&1 | Out-String
    if ($out -match '\b0 failed') { break }
    "$t attempt $try did not pass"
  }
  if ($out -notmatch '\b0 failed') { throw "$t failed three times: $out" }
}
foreach ($py in 'test_describe.py', 'test_flow.py', 'test_manifest.py') { python -I "nvda-addon\tests\$py"; if ($LASTEXITCODE) { throw "$py failed" } }
$built = 'native\qt_host\build\ScanMaster.Editor.QtHost.dll'
Push-Location rust
cargo test -q --no-fail-fast *> "$env:TEMP\sm-2950-test.log"; $code = $LASTEXITCODE
Pop-Location
Select-String -Path "$env:TEMP\sm-2950-test.log" -Pattern '^test result|panicked|^error' | ForEach-Object Line
if ($code) { throw 'tests failed' }
.\build-release-rust.ps1 -Portable *> "$env:TEMP\sm-2950-build.log"
$exe = 'dist\ScanMaster-rust\app\ScanMaster.exe'
if (-not [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe)).Contains($v)) { throw 'exe lacks version' }
if (-not (Test-Path 'dist\ScanMaster-rust\portable.marker')) { throw 'dist is not the portable build' }
if (Get-ChildItem dist\ScanMaster-rust -Recurse -File | Where-Object { $_.Name -match 'phonon|ptts' }) { throw 'Phonon files in the build' }
$staged = 'dist\ScanMaster-rust\app\ScanMaster.Editor.QtHost.dll'
if ((Get-FileHash $staged).Hash -ne (Get-FileHash $built).Hash) { throw 'the staged editor library is not the freshly built one' }
$scan = & "$env:ProgramFiles\Windows Defender\MpCmdRun.exe" -Scan -ScanType 3 -File (Resolve-Path $staged).Path -DisableRemediation 2>&1 | Out-String
if ($scan -notmatch 'found no threats') { throw "Defender on the editor library: $scan" }
git add -A -- CHANGELOG.md help/contents.html help/formatting.html help/keyboard_manager.html help/keyboard_shortcuts.html help/system_requirements.html rust/Cargo.toml rust/Cargo.lock rust/scanmaster-app/src rust/scanmaster-core/src scripts/_release-2.95.0.ps1
if (git status --porcelain --untracked-files=no -- CHANGELOG.md rust scripts help) { git commit -q -m "2.95.0: View Equation as Web Content (Alt+Shift+V): the equation as MathML in a web page for JAWS, NVDA and Narrator, one window at a time

Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>" }
$z = "dist\ScanMaster-rust-$v.zip"; if (Test-Path $z) { Remove-Item $z }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::Open((Join-Path (Get-Location) $z), 'Create')
$root = (Resolve-Path 'dist\ScanMaster-rust').Path
Get-ChildItem $root -Recurse -File | Where-Object { $_.Name -notin 'scan_master.db', 'scanmaster.log', 'scanmaster.old' -and $_.Extension -ne '.log' } | ForEach-Object { [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $_.FullName, $_.FullName.Substring($root.Length + 1).Replace('\', '/'), 'Optimal') }
$zip.Dispose()
.\build-release-rust.ps1 *> "$env:TEMP\sm-2950-build-installed.log"
& 'C:\Program Files\Inno Setup 7\ISCC.exe' /DDistDir=..\dist\ScanMaster-rust /DMyAppVersion=$v /DMyAppVersionInfo=2.95.0.0 installer\ScanMaster.iss 2>&1 | Select-Object -Last 2
.\scripts\sign-release.ps1 -Version $v
$setup = "installer\Output\ScanMasterSetup-$v.exe"
foreach ($f in $z, $setup) {
  $scan = & "$env:ProgramFiles\Windows Defender\MpCmdRun.exe" -Scan -ScanType 3 -File (Resolve-Path $f).Path 2>&1 | Out-String
  if ($scan -notmatch 'found no threats') { throw "Defender on $f : $scan" }
}
$check = [IO.Compression.ZipFile]::OpenRead((Resolve-Path $z).Path)
$has = @($check.Entries | Where-Object { $_.FullName -eq 'app/ScanMaster.Editor.QtHost.dll' }).Count
$check.Dispose()
if ($has -ne 1) { throw 'the zip lacks the editor DLL' }
$check = [IO.Compression.ZipFile]::OpenRead((Resolve-Path $z).Path)
$hasAddon = @($check.Entries | Where-Object { $_.FullName -eq 'addons/ScanMaster-equations.nvda-addon' }).Count
$check.Dispose()
if ($hasAddon -ne 1) { throw 'the zip lacks the NVDA add-on' }
$notes = [regex]::Match((Get-Content CHANGELOG.md -Raw), '(?s)## \[2\.95\.0\].*?(?=\r?\n---)').Value
Set-Content "$env:TEMP\sm-2950-notes.md" $notes -Encoding utf8
git tag v$v
git push -q origin rust
git push -q origin v$v
gh release create v$v --repo DeenadayalanMoodley/ScanMaster-releases --title "ScanMaster $v" --notes-file "$env:TEMP\sm-2950-notes.md" $setup "$setup.sig" $z "$z.sig"
if ($LASTEXITCODE) { throw 'release create failed' }
python scripts\publish-changelog.py
gh release view v$v --repo DeenadayalanMoodley/ScanMaster-releases --json isDraft,assets --jq '.isDraft, (.assets[] | "\(.name) \(.size) \(.state) \(.digest)")'
Get-FileHash $setup, $z | ForEach-Object { $_.Hash.ToLower() }
'RELEASED'
