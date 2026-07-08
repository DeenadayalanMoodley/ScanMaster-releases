#Requires -Version 7
<#
.SYNOPSIS
    Builds the complete ScanMaster portable distribution.

.DESCRIPTION
    Produces the following layout under dist\ScanMaster\:

        ScanMaster\
        ├── ScanMaster.exe          <- native AOT launcher (no .NET required)
        ├── app\                    <- self-contained .NET application + runtime
        │   ├── ScanMaster.exe      <- inner app (started by root launcher)
        │   ├── *.dll
        │   ├── help\
        │   └── ...
        └── tools\
            ├── tesseract\          <- tesseract.exe + tessdata\
            ├── pandoc\             <- pandoc.exe
            └── paddleocr\          <- portable Python + paddleocr package
                ├── python.exe
                ├── sm_paddle_ocr_helper.py
                └── ...

.NOTES
    Prerequisites:
      - .NET 8 SDK
      - Visual Studio C++ build tools  (required for NativeAOT launcher)
      - Source tools in tools-src\  OR  tools\ already present at the repo root

    Run from the repo root:
        .\build-release.ps1
#>

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot   = $PSScriptRoot                   # the repo root (this script lives here)
$DistDir    = Join-Path $RepoRoot "dist\ScanMaster"
$AppDir     = Join-Path $DistDir  "app"
$ToolsDir   = Join-Path $DistDir  "tools"

Write-Host ""
Write-Host "=== ScanMaster release build ===" -ForegroundColor Cyan
Write-Host "Output: $DistDir"
Write-Host ""

# ---------------------------------------------------------------------------
# 1. Publish the main application into dist\ScanMaster\app\
# ---------------------------------------------------------------------------
Write-Host "--- [1/4] Publishing application to app\ ---" -ForegroundColor Yellow

# Preserve Supertonic ONNX models + voice styles across the app\ wipe.
# These large assets (~380 MB) live ONLY under dist\ScanMaster\app\speech\supertonic\
# and are NOT in the source tree (too big to git-commit). Without this dance,
# every build wipes them and ships a Supertonic-less installer.
$SupertonicStash = Join-Path $env:TEMP "scanmaster-supertonic-stash"
$SupertonicSrc   = Join-Path $AppDir "speech\supertonic"
if (Test-Path $SupertonicSrc) {
    if (Test-Path $SupertonicStash) { Remove-Item $SupertonicStash -Recurse -Force }
    Write-Host "  Stashing Supertonic models to $SupertonicStash"
    Move-Item $SupertonicSrc $SupertonicStash
}

if (Test-Path $AppDir) { Remove-Item $AppDir -Recurse -Force }
dotnet publish "$RepoRoot\ScanMaster.App\ScanMaster.App.csproj" `
    -p:PublishProfile=SelfContained `
    -o "$AppDir" `
    --nologo
if ($LASTEXITCODE -ne 0) { throw "Application publish failed." }

# Restore Supertonic if we stashed it. The Core.csproj's CopyOrtNativeForSupertonic
# target re-creates the native\ subfolder on publish; we layer the onnx\ and
# voice_styles\ folders back on top.
if (Test-Path $SupertonicStash) {
    foreach ($sub in @("onnx","voice_styles")) {
        $from = Join-Path $SupertonicStash $sub
        $to   = Join-Path $SupertonicSrc   $sub
        if (Test-Path $from) {
            New-Item -ItemType Directory -Path $to -Force | Out-Null
            Copy-Item "$from\*" $to -Recurse -Force
            Write-Host "  Restored speech\supertonic\$sub"
        }
    }
    Remove-Item $SupertonicStash -Recurse -Force
} else {
    Write-Warning "Supertonic ONNX models not staged — installer will skip them."
    Write-Warning "  Either run with a pre-built dist or stage them under dist\ScanMaster\app\speech\supertonic\"
}

# ---------------------------------------------------------------------------
# 2. Publish the native AOT launcher to dist\ScanMaster\ (root)
# ---------------------------------------------------------------------------
Write-Host ""
Write-Host "--- [2/4] Publishing native launcher to root ---" -ForegroundColor Yellow
dotnet publish "$RepoRoot\ScanMaster.Launcher\ScanMaster.Launcher.csproj" `
    -p:PublishProfile=NativeAot `
    -o "$DistDir" `
    --nologo
