param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$src = Join-Path (Split-Path -Parent $PSScriptRoot) 'nvda-addon\scanmaster-equations'
$tmp = Join-Path $env:TEMP 'sm-nvda-addon.zip'
if (Test-Path $tmp) { Remove-Item $tmp }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::Open($tmp, 'Create')
Get-ChildItem $src -Recurse -File | Where-Object { $_.FullName -notmatch '__pycache__' } | ForEach-Object {
  $name = $_.FullName.Substring($src.Length + 1).Replace('\', '/')
  [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $_.FullName, $name)
}
$zip.Dispose()
Copy-Item $tmp $Out -Force
"Built $Out"
