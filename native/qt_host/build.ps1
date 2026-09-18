# Build the ScanMaster.Editor.QtHost shim + spike executable.
# Requires: MSVC 2022 x64 Build Tools + CMake + Ninja on PATH.
# Uses the BookMaster-built Qt 6.11.2 SDK by default.

[CmdletBinding()]
param(
    [string]$Qt6SdkDir = "D:\Projects\BookMaster\build\qt-sdk",
    [string]$BuildDir = "build",
    [ValidateSet('Debug','Release','RelWithDebInfo')]
    [string]$Config = 'RelWithDebInfo'
)

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $PSCommandPath
Push-Location $here
try {
    if (-not (Test-Path $Qt6SdkDir)) {
        throw "Qt6 SDK not found at $Qt6SdkDir. Point -Qt6SdkDir at a Qt 6.11.2 install."
    }

    $out = Join-Path $here $BuildDir
    New-Item -ItemType Directory -Force -Path $out | Out-Null

    # Discover MSVC 2022 BuildTools bundled CMake/Ninja if not on PATH.
    $vsRoot = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools"
    $vcvars = Join-Path $vsRoot "VC\Auxiliary\Build\vcvars64.bat"
    $cmakeExe = Join-Path $vsRoot "Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe"
    $ninjaExe = Join-Path $vsRoot "Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja\ninja.exe"
    if (-not (Test-Path $vcvars))   { throw "vcvars64.bat missing at $vcvars" }
    if (-not (Test-Path $cmakeExe)) { throw "cmake.exe missing at $cmakeExe" }

    $cmakeDir = Split-Path -Parent $cmakeExe
    $ninjaDir = Split-Path -Parent $ninjaExe
    $env:PATH = "$cmakeDir;$ninjaDir;$env:PATH"

    # Run configure+build inside a vcvars64 environment. cmd /c is the
    # cleanest way to inherit MSVC env vars.
    $cfg = "call `"$vcvars`" && `"$cmakeExe`" -S `"$here`" -B `"$out`" -G Ninja -DCMAKE_BUILD_TYPE=$Config `"-DCMAKE_MAKE_PROGRAM=$ninjaExe`" `"-DQT6_SDK_DIR=$Qt6SdkDir`""
    cmd /c $cfg
    if ($LASTEXITCODE -ne 0) { throw "cmake configure failed" }

    $bld = "call `"$vcvars`" && `"$cmakeExe`" --build `"$out`" --config $Config"
    cmd /c $bld
    if ($LASTEXITCODE -ne 0) { throw "cmake build failed" }

    Write-Host ""
    Write-Host "Built:" -ForegroundColor Green
    Get-ChildItem $out -Filter "*.dll" -Recurse | Select-Object -ExpandProperty FullName
    Get-ChildItem $out -Filter "qt_host_spike.exe" -Recurse | Select-Object -ExpandProperty FullName
}
finally {
    Pop-Location
}
