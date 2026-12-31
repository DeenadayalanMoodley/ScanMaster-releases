#Requires -Version 7
<#
.SYNOPSIS
    Builds the Rust rewrite's ScanMaster portable distribution.

.DESCRIPTION
    Rust equivalent of legacy\build-release.ps1 - produces the SAME layout under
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
                                          legacy\build-release.ps1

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
    [string]$DistDir = "dist\ScanMaster-rust",
    # Real bug fixed here (user-reported: enabled logging in a portable
    # run, no scanmaster.log ever appeared next to the exe): the portable
    # ZIP distribution never contained a `portable.marker` file, so
    # `scanmaster_core::app_paths::is_portable()` - which ONLY checks for
    # that file's presence, nothing about the actual directory layout -
    # returned false for every real portable install ever shipped. With
    # `is_portable` false, `resolve_user_data` takes the installed-mode
    # branch and silently writes the log file (and the preferences DB,
    # and the cache dir) to `%LOCALAPPDATA%\ScanMaster` instead of staying
    # self-contained next to the exe - defeating the entire point of a
    # portable distribution, not just the log file specifically. The
    # installer already knows how to write this marker correctly
    # (`ScanMaster.iss`'s `CurStepChanged`, conditional on the user
    # picking portable mode in the wizard) - the ZIP distribution had no
    # equivalent at all. This switch adds one: pass `-Portable` when
    # staging for the ZIP; omit it (the default) when staging for the
    # installer's own input, since a stray marker baked into THAT staged
    # folder would incorrectly make every installed (Program Files) copy
    # behave as portable too, regardless of what the installer wizard's
    # own runtime choice was. The marker is written/removed unconditionally
    # each run to match this flag, so re-running the script always leaves
    # the folder in a well-defined state regardless of a prior run's flag.
    [switch]$Portable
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

# Real bug fixed here: running the STAGED app\ScanMaster.exe directly (as
# this session's own live verification testing does, against a real
# compiled binary) writes portable-mode runtime state next to itself -
# a WebView2 user-data folder (browser cache, GPU shader cache, crash
# dumps - hundreds of MB) and an on-demand-downloaded Kokoro speech model
# (another ~300 MB) under app\speech\. Confirmed via `unzip -l` that this
# leftover state had been silently bundled into every shipped release ZIP
# since v1.0.0-beta.2 (340 matching entries in beta.2's, beta.3's, and
# beta.4's own zips) - nearly doubling the download size with real user
# runtime data, not distributable install content. Wiped unconditionally
# before staging so a dev machine with prior local testing residue can
# never leak it into a release build again.
foreach ($leftover in @("ScanMaster.exe.WebView2", "speech")) {
    $leftoverPath = Join-Path $AppDir $leftover
    if (Test-Path $leftoverPath) {
        Write-Host "  Removing leftover runtime state: app\$leftover" -ForegroundColor DarkGray
        Remove-Item $leftoverPath -Recurse -Force
    }
}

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
# 3. Copy help pages (unchanged logic from legacy\build-release.ps1 - format-
#    agnostic content, not C#- or Rust-specific)
# ---------------------------------------------------------------------------
Write-Host ""
Write-Host "--- [3/4] Copying help pages ---" -ForegroundColor Yellow
$HelpSrc = Join-Path $RepoRoot "help"
$HelpDst = Join-Path $DistPath "help"
# The help's contents, section links, header and footer are generated: build
# them first so the copy is never out of date (scripts\build-help.py).
& python (Join-Path $RepoRoot "scripts\build-help.py")
if ($LASTEXITCODE -ne 0) { throw "Building the help failed (scripts\build-help.py)." }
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
# The license, credits and disclaimer also ship as plain files (the About
# dialog has them built in).
Copy-Item (Join-Path $RepoRoot "LICENSE") (Join-Path $DistPath "LICENSE.txt") -Force
$Credits = Join-Path $RustRoot "scanmaster-app\assets"
Get-Content (Join-Path $Credits "about_credits.txt"), (Join-Path $Credits "about_disclaimer.txt") | Set-Content (Join-Path $DistPath "THIRD-PARTY-NOTICES.txt") -Encoding utf8
Write-Host "  Wrote LICENSE.txt and THIRD-PARTY-NOTICES.txt"

