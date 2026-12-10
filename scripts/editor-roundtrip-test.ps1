# Open-then-save through the real Qt editor: builds the app's test program, puts it
# beside the freshly built editor shim and Qt, and runs the live round-trip test.
# The test's window is never shown. Build the shim first: native\qt_host\build.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$home_ = Join-Path $root 'rust\target\debug\examples'   # already holds Qt for the exerciser
Copy-Item (Join-Path $root 'native\qt_host\build\ScanMaster.Editor.QtHost.dll') $home_ -Force
Push-Location (Join-Path $root 'rust')
try {
    $built = cargo test -p scanmaster-app --no-run --message-format=json 2>$null |
        ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.reason -eq 'compiler-artifact' -and $_.profile.test -and $_.executable }
    $exe = ($built | Select-Object -Last 1).executable
    if (-not $exe) { throw 'the test program did not build' }
} finally { Pop-Location }
$copy = Join-Path $home_ 'editor-roundtrip-test.exe'
Copy-Item $exe $copy -Force
& $copy live_editor_roundtrip --ignored --test-threads=1
exit $LASTEXITCODE