if ($LASTEXITCODE -ne 0) { throw "Launcher publish failed." }

# ---------------------------------------------------------------------------
# 2b. Publish ScanMaster.UpdateHelper.exe to dist\ScanMaster\ (root)
#    Single-file .NET 8 exe used by the auto-updater to swap files for the
#    portable install. Must live next to ScanMaster.exe so RunAsync() finds it.
# ---------------------------------------------------------------------------
Write-Host ""
Write-Host "--- [2b/4] Publishing update helper ---" -ForegroundColor Yellow
dotnet publish "$RepoRoot\ScanMaster.UpdateHelper\ScanMaster.UpdateHelper.csproj" `
    -c Release `
    -r win-x64 `
    -o "$DistDir" `
    -p:PublishSingleFile=true `
    --self-contained true `
    --nologo
if ($LASTEXITCODE -ne 0) { throw "UpdateHelper publish failed." }
# The single-file publish drops a .pdb alongside; keep the dist tidy.
Remove-Item (Join-Path $DistDir "ScanMaster.UpdateHelper.pdb") -ErrorAction SilentlyContinue

# ---------------------------------------------------------------------------
# 3. Copy help pages to dist\ScanMaster\ (root-level, alongside tools\)
#    AppPaths.HelpDirectory resolves to HomeDirectory\help\
# ---------------------------------------------------------------------------
Write-Host ""
Write-Host "--- [3/4] Copying help pages ---" -ForegroundColor Yellow
$HelpSrc = Join-Path $RepoRoot "help"
$HelpDst = Join-Path $DistDir  "help"
if (Test-Path $HelpSrc) {
    if (Test-Path $HelpDst) { Remove-Item $HelpDst -Recurse -Force }
    Copy-Item $HelpSrc $HelpDst -Recurse
    Write-Host "  Copied help\ to $HelpDst"
} else {
    Write-Host "  (no help\ directory found at $HelpSrc — skipping)" -ForegroundColor DarkGray
}

# CHANGELOG.md ships in help\ so ChangelogFetcher.GetBestAvailable resolves
# it identically for both portable and installed layouts.
$ChangelogSrc = Join-Path $RepoRoot "CHANGELOG.md"
if (Test-Path $ChangelogSrc) {
    if (-not (Test-Path $HelpDst)) { New-Item $HelpDst -ItemType Directory -Force | Out-Null }
    Copy-Item $ChangelogSrc (Join-Path $HelpDst "CHANGELOG.md") -Force
    Write-Host "  Copied CHANGELOG.md to $HelpDst"
}

# Stamp the live app version onto help\index.html's "Version: Vx.y.z" line.
# This used to be hand-edited per release and reliably went stale (found at
# V2.15.9 while the app had moved on to v2.18.1, many releases behind) — now
# it's derived from ScanMaster.App.csproj's <Version> every build, so it can
# never drift again.
$HelpIndex = Join-Path $HelpDst "index.html"
if (Test-Path $HelpIndex) {
    $CsprojPath = Join-Path $RepoRoot "ScanMaster.App\ScanMaster.App.csproj"
    $VersionMatch = Select-String -Path $CsprojPath -Pattern '<Version>([\d.]+)</Version>' | Select-Object -First 1
    if ($VersionMatch) {
        $AppVersion = $VersionMatch.Matches[0].Groups[1].Value
        (Get-Content $HelpIndex -Raw) -replace '(<strong>Version:</strong>\s*)V[\d.]+', "`${1}V$AppVersion" |
            Set-Content $HelpIndex -NoNewline
        Write-Host "  Stamped help\index.html version -> V$AppVersion"
    } else {
        Write-Host "  (could not find <Version> in $CsprojPath — leaving help\index.html version as-is)" -ForegroundColor DarkGray
    }
}

