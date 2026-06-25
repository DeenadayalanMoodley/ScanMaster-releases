#!/usr/bin/env pwsh
<#
.SYNOPSIS
    Build a self-contained, portable ScanMaster distribution.

.DESCRIPTION
    Publishes ScanMaster to D:\Projects\ScanMasterCS\ (the default OutputDir).

    Layout after build:
        D:\Projects\ScanMasterCS\ScanMaster.exe   — launcher
        D:\Projects\ScanMasterCS\app\             — WPF application + dependencies
        D:\Projects\ScanMasterCS\tools\           — optional tool sidecars (see README)
        D:\Projects\ScanMasterCS\speech\          — place Supertonic models here

    Optional tool sidecars (place in OutputDir\tools\):
        tools\pandoc\pandoc.exe         — enables ODT/MD export via Pandoc
        tools\tesseract\tesseract.exe   — enables Tesseract OCR
        tools\tesseract\tessdata\       — Tesseract language data (e.g. eng.traineddata)
        tools\dictionaries\en_US\       — Hunspell .aff + .dic files for spell check

.PARAMETER Configuration
    Build configuration.  Default: Release.

.PARAMETER OutputDir
    Root output directory.  Default: D:\Projects\ScanMasterCS
#>
param(
    [string]$Configuration = "Release",
    [string]$OutputDir     = "D:\Projects\ScanMasterCS"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$slnDir      = $PSScriptRoot
$appDir      = "$slnDir\ScanMaster.App"
$launcherDir = "$slnDir\ScanMaster.Launcher"
$appOutDir   = "$OutputDir\app"

Write-Host "=== ScanMaster — Self-Contained Build ===" -ForegroundColor Cyan
Write-Host "Configuration : $Configuration"
Write-Host "Output root   : $OutputDir"
Write-Host "App folder    : $appOutDir"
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
# 2. Publish WPF app to OutputDir\app\
# ------------------------------------------------------------------
Write-Host "--- Publishing WPF app (win-x64) to $appOutDir ---" -ForegroundColor Yellow
dotnet publish "$appDir\ScanMaster.App.csproj" `
    -c $Configuration `
    -r win-x64 `
    --self-contained true `
    -p:PublishReadyToRun=true `
    -p:DebugType=none `
    -p:DebugSymbols=false `
    -o "$appOutDir"
if ($LASTEXITCODE -ne 0) { throw "App publish failed." }

# ------------------------------------------------------------------
# 3. Publish launcher to OutputDir\  (if Launcher project exists)
# ------------------------------------------------------------------
if (Test-Path "$launcherDir\ScanMaster.Launcher.csproj") {
    Write-Host "--- Publishing launcher to $OutputDir ---" -ForegroundColor Yellow
    dotnet publish "$launcherDir\ScanMaster.Launcher.csproj" `
        -c $Configuration `
        -r win-x64 `
        --self-contained true `
        -p:DebugType=none `
        -p:DebugSymbols=false `
        -o "$OutputDir"
    if ($LASTEXITCODE -ne 0) { throw "Launcher publish failed." }
}

# ------------------------------------------------------------------
# 3a. Publish update helper to OutputDir\ (root)
# ------------------------------------------------------------------
$helperProj = "$slnDir\ScanMaster.UpdateHelper\ScanMaster.UpdateHelper.csproj"
if (Test-Path $helperProj) {
    Write-Host "--- Publishing update helper to $OutputDir ---" -ForegroundColor Yellow
    dotnet publish $helperProj `
        -c $Configuration `
        -r win-x64 `
        --self-contained true `
        -p:PublishSingleFile=true `
        -p:DebugType=none `
        -p:DebugSymbols=false `
        -o "$OutputDir"
    if ($LASTEXITCODE -ne 0) { throw "UpdateHelper publish failed." }
    Remove-Item (Join-Path $OutputDir "ScanMaster.UpdateHelper.pdb") -ErrorAction SilentlyContinue
}

# ------------------------------------------------------------------
# 3b. Copy isolated ORT 1.20.1 native DLLs for Supertonic
#
#     Sdcb.PaddleInference ships its own onnxruntime.dll (v1.11) in the app
#     root.  The Supertonic engine uses Microsoft.ML.OnnxRuntime 1.20.1 which
#     needs the 1.20.1 native DLL.  We store it in speech\supertonic\native\
#     so the NativeLibrary resolver in SupertonicInference.cs can find the
#     correct version without conflicting with PaddleOCR's copy.
# ------------------------------------------------------------------
$ortSrc = "$env:USERPROFILE\.nuget\packages\microsoft.ml.onnxruntime\1.20.1\runtimes\win-x64\native"
if (Test-Path "$ortSrc\onnxruntime.dll") {
    $ortDst = "$appOutDir\speech\supertonic\native"
    New-Item -ItemType Directory -Path $ortDst -Force | Out-Null
    Copy-Item "$ortSrc\onnxruntime.dll"                  "$ortDst\" -Force
    Copy-Item "$ortSrc\onnxruntime_providers_shared.dll" "$ortDst\" -Force
    Write-Host "  ORT 1.20.1 native DLLs → $ortDst" -ForegroundColor Gray
} else {
    Write-Warning "ORT 1.20.1 not found in NuGet cache ($ortSrc); Supertonic engine will be unavailable."
}

# ------------------------------------------------------------------
# 4. Create placeholder directories
# ------------------------------------------------------------------
$placeholders = @(
    "$OutputDir\tools\pandoc",
    "$OutputDir\tools\tesseract\tessdata",
    "$OutputDir\tools\dictionaries\en_US",
    "$OutputDir\speech\supertonic\onnx",
    "$OutputDir\speech\supertonic\voice_styles",
    "$OutputDir\speech\supertonic\native"   # ORT 1.20.1 DLLs (isolated from PaddleOCR's ORT 1.11)
)
foreach ($d in $placeholders) {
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

speech\supertonic\onnx\
    Supertonic neural TTS models (~415 MB).  Download via Preferences > Speech
    in the application, or manually from https://huggingface.co/Supertone/supertonic-3

ScanMaster stores all configuration in preferences.db next to ScanMaster.exe.
No registry keys are written; the entire folder is portable.
"@ | Set-Content "$OutputDir\tools\README.md" -Encoding UTF8

# ------------------------------------------------------------------
# 5. Summary
# ------------------------------------------------------------------
Write-Host ""
Write-Host "=== Build complete ===" -ForegroundColor Green
Write-Host "Output: $OutputDir" -ForegroundColor Green
Write-Host ""
Write-Host "To run: $OutputDir\ScanMaster.exe"
Write-Host ""
$size = (Get-ChildItem $OutputDir -Recurse | Measure-Object Length -Sum).Sum / 1MB
Write-Host ("Distribution size: {0:F1} MB" -f $size) -ForegroundColor Cyan
