# Copies Qt6 runtime DLLs alongside a built binary using windeployqt.
# Run after building the shim / spike / example.

[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)]
    [string]$Target,   # path to the exe (or dir containing it)
    [string]$Qt6SdkDir = "D:\Projects\BookMaster\build\qt-sdk",
    # Prefer ScanMaster's own patched qwindows.dll (BookMaster's
    # attribute enrichment plus our heading-level/style-name
    # extensions), falling back to BookMaster's plain build if
    # ScanMaster's has not been produced yet. The plugin is what
    # surfaces QTextEdit's formatting attributes (font, weight,
    # colors, alignment, super/subscript, and - in our build -
    # style name / heading label) to NVDA's UIA formatting query.
    [string]$PatchedQwindows = $(if (Test-Path "$PSScriptRoot\qwindows_patch\bin\platforms\qwindows.dll") {
        "$PSScriptRoot\qwindows_patch\bin\platforms\qwindows.dll"
    } else {
        "D:\Projects\BookMaster\native\qt_uia\bin\platforms\qwindows.dll"
    }),
    [switch]$Release,
    [switch]$SkipPatched
)

$ErrorActionPreference = 'Stop'

$deploy = Join-Path $Qt6SdkDir "bin\windeployqt.exe"
if (-not (Test-Path $deploy)) { throw "windeployqt.exe missing at $deploy" }

if (Test-Path $Target -PathType Container) {
    # Directory: deploy against the shim DLL (which is what actually
    # links Qt). The host exe dynamically loads the shim via
    # libloading, so windeployqt can't find any Qt imports in the exe
    # itself and refuses ("does not seem to be a Qt executable").
    $bins = @(Get-ChildItem $Target -Filter ScanMaster.Editor.QtHost.dll)
    if ($bins.Count -eq 0) {
        # Fallback: any exe in the dir (spike/harness builds).
        $bins = @(Get-ChildItem $Target -Filter *.exe)
    }
} else {
    $bins = @(Get-Item $Target)
}

foreach ($b in $bins) {
    $args = @(
        "--no-translations",
        "--no-system-d3d-compiler",
        "--no-opengl-sw",
        "--no-quick-import"
    )
    if ($Release) { $args += "--release" }
    $args += $b.FullName
    Write-Host "Deploying Qt runtime for $($b.FullName)" -ForegroundColor Cyan
    & $deploy @args
    if ($LASTEXITCODE -ne 0) { throw "windeployqt failed for $($b.FullName)" }
}


# Overlay BookMaster's patched qwindows.dll last so it wins over the
# stock plugin windeployqt just copied.
if (-not $SkipPatched) {
    if (Test-Path $PatchedQwindows) {
        # Resolve the runtime directory each deployed binary lives in.
        $runtimeDirs = $bins | ForEach-Object { Split-Path -Parent $_.FullName } | Sort-Object -Unique
        foreach ($dir in $runtimeDirs) {
            $target = Join-Path $dir "platforms\qwindows.dll"
            if (Test-Path (Split-Path -Parent $target)) {
                Copy-Item $PatchedQwindows $target -Force
                Write-Host "Overlaid patched qwindows.dll -> $target" -ForegroundColor Yellow
            }
        }
    } else {
        Write-Warning "Patched qwindows.dll not found at $PatchedQwindows - shipping stock plugin only."
    }
}

Write-Host "Done." -ForegroundColor Green
