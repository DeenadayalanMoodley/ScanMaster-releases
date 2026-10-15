# Signs a release's files so ScanMaster's updater will install them: writes
# <file>.sig beside the portable zip and the setup program. Upload the .sig files
# with the release (same names plus ".sig").
#
#   .\scripts\sign-release.ps1 -Version 2.22.9
#
# The private key is outside the repository (default below). Without it an update
# cannot be signed and an installed ScanMaster 2.22.9 or later will refuse it.
param(
    [Parameter(Mandatory)][string]$Version,
    [string]$KeyFile = "$env:USERPROFILE\.scanmaster-release\update-signing.key"
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$zip = Join-Path $repo "dist\ScanMaster-rust-$Version.zip"
$exe = Join-Path $repo "installer\Output\ScanMasterSetup-$Version.exe"
foreach ($f in @($zip, $exe, $KeyFile)) { if (-not (Test-Path $f)) { throw "Missing: $f" } }
Push-Location (Join-Path $repo 'rust')
try {
    cargo run -q -p scanmaster-core --offline --example sign_update -- sign $KeyFile $Version $zip $exe
    if ($LASTEXITCODE -ne 0) { throw 'signing failed' }
} finally { Pop-Location }
Get-Item "$zip.sig", "$exe.sig" | Select-Object Name, Length
