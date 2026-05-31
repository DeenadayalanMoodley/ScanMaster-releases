#!/usr/bin/env pwsh
<#
.SYNOPSIS
    Build a self-contained, portable ScanMaster distribution for USB deployment.

.DESCRIPTION
    Produces dist\ScanMaster\ — a folder containing ScanMaster.exe and all
    dependencies.  Copy the entire folder to a USB drive; no .NET or other
    runtime installation is required on the target machine.

    Optional tool sidecars (place in dist\ScanMaster\tools\):
        tools\pandoc\pandoc.exe         — enables ODT/MD export via Pandoc
        tools\tesseract\tesseract.exe   — enables Tesseract OCR
        tools\tesseract\tessdata\       — Tesseract language data (e.g. eng.traineddata)
        tools\dictionaries\en_US\       — Hunspell .aff + .dic files for spell check

.PARAMETER Configuration
    Build configuration.  Default: Release.

.PARAMETER OutputDir
    Override the default output directory (csharp\dist\ScanMaster\).
#>
param(
    [string]$Configuration = "Release",
    [string]$OutputDir     = "$PSScriptRoot\dist\ScanMaster"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$slnDir = $PSScriptRoot
$appDir = "$slnDir\ScanMaster.App"

Write-Host "=== ScanMaster — Self-Contained Build ===" -ForegroundColor Cyan
Write-Host "Configuration : $Configuration"
Write-Host "Output        : $OutputDir"
Write-Host ""

# ------------------------------------------------------------------
# 1. Restore + Test
# ------------------------------------------------------------------
Write-Host "--- Restoring NuGet packages ---" -ForegroundColor Yellow
dotnet restore "$slnDir\ScanMaster.sln"
if ($LASTEXITCODE -ne 0) { throw "Restore failed." }

Write-Host "--- Running tests ---" -ForegroundColor Yellow
dotnet test "$slnDir\ScanMaster.Tests" --no-restore -c $Configuration --logger "console;verbosity=minimal"
if ($LASTEXITCODE -ne 0) { throw "Tests failed — aborting build." }

# ------------------------------------------------------------------
# 2. Publish self-contained
# ------------------------------------------------------------------
Write-Host "--- Publishing self-contained (win-x64) ---" -ForegroundColor Yellow
dotnet publish "$appDir\ScanMaster.App.csproj" `
    -c $Configuration `
    -r win-x64 `
    --self-contained true `
    -p:PublishReadyToRun=true `
    -p:DebugType=none `
    -p:DebugSymbols=false `
    -o "$OutputDir"
if ($LASTEXITCODE -ne 0) { throw "Publish failed." }

# ------------------------------------------------------------------
# 3. Create tools/ placeholder directories
# ------------------------------------------------------------------
$toolDirs = @(
    "$OutputDir\tools\pandoc",
    "$OutputDir\tools\tesseract\tessdata",
    "$OutputDir\tools\dictionaries\en_US"
)
foreach ($d in $toolDirs) {
    if (-not (Test-Path $d)) { New-Item -ItemType Directory -Path $d -Force | Out-Null }
}

# Drop README in tools/
@"
# ScanMaster — Optional Tool Sidecars

Place optional external tools here to enable additional features
without a system-wide installation.

tools\pandoc\pandoc.exe
    Enables ODT, PDF (via LaTeX), and advanced Markdown export.
    Download from https://pandoc.org/installing.html

tools\tesseract\tesseract.exe
    Enables Tesseract OCR on scanned images.
    Download from https://github.com/UB-Mannheim/tesseract/wiki
    Also place tessdata\*.traineddata files in the tessdata\ subdirectory.

tools\dictionaries\<lang>\<lang>.aff
tools\dictionaries\<lang>\<lang>.dic
    Hunspell dictionary files for spell checking.
    Download from https://github.com/LibreOffice/dictionaries
    Example: tools\dictionaries\en_US\en_US.aff

ScanMaster stores all configuration in preferences.db next to ScanMaster.exe.
No registry keys are written; the entire folder is portable.
"@ | Set-Content "$OutputDir\tools\README.md" -Encoding UTF8

# ------------------------------------------------------------------
# 4. Summary
# ------------------------------------------------------------------
Write-Host ""
Write-Host "=== Build complete ===" -ForegroundColor Green
Write-Host "Output: $OutputDir" -ForegroundColor Green
Write-Host ""
Write-Host "To distribute: copy the entire '$OutputDir' folder to a USB drive."
Write-Host "Run ScanMaster.exe from the USB — no installation required."
Write-Host ""
$size = (Get-ChildItem $OutputDir -Recurse | Measure-Object Length -Sum).Sum / 1MB
Write-Host ("Distribution size: {0:F1} MB" -f $size) -ForegroundColor Cyan
