<#
.SYNOPSIS
    Save As: changing the file type changes the extension in the name box, and the file written is of that type.
.DESCRIPTION
    A scratch portable copy, driven by posted messages and the dialog's own controls (no global keys or mouse).
    The document is opened from "v2.1 report.html" (a dot inside the name), then saved as other types.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [string]$AppExe = '', [string]$Dll = '')
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
Start-Scratch -Dist $Dist -Name 'sm-saveas-e2e'
if ($AppExe) { Copy-Item $AppExe "$script:dst\app\ScanMaster.exe" -Force }
if ($Dll) { Copy-Item $Dll "$script:dst\app\ScanMaster.Editor.QtHost.dll" -Force }
$dir = Join-Path $script:work 'docs'
New-Item -ItemType Directory $dir | Out-Null
$orig = Join-Path $dir 'v2.1 report.html'
Set-Content -Encoding utf8 $orig '<html><body><h1>Title</h1><p>Some text to save in several ways.</p></body></html>'
$origHash = (Get-FileHash $orig).Hash
$p = Open-App $orig

function Open-SaveAs {
  Run-Command 1014 300
  $dlg = Wait-Dialog 20 'Save As*'
  if ($dlg -eq [IntPtr]::Zero) { throw 'no Save As dialog' }
  $edit = [IntPtr]::Zero
  foreach ($k in [TB]::Kids($dlg)) { if ([TB]::Cls($k) -eq 'Edit') { $edit = $k; break } }
  return @($dlg, $edit)
}
function Name-Box([IntPtr]$edit) { $sb = New-Object System.Text.StringBuilder 600; [TB]::SendSb($edit, 0x000D, [IntPtr]600, $sb) | Out-Null; $sb.ToString() }
function Pick-Type([IntPtr]$dlg, [int]$n) {
  # The "Save as type" list is a ComboBox window of its own: choose the entry and tell its parent the choice was made
  # (CBN_SELENDOK), which is what the list does when a person picks one.
  foreach ($k in [TB]::Kids($dlg)) {
    if ([TB]::Cls($k) -ne 'ComboBox') { continue }
    if ([int][TB]::SendMessage($k, 0x0146, [IntPtr]::Zero, [IntPtr]::Zero) -lt 6) { continue }
    [TB]::SendMessage($k, 0x014E, [IntPtr]($n - 1), [IntPtr]::Zero) | Out-Null
    $parent = [TB]::Parent($k)
    [TB]::SendMessage($parent, 0x0111, [IntPtr](9 * 65536 + [TB]::GetDlgCtrlID($k)), $k) | Out-Null
    Start-Sleep -Milliseconds 500
    return ([int][TB]::SendMessage($k, 0x0147, [IntPtr]::Zero, [IntPtr]::Zero) -eq $n - 1)
  }
  return $false
}
function Finish-Save([IntPtr]$dlg, [string]$expect) {
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null
  for ($i = 0; $i -lt 60; $i++) {
    Start-Sleep -Milliseconds 400
    foreach ($h in [TB]::Tops([uint32]$script:proc.Id)) {
      if ($h -eq $script:main -or $h -eq $dlg -or -not [TB]::IsWindowVisible($h) -or [TB]::Cls($h) -ne '#32770') { continue }
      $t = [TB]::Txt($h)
      if ($t -like 'Accessibility*') { [TB]::PostMessage($h, 0x0111, [IntPtr]7, [IntPtr]::Zero) | Out-Null }
    }
    if ($expect -and (Test-Path -LiteralPath $expect) -and (Get-Item -LiteralPath $expect).Length -gt 0) { Start-Sleep -Milliseconds 1500; return }
  }
}
try {
  # 1. The name box starts with the open file's name; choosing ScanMaster Documents changes it to .smdx.
  $dlg, $edit = Open-SaveAs
  $start = Name-Box $edit
  Check 'Save As starts with the open file name' ($start -like '*v2.1 report.html') $start
  Check 'the type list was picked' (Pick-Type $dlg 1)
  $after = Name-Box $edit
  Check 'choosing ScanMaster Documents changes the extension in the name box' ($after -like '*v2.1 report.smdx') $after
  Finish-Save $dlg (Join-Path $dir 'v2.1 report.smdx')
  Check 'the file written is of the chosen type (a .smdx)' (Test-Path -LiteralPath (Join-Path $dir 'v2.1 report.smdx'))
  Check 'the original was not touched' ((Get-FileHash $orig).Hash -eq $origHash)

  # 2. A name with a dot and no extension typed, a type chosen: the extension goes after the whole name.
  $dlg, $edit = Open-SaveAs
  Pick-Type $dlg 2 | Out-Null
  [TB]::SendText($edit, 0x000C, [IntPtr]::Zero, (Join-Path $dir 'v2.1 notes')) | Out-Null
  Finish-Save $dlg (Join-Path $dir 'v2.1 notes.txt')
  Check 'a typed name with a dot gets the chosen type after it (v2.1 notes.txt)' (Test-Path -LiteralPath (Join-Path $dir 'v2.1 notes.txt'))
  Check 'it was not cut at the dot (no v2.txt)' (-not (Test-Path -LiteralPath (Join-Path $dir 'v2.txt')))

  # 3. An extension typed is the type written, whatever the list says.
  $dlg, $edit = Open-SaveAs
  Pick-Type $dlg 1 | Out-Null
  [TB]::SendText($edit, 0x000C, [IntPtr]::Zero, (Join-Path $dir 'typed.txt')) | Out-Null
  Finish-Save $dlg (Join-Path $dir 'typed.txt')
  Check 'a typed .txt is written as text, not as the type listed' ((Test-Path -LiteralPath (Join-Path $dir 'typed.txt')) -and -not (Test-Path -LiteralPath (Join-Path $dir 'typed.smdx')))
  $txt = Get-Content -LiteralPath (Join-Path $dir 'typed.txt') -Raw
  Check 'and it is plain text' ($txt -like '*Some text*' -and $txt -notlike 'PK*')

  # 4. Overwrite: a file of the new name exists; the question names it, and No leaves it alone.
  $target = Join-Path $dir 'typed.smdx'
  Set-Content -LiteralPath $target 'precious'
  $before = (Get-FileHash -LiteralPath $target).Hash
  Run-Command 1014 300
  $dlg = Wait-Dialog 20 'Save As*'
  $edit = [IntPtr]::Zero; foreach ($k in [TB]::Kids($dlg)) { if ([TB]::Cls($k) -eq 'Edit') { $edit = $k; break } }
  Pick-Type $dlg 1 | Out-Null
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null
  $asked = ''
  for ($i = 0; $i -lt 30 -and -not $asked; $i++) {
    Start-Sleep -Milliseconds 300
    foreach ($h in [TB]::Tops([uint32]$script:proc.Id)) {
      if ($h -eq $script:main -or $h -eq $dlg -or -not [TB]::IsWindowVisible($h) -or [TB]::Cls($h) -ne '#32770') { continue }
      $t = [TB]::Txt($h)
      if ($t -like 'Confirm*') {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($h)
        $names = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name }
        $asked = 'asked: ' + ($names -join ' | ')
        Press-Button $h 'No' | Out-Null
      }
    }
  }
  Check 'the overwrite question names the file' ($asked -like '*typed.smdx*') $asked
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]2, [IntPtr]::Zero) | Out-Null   # Cancel
  Start-Sleep -Seconds 2
  Check 'saying No leaves the existing file as it was' ((Get-FileHash -LiteralPath $target).Hash -eq $before)
  Check 'and the original is still untouched' ((Get-FileHash $orig).Hash -eq $origHash)

  # 5. The reported case: the open file is a .epub; choosing ScanMaster Documents must not leave .epub in the box.
  $epub = Join-Path $dir 'book.epub'
  $dlg, $edit = Open-SaveAs
  [TB]::SendText($edit, 0x000C, [IntPtr]::Zero, $epub) | Out-Null
  Finish-Save $dlg $epub
  Check 'an EPUB was written for the name typed with .epub' ((Test-Path -LiteralPath $epub) -and (Get-Item -LiteralPath $epub).Length -gt 0)
  $epubHash = (Get-FileHash -LiteralPath $epub).Hash
  $dlg, $edit = Open-SaveAs
  Check 'Save As starts with book.epub' ((Name-Box $edit) -like '*book.epub') (Name-Box $edit)
  Pick-Type $dlg 1 | Out-Null
  Check 'ScanMaster Documents chosen: the box says book.smdx, not book.epub' ((Name-Box $edit) -like '*book.smdx') (Name-Box $edit)
  Finish-Save $dlg (Join-Path $dir 'book.smdx')
  Check 'book.smdx was written' (Test-Path -LiteralPath (Join-Path $dir 'book.smdx'))
  Check 'book.epub was not overwritten' ((Get-FileHash -LiteralPath $epub).Hash -eq $epubHash)
} finally { Stop-App }
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
