#!/usr/bin/env pwsh
<#
.SYNOPSIS
    Emit pinned SHA-256 hashes for the Supertonic model files.

.DESCRIPTION
    Queries the Hugging Face model-tree API for the Supertonic repo and prints,
    for each LFS-tracked file, the content SHA-256 that Hugging Face stores as the
    blob OID. This does NOT download the files (~415 MB) — it reads metadata only.

    Paste the emitted block into SupertonicModelDownloader.ExpectedSha256 so that
    every future download is verified against a hash captured here, out-of-band
    from the live download. Re-run after intentionally updating the models.

.PARAMETER Repo
    Hugging Face repo id. Default: Supertone/supertonic-3 (matches BaseUrl in
    SupertonicModelDownloader.cs).

.PARAMETER Ref
    Git ref / branch. Default: main.

.EXAMPLE
    pwsh scripts/pin-supertonic-hashes.ps1 | clip
#>
param(
    [string]$Repo = "Supertone/supertonic-3",
    [string]$Ref  = "main"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$api = "https://huggingface.co/api/models/$Repo/tree/$Ref" + "?recursive=true"
Write-Host "Querying $api ..." -ForegroundColor Cyan

$entries = Invoke-RestMethod -Uri $api -Headers @{ "User-Agent" = "ScanMaster-pin" }

# Only the files SupertonicModelDownloader actually fetches.
$wanted = @(
    "onnx/duration_predictor.onnx", "onnx/text_encoder.onnx",
    "onnx/vector_estimator.onnx",   "onnx/vocoder.onnx",
    "onnx/tts.json",                "onnx/unicode_indexer.json"
) + (1..5 | ForEach-Object { "voice_styles/M$_.json" }) `
  + (1..5 | ForEach-Object { "voice_styles/F$_.json" })

$lines = [System.Collections.Generic.List[string]]::new()
foreach ($path in $wanted) {
    $e = $entries | Where-Object { $_.type -eq "file" -and $_.path -eq $path } | Select-Object -First 1
    if ($null -eq $e) { Write-Warning "Not found in repo tree: $path"; continue }

    # LFS files carry the content sha256 in lfs.oid; small non-LFS files do not,
    # so fall back to a note that they are verified by size/ETag only.
    $oid = $null
    if ($e.PSObject.Properties.Name -contains "lfs" -and $e.lfs) { $oid = $e.lfs.oid }
    if ($oid) {
        $lines.Add(('        ["{0}"] = "{1}",' -f $path, $oid))
    } else {
        Write-Warning "No LFS sha256 for $path (small/non-LFS file; left unpinned)"
    }
}

Write-Host ""
Write-Host "// Paste into SupertonicModelDownloader.ExpectedSha256:" -ForegroundColor Green
$lines | ForEach-Object { Write-Output $_ }
