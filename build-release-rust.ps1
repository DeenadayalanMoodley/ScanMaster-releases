#Requires -Version 7
<#
.SYNOPSIS
    Builds the Rust rewrite's ScanMaster portable distribution.

.DESCRIPTION
    Rust equivalent of build-release.ps1 - produces the SAME layout under
    dist\ScanMaster-rust\ that installer\ScanMaster.iss and AppPaths already
    expect (dist\ScanMaster\ for the C# build), so the installer script needs
    no path/name changes to target either build:

        ScanMaster-rust\
        |-- ScanMaster.exe            <- rust/scanmaster-launcher (renamed at
        |                                 staging time from scanmaster-launcher.exe)
        |-- ScanMaster.UpdateHelper.exe <- rust/scanmaster-updatehelper (renamed
        |                                 from scanmaster-updatehelper.exe)
        |-- app\
        |   `-- ScanMaster.exe        <- rust/scanmaster-app (renamed from
        |                                 scanmaster-app.exe)
        |-- help\                     <- copied from the repo's own help\ (unchanged)
        `-- tools\                    <- reused from an existing dist\ScanMaster\
                                          (C# build) if present, else scaffolded
                                          from tools-src\/tools\ same as
                                          build-release.ps1

    Deliberately targets a SEPARATE directory (dist\ScanMaster-rust\ by default)
    rather than dist\ScanMaster\ itself, so a developer's existing real C# build
    output (with real downloaded tessdata/dictionaries/languagetool/jre - large,
    slow to re-fetch) is never overwritten or destructively touched by a Rust
    build. Pass -DistDir to target dist\ScanMaster\ directly once the Rust app
    is the one actually being shipped.

.NOTES
    Prerequisites:
      - Rust toolchain (cargo build --release)
      - Source tools in tools-src\ OR tools\ at the repo root, OR an existing
        dist\ScanMaster\tools\ (from a prior C# build) to reuse

    Run from the repo root:
        .\build-release-rust.ps1
        .\build-release-rust.ps1 -DistDir dist\ScanMaster   # target the same
                                                              # dir the C# build uses
#>

param(
    [string]$DistDir = "dist\ScanMaster-rust"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot  = $PSScriptRoot
$RustRoot  = Join-Path $RepoRoot "rust"
$DistPath  = Join-Path $RepoRoot $DistDir
$AppDir    = Join-Path $DistPath "app"
$ToolsDir  = Join-Path $DistPath "tools"

Write-Host ""
Write-Host "=== ScanMaster Rust release build ===" -ForegroundColor Cyan
Write-Host "Output: $DistPath"
Write-Host ""

# ---------------------------------------------------------------------------
# 1. Build the 3 Rust binaries in release mode
# ---------------------------------------------------------------------------
Write-Host "--- [1/4] cargo build --release ---" -ForegroundColor Yellow
Push-Location $RustRoot
try {
    cargo build --release -p scanmaster-app -p scanmaster-launcher -p scanmaster-updatehelper
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed." }
} finally {
    Pop-Location
}
$TargetRelease = Join-Path $RustRoot "target\release"

# ---------------------------------------------------------------------------
# 2. Stage the 3 binaries into the C#-compatible layout, renamed to match
#    installer\ScanMaster.iss's existing expectations exactly.
# ---------------------------------------------------------------------------
Write-Host ""
Write-Host "--- [2/4] Staging binaries ---" -ForegroundColor Yellow

New-Item -ItemType Directory -Force $AppDir | Out-Null

$binaries = @(
    @{ Src = "scanmaster-launcher.exe";     Dst = (Join-Path $DistPath "ScanMaster.exe") }
    @{ Src = "scanmaster-updatehelper.exe"; Dst = (Join-Path $DistPath "ScanMaster.UpdateHelper.exe") }
    @{ Src = "scanmaster-app.exe";          Dst = (Join-Path $AppDir  "ScanMaster.exe") }
)
foreach ($b in $binaries) {
    $srcPath = Join-Path $TargetRelease $b.Src
    if (-not (Test-Path $srcPath)) { throw "Expected build output not found: $srcPath" }
    Copy-Item $srcPath $b.Dst -Force
    Write-Host "  Staged $($b.Src) -> $($b.Dst.Substring($RepoRoot.Length + 1))"
}

# ---------------------------------------------------------------------------
# 3. Copy help pages (unchanged logic from build-release.ps1 - format-
#    agnostic content, not C#- or Rust-specific)
# ---------------------------------------------------------------------------
Write-Host ""
Write-Host "--- [3/4] Copying help pages ---" -ForegroundColor Yellow
$HelpSrc = Join-Path $RepoRoot "help"
$HelpDst = Join-Path $DistPath "help"
if (Test-Path $HelpSrc) {
    if (Test-Path $HelpDst) { Remove-Item $HelpDst -Recurse -Force }
    Copy-Item $HelpSrc $HelpDst -Recurse
    Write-Host "  Copied help\ to $HelpDst"
} else {
    Write-Host "  (no help\ directory found at $HelpSrc - skipping)" -ForegroundColor DarkGray
}
$ChangelogSrc = Join-Path $RepoRoot "CHANGELOG.md"
if (Test-Path $ChangelogSrc) {
    if (-not (Test-Path $HelpDst)) { New-Item $HelpDst -ItemType Directory -Force | Out-Null }
    Copy-Item $ChangelogSrc (Join-Path $HelpDst "CHANGELOG.md") -Force
    Write-Host "  Copied CHANGELOG.md to $HelpDst"
}

# ---------------------------------------------------------------------------
# 4. Reuse tools\ from an existing dist\ScanMaster\ (real downloaded
#    tessdata/dictionaries/languagetool/jre/etc from a prior C# build) if
#    present - re-downloading ~1 GB of language packs for every Rust build
#    would be wasteful and these assets are entirely format-agnostic (plain
#    data files, not C#- or Rust-specific). Falls back to the same
#    tools-src\/tools\ scaffolding build-release.ps1 uses otherwise.
# ---------------------------------------------------------------------------
Write-Host ""
Write-Host "--- [4/4] Staging tools\ ---" -ForegroundColor Yellow

$ExistingCSharpTools = Join-Path $RepoRoot "dist\ScanMaster\tools"
if ((Test-Path $ExistingCSharpTools) -and -not (Test-Path $ToolsDir)) {
    Write-Host "  Reusing tools\ from an existing dist\ScanMaster\ (C# build) - real staged assets, not re-downloaded."
    Copy-Item $ExistingCSharpTools $ToolsDir -Recurse
} elseif (Test-Path $ToolsDir) {
    Write-Host "  tools\ already present under $DistDir - leaving as-is."
} else {
    $ToolsRootCandidates = @(
        (Join-Path $RepoRoot "tools-src"),
        (Join-Path $RepoRoot "tools")
    ) | Where-Object { Test-Path $_ }

    if ($ToolsRootCandidates.Count -gt 0) {
        foreach ($root in $ToolsRootCandidates) {
            $pandocFile = Join-Path $root 'pandoc.exe'
            if (Test-Path $pandocFile) {
                New-Item -ItemType Directory -Force $ToolsDir | Out-Null
                Copy-Item $pandocFile (Join-Path $ToolsDir 'pandoc.exe') -Force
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
            if ($null -ne $src) {
                $dst = Join-Path $ToolsDir $sub
                if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
                Copy-Item $src $dst -Recurse
                Write-Host "  Copied tools\$sub"
            } else {
                Write-Host "  (tools\$sub not found in source - skipping)" -ForegroundColor DarkGray
            }
        }
    } else {
        Write-Host "  No tools source found; creating empty scaffold." -ForegroundColor DarkGray
        New-Item -ItemType Directory -Force (Join-Path $ToolsDir "tesseract\tessdata") | Out-Null
    }
}

# ---------------------------------------------------------------------------
# Done
# ---------------------------------------------------------------------------
Write-Host ""
Write-Host "=== Build complete ===" -ForegroundColor Green
Write-Host ""
Write-Host "Distribution layout:" -ForegroundColor Cyan
Get-ChildItem $DistPath | ForEach-Object {
    $icon = if ($_.PSIsContainer) { "  [D]" } else { "  [F]" }
    Write-Host "$icon $($_.Name)"
}
Write-Host ""
Write-Host "Run:  $DistPath\ScanMaster.exe"
