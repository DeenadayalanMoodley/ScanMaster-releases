#!/usr/bin/env pwsh
<#
.SYNOPSIS
    Download a static ffmpeg.exe and place it at tools\ffmpeg\ffmpeg.exe.

.DESCRIPTION
    The audio-export feature shells out to ffmpeg for mp3/m4a/m4b/flac/ogg
    encoding and chapter-marker muxing. ffmpeg is too large to commit to git
    (the whole tools\ tree is .gitignored), so it is fetched here and copied to
    the output by build-release.ps1 (which now syncs the tools\ffmpeg\ folder).

    Downloads a release ZIP, verifies its SHA-256 when -ExpectedSha256 is given,
    extracts ffmpeg.exe, and writes it to tools\ffmpeg\ffmpeg.exe at the repo root.

    The default source is the BtbN FFmpeg-Builds GitHub release (GPL, win64),
    which is GitHub-hosted and reliable. Pass -Url to use a different build
    (e.g. https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip).

.PARAMETER Url
    ZIP download URL.

.PARAMETER ExpectedSha256
    Optional SHA-256 of the ZIP to verify against. When omitted, the script
    prints the computed hash so it can be pinned here for reproducible builds.

.EXAMPLE
    pwsh scripts/download-ffmpeg.ps1
#>
param(
    [string]$Url = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip",
    [string]$ExpectedSha256 = ""   # <- pin a known-good ZIP hash here after first run
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 -bor [Net.SecurityProtocolType]::Tls13

$repoRoot = Split-Path -Parent $PSScriptRoot
$destDir  = Join-Path $repoRoot "tools\ffmpeg"
$destExe  = Join-Path $destDir "ffmpeg.exe"

# Download $url to $out, trying curl.exe first (robust for large binaries and
# redirects) and falling back to Invoke-WebRequest. Retries a few times.
function Get-File([string]$url, [string]$out) {
    $attempts = 3
    for ($i = 1; $i -le $attempts; $i++) {
        Write-Host "Downloading (attempt $i/$attempts): $url" -ForegroundColor Cyan
        Remove-Item $out -Force -ErrorAction SilentlyContinue

        $curl = (Get-Command curl.exe -ErrorAction SilentlyContinue)?.Source
        if ($curl) {
            & $curl -L --fail -sS --no-progress-meter --retry 3 --retry-delay 2 -o $out $url
            if ($LASTEXITCODE -eq 0 -and (Test-Path $out) -and (Get-Item $out).Length -gt 0) { return }
            Write-Warning "curl.exe failed (exit $LASTEXITCODE); trying Invoke-WebRequest."
        }

        try {
            Invoke-WebRequest -Uri $url -OutFile $out -UseBasicParsing -TimeoutSec 300
            if ((Test-Path $out) -and (Get-Item $out).Length -gt 0) { return }
        } catch {
            Write-Warning "Invoke-WebRequest failed: $($_.Exception.Message)"
        }

        if ($i -lt $attempts) { Start-Sleep -Seconds 3 }
    }
    throw "Failed to download after $attempts attempts: $url"
}

$tmp = New-Item -ItemType Directory -Force -Path (Join-Path $env:TEMP ("ffmpeg_dl_" + [guid]::NewGuid().ToString("N")))
try {
    $zip = Join-Path $tmp "ffmpeg.zip"
    Get-File $Url $zip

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
