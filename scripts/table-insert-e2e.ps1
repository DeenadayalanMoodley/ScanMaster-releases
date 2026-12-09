<#
.SYNOPSIS
    Checks Insert > Table Rows and Columns in the built application.
.DESCRIPTION
    Runs an isolated copy of dist\ScanMaster-rust on a small web page with a table, runs the menu commands
    (posted WM_COMMAND to the copy's own window, no global keyboard or mouse input), saves, and checks the
    saved table, the grid size UI Automation reports, and what was said (from the log).
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
$dst = Join-Path $env:TEMP 'sm-table-e2e'
if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
New-Item -ItemType Directory $dst | Out-Null
Copy-Item "$Dist\app" "$dst\app" -Recurse
Set-Content "$dst\portable.marker" 'portable'
$doc = Join-Path $dst 'table.html'
Set-Content $doc '<html><body><table><thead><tr><th>Name</th><th>Age</th></tr></thead><tbody><tr><td>Ann</td><td>31</td></tr></tbody></table><p>after</p></body></html>' -Encoding utf8

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class TB {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EnumProc c, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int how);
  public static List<IntPtr> Kids(IntPtr parent) { var l = new List<IntPtr>(); EnumChildWindows(parent, (h, x) => { l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static string Cls(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
}
'@
$script:failed = 0
function Check([string]$name, [bool]$ok, [string]$detail = '') {
  if ($ok) { Write-Host "[ok]   $name" } else { $script:failed++; Write-Host "[fail] $name $detail" }
}
function Command([int]$id) { [TB]::PostMessage($main, 0x0111, [IntPtr]$id, [IntPtr]::Zero) | Out-Null; Start-Sleep -Milliseconds 1200 }
function Key([int]$vk) {
  [TB]::PostMessage($editor, 0x0100, [IntPtr]$vk, [IntPtr]1) | Out-Null
  [TB]::PostMessage($editor, 0x0101, [IntPtr]$vk, [IntPtr]0xC0000001L) | Out-Null
  Start-Sleep -Milliseconds 800
}
# "rows x columns" of the table the cursor is in, as UI Automation (so a screen reader) sees it.
function Grid-Size {
  $element = [System.Windows.Automation.AutomationElement]::FromHandle($editor)
  $pattern = $element.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
  $e = $pattern.GetSelection()[0].GetEnclosingElement()
  $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
  while ($e) {
    $grid = $null
    if ($e.TryGetCurrentPattern([System.Windows.Automation.GridPattern]::Pattern, [ref]$grid)) { return "$($grid.Current.RowCount)x$($grid.Current.ColumnCount)" }
    $e = $walker.GetParent($e)
  }
  return '(not in a table)'
}
function Saved { Command 1013; Start-Sleep -Seconds 1; return (Get-Content $doc -Raw) }
function Rows([string]$html) { return ([regex]::Matches($html, '<tr[\s>]')).Count }
function Cells([string]$html) { return ([regex]::Matches($html, '<t[dh][\s>]')).Count }

function Launch {
  $p = Start-Process "$dst\app\ScanMaster.exe" -ArgumentList "`"$doc`"" -PassThru
  # Hidden as soon as it appears, so that nothing typed meanwhile reaches the test copy.
  $child = $null
  for ($i = 0; $i -lt 200; $i++) {
    $child = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    if ($child) { break }
    Start-Sleep -Milliseconds 100
  }
  if (-not $child) { throw 'no app window' }
  $script:main = $child.MainWindowHandle
  [TB]::ShowWindow($script:main, 6) | Out-Null   # minimise first: that hands the keyboard to another window
  [TB]::ShowWindow($script:main, 0) | Out-Null
  Start-Sleep -Seconds 8
  $script:editor = [IntPtr]::Zero
  foreach ($k in [TB]::Kids($script:main)) { if ([TB]::Cls($k) -like 'Qt6*QWindowIcon') { $script:editor = $k; break } }
  if ($script:editor -eq [IntPtr]::Zero) { throw 'no editor window' }
  return $p
}

# A table with a title, a description and row headers: kept through opening and saving, and said.
$plainDoc = Get-Content $doc -Raw
Set-Content $doc '<html><body><table title="Who is how old" style="margin-left:auto;margin-right:auto" border="0"><caption>Ages</caption><colgroup><col style="width:144pt"/><col/></colgroup><thead><tr><th scope="col">Name</th><th scope="col">Age</th></tr></thead><tbody><tr><th scope="row">Ann</th><td style="background-color:#FFFFCC">31</td></tr></tbody></table><p>after</p></body></html>' -Encoding utf8
$proc = Launch
try {
  Key 0x27                        # Right: from the empty line above into the table
  Command 1380                    # Read Position in Table
  $html = Saved
  Check 'the title is kept' ($html -match '<caption>Ages</caption>') $html
  Check 'the description is kept' ($html -match 'title="Who is how old"') $html
  Check 'the first column is kept as row headers' ($html -match '<th scope="row"[^>]*>\s*<p>(<strong>)?Ann') $html
  Check 'the look is kept: centred, no borders, a column width and shading' ($html -match 'border="0"' -and $html -match 'margin-left:auto;margin-right:auto' -and $html -match '<col style="width:144pt"/>' -and $html -match 'background-color:#FFFFCC') $html
  Command 1471                    # Distribute Columns Evenly
  $html = Saved
  Check 'columns distributed: both have a width' (([regex]::Matches($html, '<col style="width:')).Count -eq 2) $html
  Command 1472                    # AutoFit to Contents
  Check 'autofit takes the widths off' (-not ((Saved) -match '<colgroup>'))
} finally {
  if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
  Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" } | Stop-Process -Force
}
Start-Sleep -Seconds 2
$said = (Get-ChildItem $dst -Recurse -Include scanmaster.log,scanmaster.old | ForEach-Object { Get-Content $_.FullName -Raw }) -join ' '
Check 'the title and description are said with the position' ($said -match 'WhereAmI: Table Ages\. Who is how old\. Row 1 of 2')
Check 'moving into the table says them' ($said -match 'Table Ages\. Who is how old\.')
Set-Content $doc $plainDoc -Encoding utf8
$proc = Launch
try {
  Command 1340                    # outside the table: says so, inserts nothing
  Key 0x27                        # Right: from the empty line above into the table
  Check 'cursor in a table that is still 2x2' ((Grid-Size) -eq '2x2') (Grid-Size)
  Command 1340                    # rows below
  Check 'row below: 3x2' ((Grid-Size) -eq '3x2') (Grid-Size)
  Command 1342                    # columns right
  Check 'column right: 3x3' ((Grid-Size) -eq '3x3') (Grid-Size)
  Command 1101                    # Undo
  Check 'one undo takes the column back' ((Grid-Size) -eq '3x2') (Grid-Size)
  Check 'Undo leaves the cursor in the table' ((Grid-Size) -ne '(not in a table)')
  Command 1339                    # rows above (cursor back in the new body row)
  Command 1341                    # columns left
  Check 'row above and column left: 4x3' ((Grid-Size) -eq '4x3') (Grid-Size)

  $html = Saved
  Check 'saved with 4 rows and 12 cells' ((Rows $html) -eq 4 -and (Cells $html) -eq 12) $html
  Check 'saved with one header row' ((Rows (($html -split '</thead>')[0])) -eq 1 -and $html -match '</thead>') $html
  1..4 | ForEach-Object { Command 1101 }
  Check 'undone to the start: 2x2, then not inserting outside the table' ((Grid-Size) -eq '2x2') (Grid-Size)
  Command 1343                    # cell, shift right: the full row needs one more column
  Check 'cell shifted right: 2x3' ((Grid-Size) -eq '2x3') (Grid-Size)
  Command 1101
  Command 1344                    # a header cell is not shifted down
  Check 'header cell not shifted down: 2x2' ((Grid-Size) -eq '2x2') (Grid-Size)
  # The cursor is in the header row's first cell. 1346 select row, 1348 select table, 1347 select column;
  # 1352 delete columns, 1351 delete rows, 1353 delete table, 1101 undo.
  Command 1346; Command 1347; Command 1348
  Check 'selecting leaves the table 2x2' ((Grid-Size) -eq '2x2') (Grid-Size)
  Command 1345; Command 1352      # select the cell, delete its column
  Check 'column deleted: 2x1' ((Grid-Size) -eq '2x1') (Grid-Size)
  Command 1101; Command 1351      # undo, delete the row
  Check 'row deleted: 1x2' ((Grid-Size) -eq '1x2') (Grid-Size)
  Command 1101; Command 1353      # undo, delete the table
  Check 'table deleted' ((Grid-Size) -eq '(not in a table)') (Grid-Size)
  Command 1101
  Check 'Undo brings the table back with the cursor in it: 2x2' ((Grid-Size) -eq '2x2') (Grid-Size)
  # Copy, cut and paste of rows: 1104 copy, 1105 paste (Ctrl+V), 1374 paste row below, 1378 cut rows.
  Command 1340                    # a new body row below the header (3x2), the cursor in it
  Command 1380                    # read the position (checked in the log)
  Command 1346; Command 1104      # select the row, copy it
  Command 1374                    # paste rows below
  Check 'paste row below: 4x2' ((Grid-Size) -eq '4x2') (Grid-Size)
  Command 1101
  Check 'one undo takes the pasted row back' ((Grid-Size) -eq '3x2') (Grid-Size)
  Command 1105                    # plain paste in the table: the copied row goes in as a row
  Check 'Ctrl+V of a copied row inserts a row: 4x2' ((Grid-Size) -eq '4x2') (Grid-Size)
  Command 1101
  Command 1378                    # cut the row the cursor is in
  Check 'cut row removes it: 2x2' ((Grid-Size) -eq '2x2') (Grid-Size)
  Command 1101
  Check 'one undo brings the cut row back' ((Grid-Size) -eq '3x2') (Grid-Size)
  Command 1467                    # read the row (checked in the log)
  Command 1455                    # split the table at the cursor's row: the cursor ends between the tables
  Check 'split table: the cursor is between the two tables' ((Grid-Size) -eq '(not in a table)') (Grid-Size)
  Command 1101
  Check 'one undo joins the tables: 3x2' ((Grid-Size) -eq '3x2') (Grid-Size)
  Command 1101                    # and the row inserted at the start: 2x2, the cursor in the header row
  # Merge, alignment: the cursor is back in the header's first cell, in a 2x2 table.
  Command 1346; Command 1354      # select the row the cursor is in, merge its cells
  $html = Saved
  Check 'merged cells are saved with a colspan' ($html -match 'colspan="2"') $html
  Command 1101                    # undo the merge
  Check 'one undo takes the merge back' (-not ((Saved) -match 'colspan'))
  Command 1346; Command 1354      # merge again; the cursor is in the merged cell
  Command 1360                    # align middle center
  $html = Saved
  Check 'merged and aligned: colspan, valign and text-align saved' ($html -match 'colspan="2"' -and $html -match 'valign="middle"' -and $html -match 'text-align:center') $html
  Stop-Process -Id $proc.Id -Force
  Start-Sleep -Seconds 2
  $proc = Launch
  Command 1340                    # outside the table: says so
  Key 0x27
  Check 'reopened: still a 2x2 table' ((Grid-Size) -eq '2x2') (Grid-Size)
  $html = Saved
  Check 'reopened: the merged cell and the alignment are still saved' ($html -match 'colspan="2"' -and $html -match 'valign="middle"') $html
} finally {
  if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
  Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" } | Stop-Process -Force
}
$log = Get-ChildItem $dst -Recurse -Filter scanmaster.log | Select-Object -First 1
if ($log) { $all = (Get-ChildItem $dst -Recurse -Include scanmaster.log,scanmaster.old | ForEach-Object { Get-Content $_.FullName -Raw }) -join ' '; Check 'the position is read out' ($all -match 'WhereAmI: Row 3 of 3, column 2 of 2, Age: blank'); Check 'the row is read out' ($all -match 'Read: Row \d of 3:'); Check 'the split is said' ($all -match 'SplitTable: Table split') }
if ($log) { Get-Content $log.FullName | Select-String 'Tables' | ForEach-Object { Write-Host ('  log: ' + $_.Line) } }
Write-Host "failed: $script:failed"
exit $script:failed
