# Real single-shot camera photo capture via WinRT's Windows.Media.Capture -
# see camera_capture.py's own top-level doc comment for the deliberate
# scope cut vs. the C# original (no continuous live preview - a single
# still photo captured directly on demand, matching camera_capture.rs's
# own already-documented, deliberate reasoning: this app is screen-
# reader-first, and a live low-frame-rate visual preview has no non-
# visual equivalent worth the extra native rendering code).
#
# Must run under classic `powershell.exe` (Windows PowerShell 5.1), not
# `pwsh` - same real, live-confirmed limitation as ocr_windows.ps1.

param(
    [Parameter(Mandatory = $true)] [string] $DeviceId,
    [Parameter(Mandatory = $true)] [string] $OutPath
)

$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Runtime.WindowsRuntime

$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
})[0]
$asTaskGenericWithProgress = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncAction'
})[0]

function Await($WinRtTask, $ResultType) {
    $m = $asTaskGeneric.MakeGenericMethod($ResultType)
    $t = $m.Invoke($null, @($WinRtTask))
    $t.Wait(-1) | Out-Null
    $t.Result
}

function AwaitAction($WinRtAction) {
    $t = $asTaskGenericWithProgress.Invoke($null, @($WinRtAction))
    $t.Wait(-1) | Out-Null
}

$null = [Windows.Media.Capture.MediaCapture, Windows.Media.Capture, ContentType = WindowsRuntime]
$null = [Windows.Media.Capture.MediaCaptureInitializationSettings, Windows.Media.Capture, ContentType = WindowsRuntime]
$null = [Windows.Media.Capture.StreamingCaptureMode, Windows.Media.Capture, ContentType = WindowsRuntime]
$null = [Windows.Media.Capture.PhotoCaptureSource, Windows.Media.Capture, ContentType = WindowsRuntime]
$null = [Windows.Media.MediaProperties.ImageEncodingProperties, Windows.Media.MediaProperties, ContentType = WindowsRuntime]
$null = [Windows.Storage.Streams.InMemoryRandomAccessStream, Windows.Storage.Streams, ContentType = WindowsRuntime]
$null = [Windows.Storage.Streams.DataReader, Windows.Storage.Streams, ContentType = WindowsRuntime]

$capture = New-Object Windows.Media.Capture.MediaCapture
$settings = New-Object Windows.Media.Capture.MediaCaptureInitializationSettings
$settings.VideoDeviceId = $DeviceId
$settings.StreamingCaptureMode = [Windows.Media.Capture.StreamingCaptureMode]::Video
$settings.PhotoCaptureSource = [Windows.Media.Capture.PhotoCaptureSource]::Auto

try {
    AwaitAction ($capture.InitializeAsync($settings))
} catch {
    Write-Error "camera init failed: $($_.Exception.Message)"
    exit 1
}

$jpeg = [Windows.Media.MediaProperties.ImageEncodingProperties]::CreateJpeg()
$stream = New-Object Windows.Storage.Streams.InMemoryRandomAccessStream

try {
    AwaitAction ($capture.CapturePhotoToStreamAsync($jpeg, $stream))
} catch {
    Write-Error "capture failed: $($_.Exception.Message)"
    exit 1
}

$stream.Seek(0)
$size = [uint32]$stream.Size
if ($size -eq 0) {
    Write-Error "capture produced 0 bytes"
    exit 1
}

$reader = [Windows.Storage.Streams.DataReader]::CreateDataReader($stream)
Await ($reader.LoadAsync($size)) ([uint32]) | Out-Null
$bytes = New-Object byte[] $size
$reader.ReadBytes($bytes)

[System.IO.File]::WriteAllBytes($OutPath, $bytes)
