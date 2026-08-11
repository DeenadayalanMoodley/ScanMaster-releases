# stage-dtwain.ps1
# Pre-downloads DTWAIN DLLs into dist\ScanMaster\tools\dtwain\ so the Inno Setup
# installer can ship them. Wrapper around installer\stage-dtwain\Program.cs.
#
# Usage:
#   .\installer\stage-dtwain.ps1

$ErrorActionPreference = 'Stop'
$repo  = Resolve-Path (Join-Path $PSScriptRoot '..')
$dest  = Join-Path $repo 'dist\ScanMaster\tools\dtwain'
$proj  = Join-Path $PSScriptRoot 'stage-dtwain'

New-Item -ItemType Directory -Path $dest -Force | Out-Null
Write-Host "Destination: $dest"

dotnet run --project $proj -c Release -- "$dest"
if ($LASTEXITCODE -ne 0) {
    Write-Warning "One or more DTWAIN DLL downloads failed (exit $LASTEXITCODE)."
}
Write-Host "`nDone."
