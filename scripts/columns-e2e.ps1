<#
.SYNOPSIS
    PaddleOCR in the built application reads a page printed in two columns one column at a time.
.DESCRIPTION
    Runs an isolated copy (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no global keyboard or
    mouse input). The page is drawn here and reaches the app through the watched photo folder. The PaddleOCR English
    models must already be downloaded, or the run needs the network.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
Add-Type -AssemblyName System.Drawing

$left = 'Rivers carry fresh water down to the sea', 'and the sun lifts it again as vapour that', 'gathers into clouds above the warm ocean',
        'until the wind pushes them over the land', 'where they rise and cool against the hills'
$right = 'Bakers begin their work long before dawn', 'mixing flour and water with a little salt', 'then leaving the dough to rest and to rise',
         'before shaping loaves for the hot ovens so', 'that fresh bread is ready when shops open'
function Draw([string]$path) {
  $b = New-Object System.Drawing.Bitmap 2000, 900
  $g = [System.Drawing.Graphics]::FromImage($b)
  $g.Clear([System.Drawing.Color]::White)
  $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAlias
  $big = New-Object System.Drawing.Font 'Arial', 34
  $f = New-Object System.Drawing.Font 'Arial', 26
  $g.DrawString('Two short accounts of ordinary things that happen every single day', $big, [System.Drawing.Brushes]::Black, 120, 70)
  for ($i = 0; $i -lt $left.Count; $i++) {
    $g.DrawString($left[$i], $f, [System.Drawing.Brushes]::Black, 100, 220 + $i * 70)
    $g.DrawString($right[$i], $f, [System.Drawing.Brushes]::Black, 1080, 220 + $i * 70)
  }
  $b.Save($path, [System.Drawing.Imaging.ImageFormat]::Png); $g.Dispose(); $b.Dispose()
}

Start-Scratch -Dist $Dist -Name 'sm-columns'
$photos = Join-Path $script:work 'photos'
New-Item -ItemType Directory $photos | Out-Null
$page = Join-Path $script:work 'start.html'
Set-Content $page '<html><body><p>My first page.</p></body></html>' -Encoding utf8
Seed-Setting 'prefs.scan_ocr_engine' 'PaddleOCR'
Seed-Setting 'prefs.photo_folder' $photos
Seed-Setting 'prefs.photo_folder_watch' '1'

try {
  Open-App $page | Out-Null
  Start-Sleep -Seconds 5
  $drawn = Join-Path $script:work 'columns.png'
  Draw $drawn
  Copy-Item $drawn (Join-Path $photos 'columns.png')
  for ($i = 0; $i -lt 90 -and (Said) -notmatch 'New photo added as page 2'; $i++) { Start-Sleep -Milliseconds 500 }
  Check 'the picture is added as a page' ((Said) -match 'New photo added as page 2')
  Start-Sleep -Seconds 1
  $text = (Editor-Text) -replace '\s+', ' '
  $at = { param($words) $text.IndexOf($words) }
  Check 'the heading comes first' ((& $at 'ordinary things') -ge 0 -and (& $at 'ordinary things') -lt (& $at 'Rivers carry')) $text
  Check 'the left column is read to its end' ((& $at 'against the hills') -gt (& $at 'Rivers carry')) $text
  Check 'the right column comes after the whole left one' ((& $at 'Bakers begin') -gt (& $at 'against the hills')) $text
  Check 'the right column is read to its end' ((& $at 'when shops open') -gt (& $at 'Bakers begin')) $text
  Check 'PaddleOCR did the reading' ((Said) -notmatch 'PaddleOCR.*(failed|not installed)') (Said)
}
finally { Stop-App }
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 }
Write-Host 'All column checks passed.'
