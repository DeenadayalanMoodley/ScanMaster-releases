#!/usr/bin/env pwsh
<#
.SYNOPSIS
    Download a static ffmpeg.exe and place it at tools\ffmpeg\ffmpeg.exe.

.DESCRIPTION
    The audio-export feature shells out to ffmpeg for mp3/m4a/m4b/flac/ogg
    encoding and chapter-marker muxing. ffmpeg is too large to commit to git
    (the whole tools\ tree is .gitignored), so it is fetched here and copied to
    the output by build-release.ps1 (which now syncs the tools\ffmpeg\ folder).

    Downloads a release ZIP, verifies its SHA-256 when -ExpectedSha256 is given
    (or the pinned default below is set), extracts bin\ffmpeg.exe, and writes it
    to tools\ffmpeg\ffmpeg.exe at the repo root.

.PARAMETER Url
    ZIP download URL. Default: gyan.dev "essentials" static build (LGPL/GPL).

.PARAMETER ExpectedSha256
    Optional SHA-256 of the ZIP to verify against. When omitted, the script
    prints the computed hash so it can be pinned here for reproducible builds.

.EXAMPLE
    pwsh scripts/download-ffmpeg.ps1
#>
param(
    [string]$Url = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip",
    [string]$ExpectedSha256 = ""   # <- pin a known-good ZIP hash here after first run
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$destDir  = Join-Path $repoRoot "tools\ffmpeg"
$destExe  = Join-Path $destDir "ffmpeg.exe"

$tmp = New-Item -ItemType Directory -Force -Path (Join-Path $env:TEMP ("ffmpeg_dl_" + [guid]::NewGuid().ToString("N")))
try {
    $zip = Join-Path $tmp "ffmpeg.zip"
    Write-Host "Downloading $Url ..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri $Url -OutFile $zip -UseBasicParsing

    $sha = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    Write-Host "Downloaded ZIP SHA-256: $sha" -ForegroundColor Green
    if ($ExpectedSha256) {
        if ($sha -ne $ExpectedSha256.ToLowerInvariant()) {
            throw "SHA-256 mismatch: expected $ExpectedSha256, got $sha"
        }
        Write-Host "Hash verified." -ForegroundColor Green
    } else {
        Write-Warning "No -ExpectedSha256 provided; pin '$sha' in this script for reproducible builds."
    }

    Write-Host "Extracting ..." -ForegroundColor Cyan
    Expand-Archive -Path $zip -DestinationPath $tmp -Force
    $found = Get-ChildItem -Path $tmp -Recurse -Filter "ffmpeg.exe" | Select-Object -First 1
    if (-not $found) { throw "ffmpeg.exe not found inside the downloaded archive." }

    New-Item -ItemType Directory -Force -Path $destDir | Out-Null
    Copy-Item $found.FullName $destExe -Force
    Write-Host "Installed: $destExe" -ForegroundColor Green
    & $destExe -version | Select-Object -First 1
}
finally {
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
