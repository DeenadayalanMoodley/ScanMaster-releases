<#
.SYNOPSIS
    Checks File > Library > Browse: categories load, a search works, a book's description appears, Download saves
    it into the library folder, Preview opens a sample as a new tab.
.DESCRIPTION
    Runs an isolated portable copy of dist\ScanMaster-rust (never your own install). Needs an internet connection
    (Project Gutenberg). Uses posted messages to specific windows only (no global keyboard or mouse input).
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
$dst = Join-Path $env:TEMP 'sm-library-e2e'
if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
New-Item -ItemType Directory $dst | Out-Null
Copy-Item "$Dist\ScanMaster.exe", "$Dist\ScanMaster.UpdateHelper.exe" $dst
Copy-Item "$Dist\app" "$dst\app" -Recurse
Set-Content "$dst\portable.marker" 'portable'

Add-Type -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class LB {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EnumProc c, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, StringBuilder l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, string l);
  public static List<IntPtr> Tops(uint pid) { var l = new List<IntPtr>(); EnumWindows((h, x) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static string Cls(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  public static string EditText(IntPtr h) { int n = SendMessage(h, 0x000E, IntPtr.Zero, IntPtr.Zero).ToInt32(); var s = new StringBuilder(n + 2); SendMessage(h, 0x000D, (IntPtr)(n + 1), s); return s.ToString(); }
  public static string ListText(IntPtr h, int i) { int n = SendMessage(h, 0x018A, (IntPtr)i, IntPtr.Zero).ToInt32(); if (n < 0) return ""; var s = new StringBuilder(n + 2); SendMessage(h, 0x0189, (IntPtr)i, s); return s.ToString(); }
  public static int ListCount(IntPtr h) { return SendMessage(h, 0x018B, IntPtr.Zero, IntPtr.Zero).ToInt32(); }
}
'@

function Find-Window([uint32]$procId, [string]$class, [int]$seconds = 20) {
  for ($i = 0; $i -lt $seconds * 2; $i++) {
    foreach ($h in [LB]::Tops($procId)) { if ([LB]::Cls($h) -eq $class -and [LB]::IsWindowVisible($h)) { return $h } }
    Start-Sleep -Milliseconds 500
  }
  return [IntPtr]::Zero
}
function Cut([string]$s, [int]$n) { if ($s.Length -gt $n) { return $s.Substring(0, $n) } else { return $s } }
function Item($dlg, [int]$id) { return [LB]::GetDlgItem($dlg, $id) }
# Waits until the status line (7514) says something that matches.
function Wait-Status($dlg, [string]$pattern, [int]$seconds = 60) {
  for ($i = 0; $i -lt $seconds * 2; $i++) {
    $t = [LB]::EditText((Item $dlg 7514))
    if ($t -match $pattern) { return $t }
    Start-Sleep -Milliseconds 500
  }
  throw ("status never matched '$pattern'; it says: " + [LB]::EditText((Item $dlg 7514)))
}
function Command($dlg, [int]$id) { [LB]::PostMessage($dlg, 0x0111, [IntPtr]$id, (Item $dlg $id)) | Out-Null }

$app = Start-Process "$dst\ScanMaster.exe" -PassThru
Start-Sleep -Seconds 9
$real = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $real) { 'no app window'; exit 1 }
try {
  $main = $real.MainWindowHandle
  [LB]::PostMessage($main, 0x0111, [IntPtr]1023, [IntPtr]::Zero) | Out-Null          # File > Library > Browse
  $dlg = Find-Window $real.Id 'ScanMasterLibraryDialogClass' 20
  if ($dlg -eq [IntPtr]::Zero) { throw 'the library dialog did not open' }
  Write-Host ('[opened] ' + (Wait-Status $dlg 'item\(s\)|nothing found|Could not|HTTP'))
  $list = Item $dlg 7509
  $n = [LB]::ListCount($list)
  Write-Host ("[popular] $n rows; first: " + [LB]::ListText($list, 0))
  $cats = [LB]::SendMessage((Item $dlg 7504), 0x0146, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()
  Write-Host "[categories] $cats in the category box"
  if ($n -lt 5) { throw 'too few popular books' }
  Write-Host ('[description] ' + (Cut ([LB]::EditText((Item $dlg 7513)) -replace "`r`n", ' | ') 160))

  # Search
  [LB]::SendMessage((Item $dlg 7506), 0x000C, [IntPtr]::Zero, 'tom sawyer') | Out-Null    # WM_SETTEXT
  Command $dlg 7507
  Start-Sleep -Seconds 1
  Write-Host ('[search] ' + (Wait-Status $dlg 'Books: tom sawyer'))
  $n = [LB]::ListCount($list)
  $rows = 0..([Math]::Min($n, 6) - 1) | ForEach-Object { [LB]::ListText($list, $_) }
  Write-Host ('[search rows] ' + ($rows -join ' || '))
  # Select the first book row (skip category rows) and let its description load.
  $pick = -1
  for ($i = 0; $i -lt $n; $i++) { if ([LB]::ListText($list, $i) -notmatch 'a category$') { $pick = $i; break } }
  if ($pick -lt 0) { throw 'no book in the search results' }
  [LB]::SendMessage($list, 0x0186, [IntPtr]$pick, [IntPtr]::Zero) | Out-Null            # LB_SETCURSEL
  [LB]::PostMessage($dlg, 0x0111, [IntPtr](7509 + 0x10000), $list) | Out-Null          # LBN_SELCHANGE
  for ($i = 0; $i -lt 40; $i++) {
    $d = [LB]::EditText((Item $dlg 7513))
    if ($d -match 'Formats:') { break }
    Start-Sleep -Milliseconds 500
  }
  Write-Host ('[book description] ' + (Cut ($d -replace "`r`n", ' | ') 300))
  if ($d -notmatch 'Formats:') { throw 'the book description never showed its formats' }

  # Download
  Command $dlg 7517
  Write-Host ('[download] ' + (Wait-Status $dlg 'Saved|Already|HTTP|failed|could not' 120))
  $files = Get-ChildItem "$dst" -Recurse -Filter *.epub -ErrorAction SilentlyContinue
  Write-Host ('[library files] ' + (($files | ForEach-Object { $_.FullName.Substring($dst.Length) + ' ' + $_.Length }) -join '; '))
  if (-not $files) { throw 'nothing was saved in the library folder' }

  # Preview opens a sample tab and hides the dialog
  Command $dlg 7516
  Start-Sleep -Seconds 8
  Write-Host ('[dialog hidden after preview] ' + (-not [LB]::IsWindowVisible($dlg)))
  $titleLen = [LB]::SendMessage($main, 0x000E, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()
  $sb = New-Object System.Text.StringBuilder ($titleLen + 2)
  [LB]::SendMessage($main, 0x000D, [IntPtr]($titleLen + 1), $sb) | Out-Null
  Write-Host ('[main window title] ' + $sb.ToString())

  # ---- Internet Archive: the second library
  [LB]::PostMessage($main, 0x0111, [IntPtr]1023, [IntPtr]::Zero) | Out-Null
  $dlg = Find-Window $real.Id 'ScanMasterLibraryDialogClass' 20
  [LB]::SendMessage((Item $dlg 7502), 0x014E, [IntPtr]1, [IntPtr]::Zero) | Out-Null       # CB_SETCURSEL: Internet Archive
  [LB]::PostMessage($dlg, 0x0111, [IntPtr](7502 + 0x10000), (Item $dlg 7502)) | Out-Null
  Start-Sleep -Seconds 2
  Write-Host ('[archive popular] ' + (Wait-Status $dlg 'item\(s\)|nothing found|Could not|HTTP'))
  $list = Item $dlg 7509
  Write-Host ('[archive rows] ' + ((0..([Math]::Min([LB]::ListCount($list), 4) - 1) | ForEach-Object { [LB]::ListText($list, $_) }) -join ' || '))
  [LB]::SendMessage((Item $dlg 7506), 0x000C, [IntPtr]::Zero, 'adventures of tom sawyer') | Out-Null
  Command $dlg 7507
  Start-Sleep -Seconds 2
  Write-Host ('[archive search] ' + (Wait-Status $dlg 'found|nothing found|Could not|HTTP'))
  [LB]::SendMessage($list, 0x0186, [IntPtr]0, [IntPtr]::Zero) | Out-Null
  [LB]::PostMessage($dlg, 0x0111, [IntPtr](7509 + 0x10000), $list) | Out-Null
  for ($i = 0; $i -lt 60; $i++) { $d = [LB]::EditText((Item $dlg 7513)); if ($d -match 'Formats:|cannot be downloaded') { break }; Start-Sleep -Milliseconds 500 }
  Write-Host ('[archive book] ' + (Cut ($d -replace "`r`n", ' | ') 400))
  Command $dlg 7517
  Write-Host ('[archive download] ' + (Wait-Status $dlg 'Saved|Already|HTTP|failed|could not|cannot' 180))
  $txt = Get-ChildItem "$dst" -Recurse -Include *.txt,*.epub -ErrorAction SilentlyContinue | Where-Object { $_.FullName -like '*Library*' -and $_.FullName -notlike '*Twain, Mark\The Adventures of Tom Sawyer, Complete.epub' }
  Write-Host ('[archive files] ' + (($txt | ForEach-Object { $_.FullName.Substring($dst.Length) + ' ' + $_.Length }) -join '; '))

  # ---- A library added by the user (Gutenberg's own catalogue address, to prove the flow)
  [LB]::PostMessage($dlg, 0x0111, [IntPtr]7519, (Item $dlg 7519)) | Out-Null               # Add library...
  $add = Find-Window $real.Id 'ScanMasterLibraryAddDialogClass' 10
  if ($add -eq [IntPtr]::Zero) { throw 'the add-library dialog did not open' }
  [LB]::SendMessage((Item $add 7603), 0x000C, [IntPtr]::Zero, 'My test catalogue') | Out-Null
  [LB]::SendMessage((Item $add 7605), 0x000C, [IntPtr]::Zero, 'https://www.gutenberg.org/ebooks.opds/') | Out-Null
  [LB]::PostMessage($add, 0x0111, [IntPtr]7610, (Item $add 7610)) | Out-Null               # Save
  Start-Sleep -Seconds 3
  Write-Host ('[custom added] ' + (Wait-Status $dlg 'item\(s\)|nothing found|Could not|HTTP'))
  $lib = Item $dlg 7502
  $count = [LB]::SendMessage($lib, 0x0146, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()
  Write-Host "[libraries] $count in the library box (3 expected)"
  Write-Host ('[custom rows] ' + ((0..([Math]::Min([LB]::ListCount($list), 4) - 1) | ForEach-Object { [LB]::ListText($list, $_) }) -join ' || '))
  Start-Sleep -Seconds 3   # the search address is learned from the page just loaded
  [LB]::SendMessage((Item $dlg 7506), 0x000C, [IntPtr]::Zero, 'huckleberry') | Out-Null
  Command $dlg 7507
  Start-Sleep -Seconds 2
  Write-Host ('[custom search] ' + (Wait-Status $dlg 'item\(s\)|nothing found|Could not|HTTP|not said'))
  Write-Host ('[custom search rows] ' + ((0..([Math]::Min([LB]::ListCount($list), 3) - 1) | ForEach-Object { [LB]::ListText($list, $_) }) -join ' || '))
  # Remove it again (answer the question box by closing it with Yes)
  $sign = [LB]::IsWindowVisible((Item $dlg 7520))
  Write-Host "[sign-in and remove buttons shown] $sign"
} catch {
  Write-Host ('ERROR: ' + $_.Exception.Message)
  throw
} finally {
  Start-Sleep 2
  Copy-Item "$dst\scanmaster.log" (Join-Path $env:TEMP 'library-e2e.log') -Force -ErrorAction SilentlyContinue
  Copy-Item "$dst\panic.log" (Join-Path $env:TEMP 'library-e2e.panic') -Force -ErrorAction SilentlyContinue
  Write-Host ('[app] still running at the end: ' + (-not $real.HasExited))
  Stop-Process -Id $real.Id -Force -ErrorAction SilentlyContinue
  Start-Sleep 1
  Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue
}
