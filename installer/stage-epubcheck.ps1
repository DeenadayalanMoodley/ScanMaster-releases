# stage-epubcheck.ps1
# Downloads EPUBCheck (W3C's EPUB validator) into tools\epubcheck\ so the
# release build and the installer ship it. Save as Audio runs it on every
# EPUB 3 talking book it makes (with the bundled Java in tools\jre).
#
# Usage:
#   .\installer\stage-epubcheck.ps1

$ErrorActionPreference = 'Stop'
$version = '5.4.0'
$sha256  = '33350C61038E71DFB3D45A76AED04BF5481E6D5500CB780F6E98DB8BBD15A28C'
$url     = "https://github.com/w3c/epubcheck/releases/download/v$version/epubcheck-$version.zip"

$repo = Resolve-Path (Join-Path $PSScriptRoot '..')
$dest = Join-Path $repo 'tools\epubcheck'
if (Test-Path (Join-Path $dest 'epubcheck.jar')) {
    Write-Host "EPUBCheck already staged in $dest"
    return
}

$zip = Join-Path ([IO.Path]::GetTempPath()) "epubcheck-$version.zip"
Write-Host "Downloading $url"
Invoke-WebRequest $url -OutFile $zip -UseBasicParsing
$actual = (Get-FileHash $zip -Algorithm SHA256).Hash
if ($actual -ne $sha256) {
    Remove-Item $zip -Force
    throw "EPUBCheck download has the wrong SHA-256 ($actual); expected $sha256"
}

$unpack = Join-Path ([IO.Path]::GetTempPath()) "epubcheck-unpack"
if (Test-Path $unpack) { Remove-Item $unpack -Recurse -Force }
Expand-Archive $zip -DestinationPath $unpack
New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item (Join-Path $unpack "epubcheck-$version\*") $dest -Recurse -Force
Remove-Item $unpack -Recurse -Force
Remove-Item $zip -Force
Write-Host "EPUBCheck $version staged in $dest"
