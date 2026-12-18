<#
.SYNOPSIS
    Runs every Table command (beyond what table-insert-e2e.ps1 covers) in the real app on one table,
    then saves the table in each format and opens it again. Prints what the app said for each.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
Start-Scratch -Dist $Dist -Name 'sm-tables'
Seed-Setting 'prefs.confirm_overwrite' '0'
$w = $script:work
$doc = Join-Path $w 'grid.html'
Set-Content $doc '<html><body><table><thead><tr><th>Item</th><th>Qty</th><th>Price</th></tr></thead><tbody><tr><td>b</td><td>3</td><td>5</td></tr><tr><td>a</td><td>1</td><td>7</td></tr><tr><td>c</td><td>2</td><td>9</td></tr><tr><td>Total</td><td></td><td></td></tr></tbody></table><p>after</p></body></html>' -Encoding utf8
function Saved { Save-Now; return (Get-Content $doc -Raw) }
function Table-Rows([string]$html) {
  $rows = foreach ($r in [regex]::Matches($html, '<tr[\s>].*?</tr>', 'Singleline')) {
    (([regex]::Matches($r.Value, '<t[dh][^>]*>(.*?)</t[dh]>', 'Singleline') | ForEach-Object { ($_.Groups[1].Value -replace '<[^>]+>', '').Trim() }) -join '|')
  }
  return ($rows -join ' / ')
}
function Say-Where { Run-Command 1380 600 }
$p = Open-App $doc
try {
  Send-Key 0x27; Start-Sleep 2                   # Right: into the table
  Check 'in a 5x3 table' ((Grid-Size) -eq '5x3') (Grid-Size)
  Say-Where; Run-Command 1467 600; Run-Command 1468 600         # position, read row, read column
  Send-Key 0x28                                  # Down: the cell 'b'
  Run-Command 1380 600
  # Sort: default (this column, ascending text)
  $f = Run-Form 1368 @(); Write-Host "       form: $f"
  Check 'sort ascending by item' ((Table-Rows (Saved)) -like 'Item|Qty|Price / a|1|7 / b|3|5 / c|2|9 / Total||') (Table-Rows (Saved))
  Run-Command 1101
  Check 'one undo of the sort' ((Table-Rows (Saved)) -like 'Item|Qty|Price / b|3|5 / a|1|7 / c|2|9 / Total||') (Table-Rows (Saved))
  $null = Run-Form 1368 @(2, 1, 1)             # column 2, descending, number
  $r = Table-Rows (Saved); Write-Host "       sorted by Qty descending as numbers: $r"
  Check 'numeric descending: 3 before 2 before 1' ($r -match '3\|5 / c\|2\|9 / a\|1\|7') $r
  Run-Command 1101
  # Move rows
  Run-Command 1370                              # move down
  $r = Table-Rows (Saved); Check 'move row down' ($r -like 'Item|Qty|Price / a|1|7 / b|3|5 / c|2|9*') $r
  Run-Command 1369                              # move up
  $r = Table-Rows (Saved); Check 'move row up' ($r -like 'Item|Qty|Price / b|3|5 / a|1|7 / c|2|9*') $r
  # Go to cell: the Total row, Qty
  $f = Run-Form 1450 @(5, 2); Write-Host "       form: $f"
  Say-Where
  Run-Command 1371                              # sum of cells above
  Send-Key 0x09
  Run-Command 1371
  $r = Table-Rows (Saved); Check 'sums above: 6 and 21' ($r -like '*Total|6|21') $r
  Run-Command 1101
  # A wrong number in a form is said, not quietly replaced
  Run-Command 1450 300
  $f = Wait-Dialog 10
  Form-Fill-Raw $f @('99', '1')
  $m = Wait-Dialog 5 'Check the number'
  Check 'Go to Cell with row 99 says what is wrong' ($m -ne [IntPtr]::Zero)
  if ($m -ne [IntPtr]::Zero) { Write-Host ("       said: " + ((([TB]::Kids($m) | Where-Object { [TB]::Cls($_) -eq 'Static' } | ForEach-Object { [TB]::Txt($_) }) -join ' '))); [TB]::PostMessage($m, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null; Start-Sleep -Milliseconds 800 }
  Check 'the form stayed open' ((Wait-Dialog 2 'Go to Cell') -ne [IntPtr]::Zero)
  Form-Fill $f @(2, 2)
  $null = Run-Form 1450 @(2, 3); Run-Command 1465 600; Run-Command 1466 600     # fill down, fill right
  Write-Host "       after fills: $(Table-Rows (Saved))"
  foreach ($c in 1451,1452,1453,1454) { Run-Command $c 500; Run-Command 1380 400 }
  # Header row, first column, to text and back
  $null = Run-Form 1450 @(1, 1)
  Run-Command 1365; $h = Saved; Check 'header row toggled off' (-not ($h -match '<thead>')) $h
  Run-Command 1365; $h = Saved; Check 'header row toggled on' ($h -match '<thead>') $h
  Run-Command 1381; $h = Saved; Write-Host "       first column header: $([regex]::Matches($h,'<th scope=.row.').Count) row header cells"
  Run-Command 1381
  $null = Run-Form 1366 @(0); Start-Sleep 2; Check 'table to text leaves the table' ((Grid-Size) -eq '(not in a table)') (Grid-Size)
  Run-Command 1101; Check 'undo brings the table back' ((Grid-Size) -ne '(not in a table)') (Grid-Size)
  # Alignment, widths, look, properties
  foreach ($c in 1356..1364) { Run-Command $c 500 }
  $h = Saved; Check 'cell alignment saved' ($h -match 'valign="bottom"' -and $h -match 'text-align:right') $h
  $null = Run-Form 1470 @(100); $null = Run-Form 1473 @(1); $null = Run-Form 1474 @(0); $null = Run-Form 1475 @(1)
  Run-Command 1471; Run-Command 1472
  $f = Run-Form 1469 @('Orders', 'Items bought and their cost', 1, 1, 1, 0); Write-Host "       form: $f"
  $h = Saved
  Check 'properties kept' ($h -match '<caption>Orders</caption>' -and $h -match 'Items bought and their cost') $h
  Run-Command 1455; Run-Command 1101              # split table and undo
  Run-Command 1343; Run-Command 1101              # a cell shifted right and back
  Run-Command 1354; Run-Command 1355 600; $null = 1   # merge / split cell (split opens a form)
  Get-Process ScanMaster | Where-Object { $_.Path -like "$script:dst*" } | Out-Null
  foreach ($e in 'docx','odt','rtf','epub','smdx','md') { $null = Save-As-To (Join-Path $w "grid.$e") 0 }
} finally { Stop-App }
$said = Said
Check 'turning the header row off says so (not "Not in a table")' ($said -match 'HeaderRow: Header row off\.')
Write-Host '---- what the app said (Tables):'
($said -split "`n") | Where-Object { $_ -match '\[Tables\]' } | ForEach-Object { Write-Host ('  ' + ($_ -replace '^\S+ \S+\s+INF\s+', '')) }
Write-Host '---- warnings/errors:'
($said -split "`n") | Where-Object { $_ -match 'WRN|ERR|panic' } | Select-Object -First 20 | ForEach-Object { Write-Host "  $_" }
# Reopen every saved copy
foreach ($e in 'docx','odt','rtf','epub','smdx') {
  $f = Join-Path $w "grid.$e"
  if (-not (Test-Path $f)) { Check "table saved as $e" $false 'missing'; continue }
  $out = Join-Path $w "grid-$e.html"
  $null = Open-App $f
  try { $g = ''; Send-Key 0x27; $g = Grid-Size; $null = Save-As-To $out 0 } finally { Stop-App }
  $h = if (Test-Path $out) { Get-Content $out -Raw } else { '' }
  Check "$e reopened: a table with its title and header" ($h -match 'Orders' -and $h -match '<th[ >]') (Table-Rows $h)
  Write-Host "       $e reopened as $g : $(Table-Rows $h)"
}
Write-Host "failed: $script:failed"
exit $script:failed
