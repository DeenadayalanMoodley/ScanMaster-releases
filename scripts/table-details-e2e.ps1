<#
.SYNOPSIS
    A table's title, description, borders, widths, merges and shading survive Save As in the real app, in the
    formats that gained them (RTF, EPUB, Markdown, DAISY 3), and come back when the Markdown is opened again.
.DESCRIPTION
    Runs an isolated copy (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no global input).
    A web page with one table is opened in the real editor and saved in each format; the files are checked for
    what each format writes, then the Markdown is opened again and saved as a web page.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
Start-Scratch -Dist $Dist -Name 'sm-tabledetails'
Seed-Setting 'prefs.confirm_overwrite' '0'
$doc = Join-Path $script:work 'look.html'
Set-Content $doc '<html><head><title>Look</title></head><body><p>before</p><table border="0" title="Monthly sales by item" style="margin-left:auto;margin-right:auto"><caption>Sales and costs</caption><colgroup><col style="width:2in"/><col style="width:1in"/><col/></colgroup><thead><tr><th>Item</th><th>Jan</th><th>Feb</th></tr></thead><tbody><tr><td colspan="2">Wide cell</td><td style="background-color:#ffff00">Shaded</td></tr><tr><td>Ann</td><td>31</td><td>32</td></tr></tbody></table><p>after</p></body></html>' -Encoding utf8
$p = Open-App $doc
try {
  foreach ($t in @(@('md', 'o.md'), @('rtf', 'o.rtf'), @('epub', 'o.epub'), @('daisy3', 'd3\book.opf'))) {
    $path = Join-Path $script:work $t[1]
    New-Item -ItemType Directory -Force (Split-Path $path) | Out-Null
    if ($t[0] -eq 'daisy3') { Set-Content $path '<package><manifest><item media-type="application/x-dtbncx+xml"/></manifest></package>' }
    $null = Save-As-To $path 0
    Check "saved as $($t[0])" (Test-Path $path) ''
  }
} finally { Stop-App }

$md = Get-Content (Join-Path $script:work 'o.md') -Raw
Check 'Markdown: the look is a hidden comment before the table' ($md -match '<!-- scanmaster:table \{') $md
Check 'Markdown: title and description in it' ($md -match 'Sales and costs' -and $md -match 'Monthly sales by item') $md
Check 'Markdown: borders and merge in it' ($md -match '"noBorders":true' -and $md -match '"colSpan":2') $md

$rtf = Get-Content (Join-Path $script:work 'o.rtf') -Raw
Check 'RTF: title and description' ($rtf -match 'smtabletitle Sales and costs' -and $rtf -match 'smtabledesc Monthly sales by item') ''
Check 'RTF: no border words (the table has none)' (-not ($rtf -match 'clbrdr')) ''
Check 'RTF: shading' ($rtf -match 'clcbpat') ''

Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead((Join-Path $script:work 'o.epub'))
try {
  $text = ($zip.Entries | Where-Object { $_.FullName -match '\.x?html$' } | ForEach-Object { (New-Object IO.StreamReader($_.Open())).ReadToEnd() }) -join "`n"
  $css = ($zip.Entries | Where-Object { $_.FullName -match '\.css$' } | ForEach-Object { (New-Object IO.StreamReader($_.Open())).ReadToEnd() }) -join "`n"
} finally { $zip.Dispose() }
Check 'EPUB: the table says it has no borders' ($text -match '<table[^>]*class="no-borders"') ''
Check 'EPUB: the style sheet removes the borders' ($css -match 'table\.no-borders td') ''

$d3 = Get-Content (Join-Path $script:work 'd3\book.xml') -Raw
Check 'DAISY 3: no borders, widths and merge' ($d3 -match '<table[^>]*border="0"' -and $d3 -match '<colgroup>' -and $d3 -match 'colspan="2"') $d3

# Open the Markdown again and save it as a web page: the look has come back.
$out = Join-Path $script:work 'again.html'
$p = Open-App (Join-Path $script:work 'o.md')
try { $null = Save-As-To $out 0 } finally { Stop-App }
$h = Get-Content $out -Raw
Check 'reopened Markdown: caption' ($h -match '<caption>\s*Sales and costs') $h
Check 'reopened Markdown: description' ($h -match 'title="Monthly sales by item"') $h
Check 'reopened Markdown: no borders' ($h -match '<table[^>]*border="0"') $h
Check 'reopened Markdown: merged cell' ($h -match 'colspan="2"') $h
Write-Host "failed: $script:failed"
exit $script:failed
