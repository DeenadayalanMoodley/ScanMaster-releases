$ErrorActionPreference = 'Stop'
$env:Path = 'C:\Users\blind\AppData\Local\Programs\Python\Python312;' + $env:Path
$v = '2.84.0'
Set-Location D:\Projects\ScanMaster
$paths = @('CHANGELOG.md', 'help', 'rust/Cargo.toml', 'rust/Cargo.lock', 'rust/scanmaster-app/src/scanner.rs', 'rust/scanmaster-app/src/dialogs/scan.rs',
  'rust/scanmaster-app/src/dialogs/preferences.rs', 'rust/scanmaster-app/src/dialogs/scanner_diagnostics.rs', 'scripts/scanner-list-e2e.ps1', 'scripts/_release-2.84-a.ps1', 'scripts/_release-2.84-b.ps1')
git add -A -- $paths
git commit -q -m "2.84.0: scanner list asks every way at once, each scanner once, Windows scanning marked recommended; Also list TWAIN drivers; Interface column in Scanner Diagnostics

Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>"
$exe = 'dist\ScanMaster-rust\app\ScanMaster.exe'
if (-not [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe)).Contains($v)) { throw 'exe lacks version' }
$hits = Get-ChildItem dist\ScanMaster-rust -Recurse -File | Where-Object { $_.Name -match 'phonon|ptts' }
if ($hits) { throw "Phonon files in the build: $($hits.FullName)" }
$z = "dist\ScanMaster-rust-$v.zip"; if (Test-Path $z) { Remove-Item $z }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::Open((Join-Path (Get-Location) $z), 'Create')
$root = (Resolve-Path 'dist\ScanMaster-rust').Path
Get-ChildItem $root -Recurse -File | Where-Object { $_.FullName -notmatch '\\(scan_master\.db|scanmaster\.log|scanmaster\.old)$' -and $_.Extension -ne '.log' } | ForEach-Object { [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $_.FullName, $_.FullName.Substring($root.Length + 1).Replace('\', '/'), 'Optimal') }
$zip.Dispose()
.\build-release-rust.ps1 2>&1 | Out-Null
& 'C:\Program Files\Inno Setup 7\ISCC.exe' /DDistDir=..\dist\ScanMaster-rust /DMyAppVersion=$v /DMyAppVersionInfo=2.84.0.0 installer\ScanMaster.iss 2>&1 | Select-Object -Last 2
.\scripts\sign-release.ps1 -Version $v
foreach ($f in $z, "installer\Output\ScanMasterSetup-$v.exe") { & "$env:ProgramFiles\Windows Defender\MpCmdRun.exe" -Scan -ScanType 3 -File (Resolve-Path $f).Path 2>&1 | Select-Object -Last 1 }
Get-FileHash $z | Select-Object -ExpandProperty Hash
'PART B DONE: built and signed, not yet published'