# ---------------------------------------------------------------------------
# 4. Reuse tools\ from an existing dist\ScanMaster\ (real downloaded
#    tessdata/dictionaries/languagetool/jre/etc from a prior C# build) if
#    present - re-downloading ~1 GB of language packs for every Rust build
#    would be wasteful and these assets are entirely format-agnostic (plain
#    data files, not C#- or Rust-specific). Falls back to the same
#    tools-src\/tools\ scaffolding legacy\build-release.ps1 uses otherwise.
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
        foreach ($sub in @("tesseract", "paddleocr", "ffmpeg",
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

# TWAIN scanning needs dtwain64u.dll in tools\dtwain. It was never copied
# (the tools\ block above only runs when tools\ doesn't exist yet, and its
# list didn't include dtwain), so released Rust builds couldn't use TWAIN
# scanners. Staged every build from wherever installer\stage-dtwain.ps1 put it.
$DtwainDll = Join-Path $ToolsDir "dtwain\dtwain64u.dll"
if (-not (Test-Path $DtwainDll)) {
    $dtwainSrc = @(
        (Join-Path $RepoRoot "dist\ScanMaster\tools\dtwain\dtwain64u.dll"),
        (Join-Path $RepoRoot "tools\dtwain\dtwain64u.dll"),
        (Join-Path $RepoRoot "tools-src\dtwain\dtwain64u.dll")
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if ($dtwainSrc) {
        New-Item -ItemType Directory -Force (Split-Path $DtwainDll) | Out-Null
        Copy-Item $dtwainSrc $DtwainDll -Force
        Write-Host "  Staged tools\dtwain\dtwain64u.dll (TWAIN scanning)"
    } else {
        Write-Warning "dtwain64u.dll not found - TWAIN scanning will be unavailable. Run installer\stage-dtwain.ps1 first."
    }
}

# EPUBCheck (W3C's EPUB validator) checks every EPUB talking book Save as
# Audio makes; it runs on tools\jre. Staged every build from tools\epubcheck
# (installer\stage-epubcheck.ps1 downloads it there).
$EpubcheckJar = Join-Path $ToolsDir "epubcheck\epubcheck.jar"
if (-not (Test-Path $EpubcheckJar)) {
    $epubcheckSrc = @(
        (Join-Path $RepoRoot "tools\epubcheck"),
        (Join-Path $RepoRoot "tools-src\epubcheck")
    ) | Where-Object { Test-Path (Join-Path $_ "epubcheck.jar") } | Select-Object -First 1
    if ($epubcheckSrc) {
        Copy-Item $epubcheckSrc (Join-Path $ToolsDir "epubcheck") -Recurse -Force
        Write-Host "  Staged tools\epubcheck (EPUB checking)"
    } else {
        Write-Warning "EPUBCheck not found - EPUB talking books get ScanMaster's own check only. Run installer\stage-epubcheck.ps1 first."
    }
}

# ---------------------------------------------------------------------------
# 4b. Stage the Qt6 editor shim + Qt runtime alongside the app exe.
#     As of v2.22 the Qt backend is the default at runtime, so the
#     shim DLL and Qt6 runtime must ship inside app\ (which is the
#     directory scanmaster-qt-host's load_default() searches first).
# ---------------------------------------------------------------------------
Write-Host ""
Write-Host "--- [4b/5] Staging Qt6 shim + runtime ---" -ForegroundColor Yellow
$ShimSrc = Join-Path $TargetRelease "ScanMaster.Editor.QtHost.dll"
$ShimBuild = Join-Path $RepoRoot "native\qt_host\build\ScanMaster.Editor.QtHost.dll"
# The CMake output is the source of truth; target\release may hold a stale copy,
# so take whichever is newer (a stale shim lacks new exports and the app won't start).
if (-not (Test-Path $ShimSrc) -or
    ((Test-Path $ShimBuild) -and (Get-Item $ShimBuild).LastWriteTime -gt (Get-Item $ShimSrc).LastWriteTime)) {
    if (Test-Path $ShimBuild) { $ShimSrc = $ShimBuild }
}
if (Test-Path $ShimSrc) {
    Copy-Item $ShimSrc (Join-Path $AppDir "ScanMaster.Editor.QtHost.dll") -Force
    Write-Host "  Staged ScanMaster.Editor.QtHost.dll -> app\"

    $DeployScript = Join-Path $RepoRoot "native\qt_host\deploy_qt_runtime.ps1"
    if (Test-Path $DeployScript) {
        & $DeployScript -Target $AppDir -Release
        if ($LASTEXITCODE -ne 0) { throw "deploy_qt_runtime.ps1 failed." }
    } else {
        Write-Warning "deploy_qt_runtime.ps1 not found; Qt runtime DLLs NOT staged."
    }
} else {
    Write-Warning "ScanMaster.Editor.QtHost.dll not found; the Qt editor will not work in this build."
    Write-Warning "Build it first with: native\qt_host\build.ps1"
}

# ---------------------------------------------------------------------------
# 4c. The NVDA add-on for typeset equations, packed from nvda-addon\scanmaster-equations
#     into addons\ (Help > Install the NVDA Add-on for Equations opens it).
# ---------------------------------------------------------------------------
$AddonDir = Join-Path $DistPath "addons"
New-Item -ItemType Directory -Force -Path $AddonDir | Out-Null
& (Join-Path $RepoRoot "scripts\build-nvda-equation-addon.ps1") -Out (Join-Path $AddonDir "ScanMaster-equations.nvda-addon")
if (-not (Test-Path (Join-Path $AddonDir "ScanMaster-equations.nvda-addon"))) { throw "The NVDA add-on was not packed." }

# ---------------------------------------------------------------------------
# 5. Write or remove portable.marker to match -Portable - see that
#    parameter's own doc comment for the real bug this fixes.
# ---------------------------------------------------------------------------
$MarkerPath = Join-Path $DistPath "portable.marker"
if ($Portable) {
    Set-Content -Path $MarkerPath -Value "portable" -NoNewline
    Write-Host "  Wrote portable.marker (this build is for the ZIP distribution)" -ForegroundColor DarkGray
} elseif (Test-Path $MarkerPath) {
    Remove-Item $MarkerPath -Force
    Write-Host "  Removed stray portable.marker (this build feeds the installer)" -ForegroundColor DarkGray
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
