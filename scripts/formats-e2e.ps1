<#
.SYNOPSIS
    Saves one rich document to every format through the real app (Save As), opens each saved file again
    in the real app, saves that as HTML and checks the headings, emphasis, link, lists and table survived.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
Start-Scratch -Dist $Dist -Name 'sm-formats'
Seed-Setting 'prefs.confirm_overwrite' '0'
$doc = Join-Path $script:work 'rich.html'
Set-Content $doc '<html><head><title>Rich</title></head><body><h1>Heading One</h1><p>Plain <b>bold</b> <i>italic</i> <a href="https://example.com/x">a link</a>.</p><ul><li>apple<ul><li>nested</li></ul></li><li>pear</li></ul><ol><li>first</li><li>second</li></ol><table><thead><tr><th>Name</th><th>Age</th></tr></thead><tbody><tr><td>Ann</td><td>31</td></tr></tbody></table><p>end</p></body></html>' -Encoding utf8
# name, relative path of the file, filter index (0 = by extension)
$targets = @(
  @('smdx', 'o.smdx', 0), @('txt', 'o.txt', 0), @('rtf', 'o.rtf', 0), @('html', 'o.html', 0), @('md', 'o.md', 0),
  @('docx', 'o.docx', 0), @('epub', 'o.epub', 0), @('odt', 'o.odt', 0), @('pdf', 'o.pdf', 0),
  @('daisy3', 'd3\book.opf', 0), @('nimas', 'nm\book.opf', 0), @('daisy202', 'd2\x\ncc.html', 0)
)
# A DAISY 3 book is told from NIMAS by the file already there (a navigation file), so one is planted.
New-Item -ItemType Directory -Force (Join-Path $script:work 'd3') | Out-Null
Set-Content (Join-Path $script:work 'd3\book.opf') '<package><manifest><item media-type="application/x-dtbncx+xml"/></manifest></package>'
$p = Open-App $doc
try {
  foreach ($t in $targets) {
    $path = Join-Path $script:work $t[1]
    New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null
    $r = Save-As-To $path $t[2]
    $made = Get-ChildItem (Split-Path $path) -Recurse -File -ErrorAction SilentlyContinue
    Check "saved as $($t[0])" ($made.Count -gt 0) ''
    Write-Host ("       " + (($made | ForEach-Object { "$($_.Name)=$($_.Length)" }) -join ', '))
  }
} finally { Stop-App }
$said = Said
Write-Host "---- log after saving:"; ($said -split "`n") | Where-Object { $_ -match 'WRN|ERR|rror|fail|Save' } | Select-Object -Last 30
# Reopen each saved file, save as HTML, check.
$openable = @(@('smdx','o.smdx'),@('rtf','o.rtf'),@('html','o.html'),@('md','o.md'),@('docx','o.docx'),@('epub','o.epub'),@('odt','o.odt'),@('daisy3','d3\book.opf'),@('nimas','nm\book.opf'),@('daisy202','d2\x\ncc.html'))
foreach ($t in $openable) {
  $path = Join-Path $script:work $t[1]
  if (-not (Test-Path $path)) { Check "reopen $($t[0])" $false 'file missing'; continue }
  $out = Join-Path $script:work ("again-" + $t[0] + '.html')
  $p = Open-App $path
  try { $null = Save-As-To $out 0 } finally { Stop-App }
  if (-not (Test-Path $out)) { Check "reopen $($t[0])" $false 'no html written'; continue }
  $h = Get-Content $out -Raw
  Check "$($t[0]): heading" ($h -match '<h1[^>]*>\s*(<[^>]+>)*Heading One') $h
  Check "$($t[0]): bold" ($h -match '<(strong|b)[ >][^<]*bold' -or $h -match 'font-weight:\s*(bold|700)[^>]*>\s*bold') $h
  Check "$($t[0]): italic" ($h -match '<(em|i)[ >][^<]*italic' -or $h -match 'font-style:\s*italic[^>]*>\s*italic') $h
  Check "$($t[0]): link" ($h -match 'href="https://example.com/x"') $h
  Check "$($t[0]): bullets and nested" ((([regex]::Matches($h, '<ul')).Count -ge 2) -and $h -match 'nested') $h
  Check "$($t[0]): numbered" ($h -match '<ol' -and $h -match 'second') $h
  Check "$($t[0]): table with header and cell" ($h -match '<th[ >]' -and $h -match 'Ann' -and $h -match '31') $h
}
Write-Host "failed: $script:failed"
exit $script:failed
