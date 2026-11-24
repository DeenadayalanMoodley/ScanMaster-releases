# Publishes the add-on catalog (catalog\catalog.json) so the Plugin Manager of every installed
# ScanMaster offers its entries, with no new release of the program.
#
#   .\scripts\publish-catalog.ps1                 sign and upload catalog\catalog.json
#   .\scripts\publish-catalog.ps1 -OutDir C:\x    sign and write the two files there only (to try them
#                                                 with SCANMASTER_CATALOG_URL=http://localhost:8099/catalog.json)
#
# How to add something: upload its files to a release (for example "piper-assets-v2" in the releases
# repository), then add an entry to catalog\catalog.json. `sign_update file-entry <file> <url>` prints
# a file's JSON with its SHA-256; `sign_update export-builtin out.json` shows the entries the program
# already has, as examples. The "version" is set here (it only has to go up with every publication).
param(
    [string]$KeyFile = "$env:USERPROFILE\.scanmaster-release\update-signing.key",
    [string]$Repo = "DeenadayalanMoodley/ScanMaster-releases",
    [string]$OutDir,
    [string]$CatalogFile
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$source = if ($CatalogFile) { $CatalogFile } else { Join-Path $root 'catalog\catalog.json' }
if (-not (Test-Path $KeyFile)) { throw "Missing signing key: $KeyFile" }

# The version only has to go up: the time does that without anything to keep track of.
$json = Get-Content $source -Raw | ConvertFrom-Json
$json.version = [int64][DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
$stage = if ($OutDir) { New-Item -ItemType Directory -Force $OutDir } else { New-Item -ItemType Directory -Force (Join-Path $env:TEMP "sm-catalog-$PID") }
$file = Join-Path $stage 'catalog.json'
[IO.File]::WriteAllText($file, ($json | ConvertTo-Json -Depth 20), (New-Object Text.UTF8Encoding($false)))

Push-Location (Join-Path $root 'rust')
try {
    cargo run -q -p scanmaster-core --offline --example sign_update -- sign-catalog $KeyFile $file
    if ($LASTEXITCODE -ne 0) { throw 'signing failed' }
    # Refuses anything the program itself would refuse (bad hash, http address, path outside the folder).
    cargo run -q -p scanmaster-core --offline --example sign_update -- verify-catalog $file
    if ($LASTEXITCODE -ne 0) { throw 'the catalog is not sound' }
} finally { Pop-Location }

if ($OutDir) { Write-Host "Written to $stage"; return }

# The catalog lives on a release of its own, whose files are replaced each time.
gh release view catalog --repo $Repo *> $null
if ($LASTEXITCODE -ne 0) {
    gh release create catalog --repo $Repo --title "Add-on catalog" --notes "The signed add-on catalog read by the Plugin Manager. Do not edit by hand." --latest=false
}
gh release upload catalog --repo $Repo --clobber $file "$file.sig"
if ($LASTEXITCODE -ne 0) { throw 'upload failed' }
Write-Host "Published catalog version $($json.version)"
