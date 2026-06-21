# stage-paddle-models.ps1
# Pre-downloads all PaddleOCR language models into
# dist\ScanMaster\tools\paddleocr\models\ so the Inno Setup installer can
# ship them. Wrapper around installer\stage-paddle-models\Program.cs.
#
# Usage:
#   .\installer\stage-paddle-models.ps1

$ErrorActionPreference = 'Stop'
$repo  = Resolve-Path (Join-Path $PSScriptRoot '..')
$dest  = Join-Path $repo 'dist\ScanMaster\tools\paddleocr\models'
$proj  = Join-Path $PSScriptRoot 'stage-paddle-models'

New-Item -ItemType Directory -Path $dest -Force | Out-Null
Write-Host "Destination: $dest"

dotnet run --project $proj -c Release -- "$dest"
if ($LASTEXITCODE -ne 0) {
    Write-Warning "One or more model downloads failed (exit $LASTEXITCODE)."
}
Write-Host "`nDone."