# ---------------------------------------------------------------------------
# 4. Copy / scaffold the tools folder
#    Source layout: csharp\tools-src\  OR  repo root \tools\
# ---------------------------------------------------------------------------
Write-Host ""
Write-Host "--- [4/4] Scaffolding tools\ ---" -ForegroundColor Yellow

# Look in tools\ (populated by tools-src\fetch-tools.ps1) and tools-src\ — the
# first folder that has the subdir wins, so a manually-staged tools-src\ can
# override a fetched tools\.
$ToolsRootCandidates = @(
    (Join-Path $RepoRoot "tools-src"),
    (Join-Path $RepoRoot "tools")
) | Where-Object { Test-Path $_ }

if ($ToolsRootCandidates.Count -gt 0) {
    # pandoc.exe historically lives at tools\pandoc.exe (file, not folder).
    foreach ($root in $ToolsRootCandidates) {
        $pandocFile = Join-Path $root 'pandoc.exe'
        if (Test-Path $pandocFile) {
            $dstPandoc = Join-Path $ToolsDir 'pandoc.exe'
            Copy-Item $pandocFile $dstPandoc -Force
            Write-Host "  Copied tools\pandoc.exe"
            break
        }
    }

    foreach ($sub in @("tesseract", "pandoc", "paddleocr", "ffmpeg",
                       "dictionaries", "wordnet", "languagetool", "jre")) {
        $src = $null
        foreach ($root in $ToolsRootCandidates) {
            $candidate = Join-Path $root $sub
            if (Test-Path $candidate) { $src = $candidate; break }
        }
        $dst = Join-Path $ToolsDir $sub
        if ($null -ne $src) {
            if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
            Copy-Item $src $dst -Recurse
            Write-Host "  Copied tools\$sub (from $(Split-Path -Leaf (Split-Path -Parent $src)))"
        } else {
            Write-Host "  (tools\$sub not found in source - skipping)" -ForegroundColor DarkGray
        }
    }
} else {
    Write-Host "  No tools source found; creating empty scaffold." -ForegroundColor DarkGray
    New-Item -ItemType Directory -Force (Join-Path $ToolsDir "tesseract\tessdata") | Out-Null
    New-Item -ItemType Directory -Force (Join-Path $ToolsDir "pandoc")             | Out-Null
    New-Item -ItemType Directory -Force (Join-Path $ToolsDir "paddleocr")          | Out-Null
}

# Ensure the PaddleOCR helper script is present in tools\paddleocr\
$PaddleDir    = Join-Path $ToolsDir "paddleocr"
$HelperScript = Join-Path $PaddleDir "sm_paddle_ocr_helper.py"
New-Item -ItemType Directory -Force $PaddleDir | Out-Null
if (-not (Test-Path $HelperScript)) {
    Set-Content $HelperScript @'
import sys
from paddleocr import PaddleOCR

lang = sys.argv[2] if len(sys.argv) > 2 else 'en'
img_path = sys.argv[1]

ocr = PaddleOCR(use_angle_cls=True, lang=lang, show_log=False)
result = ocr(img_path)
if result:
    for page in result:
        for item in (page or []):
            if item and len(item) > 1 and item[1]:
                print(item[1][0])
'@
    Write-Host "  Wrote sm_paddle_ocr_helper.py to tools\paddleocr\"
}

# ---------------------------------------------------------------------------
# Done
# ---------------------------------------------------------------------------
Write-Host ""
Write-Host "=== Build complete ===" -ForegroundColor Green
Write-Host ""
Write-Host "Distribution layout:" -ForegroundColor Cyan
Get-ChildItem $DistDir | ForEach-Object {
    $icon = if ($_.PSIsContainer) { "  [D]" } else { "  [F]" }
    Write-Host "$icon $($_.Name)"
}
Write-Host ""
Write-Host "Run:  $DistDir\ScanMaster.exe"
