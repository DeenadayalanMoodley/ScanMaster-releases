# package-portable-zip.ps1
# Builds the portable ScanMaster-portable-<version>.zip from dist\ScanMaster.
#
# Excludes Supertonic's downloaded ONNX models/voice styles (~415 MB) for
# the same reason the Inno Setup installer does (see ScanMaster.iss) — as of
# v2.16.0 Supertonic is a Plugin Manager download, not something ScanMaster
# ships. The exclusion is done by temporarily moving the folder aside so a
# developer's local dist\ (which may have Supertonic already downloaded for
# testing) doesn't leak into the shipped zip, then moving it back afterwards
# so the local copy still works for local testing/rebuilds.
#
# Usage:  .\installer\package-portable-zip.ps1 -Version 2.16.0

param(
    [Parameter(Mandatory = $true)]
    [string]$Version
)

$ErrorActionPreference = 'Stop'

$distDir  = Join-Path $PSScriptRoot '..\dist\ScanMaster'
$onnxDir  = Join-Path $distDir 'app\speech\supertonic\onnx'
$stylesDir = Join-Path $distDir 'app\speech\supertonic\voice_styles'
$stashRoot = Join-Path $env:TEMP 'scanmaster-portable-zip-stash'
$zipPath  = Join-Path $PSScriptRoot "..\dist\ScanMaster-portable-$Version.zip"

if (Test-Path $stashRoot) { Remove-Item $stashRoot -Recurse -Force }
New-Item -ItemType Directory -Path $stashRoot | Out-Null

$movedOnnx = $false
$movedStyles = $false
try {
    if (Test-Path $onnxDir) {
        Move-Item $onnxDir (Join-Path $stashRoot 'onnx')
        $movedOnnx = $true
    }
    if (Test-Path $stylesDir) {
        Move-Item $stylesDir (Join-Path $stashRoot 'voice_styles')
        $movedStyles = $true
    }

    Compress-Archive -Path "$distDir\*" -DestinationPath $zipPath -Force
    Write-Host "Created $zipPath"
}
finally {
    if ($movedOnnx)   { Move-Item (Join-Path $stashRoot 'onnx') $onnxDir }
    if ($movedStyles) { Move-Item (Join-Path $stashRoot 'voice_styles') $stylesDir }
    Remove-Item $stashRoot -Recurse -Force -ErrorAction SilentlyContinue
}
