# Build ScanMaster's patched qwindows.dll (BookMaster's UIA patch +
# our heading/style additions).
#
# Reuses BookMaster's cached Qt SDK and source archive rather than
# re-downloading (BookMaster's prepare_sdk.py already fetched them).
#
# Output: qwindows_patch/bin/platforms/qwindows.dll
#         which native/qt_host/deploy_qt_runtime.ps1 overlays over
#         the stock plugin windeployqt copies.

[CmdletBinding()]
param(
    [string]$Qt6SdkDir = "D:\Projects\BookMaster\build\qt-sdk",
    [string]$UpstreamArchive = "D:\Projects\BookMaster\build\qtbase-src.tar.xz",
    [string]$VulkanHeadersDir = "D:\Projects\BookMaster\build\qt-native\Vulkan-Headers-1.4.309",
    [string]$BookMasterPatchDir = "D:\Projects\BookMaster\native\qt_uia",
    [switch]$ForceFreshSource
)

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $PSCommandPath
$scratchDir = Join-Path $here "build\qt-source"
$srcRoot = Join-Path $scratchDir "qtbase-everywhere-src-6.11.2"
$cmakeBuild = Join-Path $here "build\cmake"
$outPlugin = Join-Path $here "bin\platforms\qwindows.dll"

if (-not (Test-Path $Qt6SdkDir)) { throw "Qt SDK missing at $Qt6SdkDir - run BookMaster's prepare_sdk.py first." }
if (-not (Test-Path $UpstreamArchive)) { throw "Upstream archive missing at $UpstreamArchive - run BookMaster's prepare_sdk.py first." }
if (-not (Test-Path $VulkanHeadersDir)) { throw "Vulkan headers missing at $VulkanHeadersDir." }
if (-not (Test-Path $BookMasterPatchDir)) { throw "BookMaster patch dir missing at $BookMasterPatchDir." }

# Fresh source tree (removes any prior partial patch state).
if ($ForceFreshSource -and (Test-Path $scratchDir)) {
    Remove-Item -Recurse -Force $scratchDir
}
if (-not (Test-Path $srcRoot)) {
    New-Item -ItemType Directory -Force $scratchDir | Out-Null
    Write-Host "Extracting Qt source into $scratchDir..." -ForegroundColor Cyan
    $prefix = "qtbase-everywhere-src-6.11.2/"
    & tar -xf $UpstreamArchive -C $scratchDir `
        "$($prefix)src/plugins/platforms/windows" `
        "$($prefix)src/3rdparty/wintab" `
        "$($prefix)LICENSES"
    if ($LASTEXITCODE -ne 0) { throw "tar failed" }
}

# Apply BookMaster's patch, then ours. Both refuse to run twice, so
# we detect the ScanMaster marker to decide whether to skip both.
$markerFile = Join-Path $srcRoot "src\plugins\platforms\windows\uiautomation\scanmaster_formatting_p.h"
if (-not (Test-Path $markerFile)) {
    Write-Host "Applying BookMaster patch..." -ForegroundColor Cyan
    & python (Join-Path $BookMasterPatchDir "patch_qt.py") $srcRoot
    if ($LASTEXITCODE -ne 0) { throw "BookMaster patch failed" }

    Write-Host "Applying ScanMaster additive patch..." -ForegroundColor Cyan
    & python (Join-Path $here "patch_qt_scanmaster.py") $srcRoot
    if ($LASTEXITCODE -ne 0) { throw "ScanMaster patch failed" }
} else {
    Write-Host "Patches already applied (marker: $markerFile)" -ForegroundColor DarkGray
}

# Discover MSVC tools + bundled CMake/Ninja.
$vsRoot = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools"
$vcvars = Join-Path $vsRoot "VC\Auxiliary\Build\vcvars64.bat"
$cmakeExe = Join-Path $vsRoot "Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe"
$ninjaExe = Join-Path $vsRoot "Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja\ninja.exe"
foreach ($tool in @($vcvars, $cmakeExe, $ninjaExe)) {
    if (-not (Test-Path $tool)) { throw "Missing tool: $tool" }
}

New-Item -ItemType Directory -Force $cmakeBuild | Out-Null

$sdkP = ($Qt6SdkDir -replace '\\', '/')
$srcP = ($srcRoot -replace '\\', '/')
$vulkanP = "$VulkanHeadersDir/include" -replace '\\', '/'

$cfg = "call `"$vcvars`" && `"$cmakeExe`" -S `"$here`" -B `"$cmakeBuild`" -G Ninja " +
       "-DCMAKE_BUILD_TYPE=Release " +
       "-DCMAKE_MAKE_PROGRAM=`"$ninjaExe`" " +
       "-DCMAKE_PREFIX_PATH=`"$sdkP`" " +
       "-DQTBASE_SOURCE_DIR=`"$srcP`" " +
       "-DVulkan_INCLUDE_DIR=`"$vulkanP`""
cmd /c $cfg
if ($LASTEXITCODE -ne 0) { throw "cmake configure failed" }

$bld = "call `"$vcvars`" && `"$cmakeExe`" --build `"$cmakeBuild`" --parallel 4"
cmd /c $bld
if ($LASTEXITCODE -ne 0) { throw "plugin build failed" }

New-Item -ItemType Directory -Force (Split-Path -Parent $outPlugin) | Out-Null
Copy-Item -Force (Join-Path $cmakeBuild "qwindows.dll") $outPlugin
Write-Host ""
Write-Host "Built ScanMaster's patched qwindows.dll:" -ForegroundColor Green
Get-Item $outPlugin | Select-Object FullName, Length
