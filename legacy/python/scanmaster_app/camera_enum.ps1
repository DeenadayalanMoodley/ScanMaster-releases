# Real camera device enumeration via WinRT's Windows.Devices.Enumeration -
# see camera_capture.py's own top-level doc comment for why PowerShell's
# WinRT interop is used here instead of a Python WinRT binding (same
# constraint, same fix, as ocr_windows.ps1).
#
# Must run under classic `powershell.exe` (Windows PowerShell 5.1), not
# `pwsh` - same real, live-confirmed limitation as ocr_windows.ps1.

$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Runtime.WindowsRuntime

$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
})[0]

function Await($WinRtTask, $ResultType) {
    $m = $asTaskGeneric.MakeGenericMethod($ResultType)
    $t = $m.Invoke($null, @($WinRtTask))
    $t.Wait(-1) | Out-Null
    $t.Result
}

$null = [Windows.Devices.Enumeration.DeviceInformation, Windows.Devices.Enumeration, ContentType = WindowsRuntime]
$null = [Windows.Devices.Enumeration.DeviceClass, Windows.Devices.Enumeration, ContentType = WindowsRuntime]

$devices = Await ([Windows.Devices.Enumeration.DeviceInformation]::FindAllAsync(
    [Windows.Devices.Enumeration.DeviceClass]::VideoCapture)) ([Windows.Devices.Enumeration.DeviceInformationCollection])

$result = @()
foreach ($d in $devices) {
    $result += [PSCustomObject]@{ id = $d.Id; name = $d.Name }
}

# Real, live-confirmed quirk (classic powershell.exe/5.1, no -AsArray
# support): ConvertTo-Json silently unwraps a single-element array into
# a bare object instead of a 1-element JSON array - handled explicitly
# rather than assumed away, matching this project's own established
# discipline of verifying serialization quirks live.
if ($result.Count -eq 0) {
    Write-Output "[]"
} elseif ($result.Count -eq 1) {
    Write-Output ("[" + ($result | ConvertTo-Json -Compress) + "]")
} else {
    $result | ConvertTo-Json -Compress
}
