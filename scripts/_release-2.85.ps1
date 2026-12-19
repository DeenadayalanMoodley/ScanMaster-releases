$ErrorActionPreference = 'Stop'
$env:Path = 'C:\Users\blind\AppData\Local\Programs\Python\Python312;' + $env:Path
$v = '2.85.0'
Set-Location D:\Projects\ScanMaster
git add -A -- CHANGELOG.md help rust scripts/pictures-e2e.ps1 scripts/_release-2.85.ps1
git commit -q -m "2.85.0: picture purpose (Picture Properties), Check AI Description, ask before sending pictures online, Export as PDF

Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>"
$exe = 'dist\ScanMaster-rust\app\ScanMaster.exe'
if (-not [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe)).Contains($v)) { throw 'exe lacks version' }
if (-not (Test-Path 'dist\ScanMaster-rust\portable.marker')) { throw 'dist is not the portable build' }
if (Get-ChildItem dist\ScanMaster-rust -Recurse -File | Where-Object { $_.Name -match 'phonon|ptts' }) { throw 'Phonon files in the build' }
$z = "dist\ScanMaster-rust-$v.zip"; if (Test-Path $z) { Remove-Item $z }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::Open((Join-Path (Get-Location) $z), 'Create')
$root = (Resolve-Path 'dist\ScanMaster-rust').Path
Get-ChildItem $root -Recurse -File | Where-Object { $_.Name -notin 'scan_master.db', 'scanmaster.log', 'scanmaster.old' -and $_.Extension -ne '.log' } | ForEach-Object { [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $_.FullName, $_.FullName.Substring($root.Length + 1).Replace('\', '/'), 'Optimal') }
$zip.Dispose()
.\build-release-rust.ps1 *> "$env:TEMP\sm-285-build-installed.log"
& 'C:\Program Files\Inno Setup 7\ISCC.exe' /DDistDir=..\dist\ScanMaster-rust /DMyAppVersion=$v /DMyAppVersionInfo=2.85.0.0 installer\ScanMaster.iss 2>&1 | Select-Object -Last 2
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
$assets = @($setup, "$setup.sig", $z) + @(Get-ChildItem "dist\ScanMaster-rust-$v*.sig", "installer\Output\ScanMaster-rust-$v*.sig" -ErrorAction SilentlyContinue | ForEach-Object FullName)
$assets += @(Get-ChildItem installer\Output, dist -File | Where-Object { $_.Name -like "*$v*" -and $_.Name -notin ($assets | ForEach-Object { Split-Path $_ -Leaf }) } | ForEach-Object FullName)
'ASSETS:'; $assets
'BUILT AND CHECKED'
