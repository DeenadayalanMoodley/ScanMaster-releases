# Real Windows OCR (Windows.Media.Ocr) invocation via classic Windows
# PowerShell's own WinRT interop - see ocr_windows.py's top-level doc
# comment for why this exists instead of a plain Python WinRT binding.
#
# Must run under `powershell.exe` (Windows PowerShell 5.1), NOT `pwsh`
# (PowerShell 7) - live-confirmed only the former supports the
# `[TypeName, Assembly, ContentType = WindowsRuntime]` type-loading
# syntax this script depends on.

param(
    [Parameter(Mandatory = $true)] [string] $ImagePath,
    [Parameter(Mandatory = $true)] [string] $Language
)

$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Runtime.WindowsRuntime

# WinRT's IAsyncOperation<T> has no blocking .Wait()/.Result of its own;
# the documented PowerShell pattern (no native async/await here) is to
# reflect into System.WindowsRuntimeSystemExtensions.AsTask<T> to get a
# real .NET Task, then block on THAT.
$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
})[0]

function Await($WinRtTask, $ResultType) {
    $m = $asTaskGeneric.MakeGenericMethod($ResultType)
    $t = $m.Invoke($null, @($WinRtTask))
    $t.Wait(-1) | Out-Null
    $t.Result
}

$null = [Windows.Media.Ocr.OcrEngine, Windows.Media.Ocr, ContentType = WindowsRuntime]
$null = [Windows.Globalization.Language, Windows.Globalization, ContentType = WindowsRuntime]
$null = [Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Graphics.Imaging, ContentType = WindowsRuntime]
$null = [Windows.Graphics.Imaging.SoftwareBitmap, Windows.Graphics.Imaging, ContentType = WindowsRuntime]

$lang = New-Object Windows.Globalization.Language $Language
$engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($lang)
if (-not $engine) { $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages() }
if (-not $engine) {
    Write-Error "No OCR language pack available."
    exit 1
}

$file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync($ImagePath)) ([Windows.Storage.StorageFile])
$stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
$decoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
$bitmap = Await ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])

# Matches WindowsOcrEngine.cs / ocr_windows.rs exactly: the OCR engine
# only accepts this specific pixel format/alpha mode.
if ($bitmap.BitmapPixelFormat -ne [Windows.Graphics.Imaging.BitmapPixelFormat]::Bgra8 -or
    $bitmap.BitmapAlphaMode -ne [Windows.Graphics.Imaging.BitmapAlphaMode]::Premultiplied) {
    $bitmap = [Windows.Graphics.Imaging.SoftwareBitmap]::Convert(
        $bitmap,
        [Windows.Graphics.Imaging.BitmapPixelFormat]::Bgra8,
        [Windows.Graphics.Imaging.BitmapAlphaMode]::Premultiplied)
}

$result = Await ($engine.RecognizeAsync($bitmap)) ([Windows.Media.Ocr.OcrResult])

$lines = @()
$words = @()
foreach ($line in $result.Lines) {
    $lineWords = @()
    foreach ($word in $line.Words) {
        $r = $word.BoundingRect
        # WinRT's OcrWord has no confidence property at all - matches
        # the real, existing limitation already documented in the C#/
        # Rust originals, not something lost in this port.
        $words += [PSCustomObject]@{ text = $word.Text; x = $r.X; y = $r.Y; width = $r.Width; height = $r.Height }
        $lineWords += $word.Text
    }
    $lines += ($lineWords -join ' ')
}

[PSCustomObject]@{ text = ($lines -join "`n"); words = $words } | ConvertTo-Json -Depth 5 -Compress
