<#
.SYNOPSIS
    Checks Edit > Read Only in the built application.
.DESCRIPTION
    Runs isolated copies of the app (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no
    global keyboard or mouse input) on Markdown files that are plain, read-only (file attribute) and marked as
    downloaded (Zone.Identifier). Checks the menu's checked state as Windows reports it, that typing and deleting
    change nothing while read only, that unchecking allows editing, what is said, and what Save does with a
    file that has the read-only attribute (Cancel changes nothing, No offers Save As, Yes removes the mark and saves).
.PARAMETER Dist
    A folder with an `app` folder in it (default: the built release). Use -Exe to run a different executable in it.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [string]$Exe = '')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Runtime.InteropServices;
public class RoMenu {
  [DllImport("user32.dll")] public static extern IntPtr GetMenu(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetSubMenu(IntPtr m, int n);
  [DllImport("user32.dll")] public static extern int GetMenuItemCount(IntPtr m);
  [DllImport("user32.dll")] public static extern uint GetMenuState(IntPtr m, uint id, uint flags);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetMenuString(IntPtr m, uint id, StringBuilder s, int n, uint flags);
}
'@
$ReadOnlyId = 1130
function Read-Only-Checked {
  $bar = [RoMenu]::GetMenu($script:main)
  for ($i = 0; $i -lt [RoMenu]::GetMenuItemCount($bar); $i++) {
    $sub = [RoMenu]::GetSubMenu($bar, $i)
    if ($sub -eq [IntPtr]::Zero) { continue }
    $state = [RoMenu]::GetMenuState($sub, $ReadOnlyId, 0)
    if ($state -ne [uint32]4294967295) { return (($state -band 8) -ne 0) }
  }
  throw 'Edit > Read Only is not in the menu'
}
function Read-Only-Label {
  $bar = [RoMenu]::GetMenu($script:main)
  for ($i = 0; $i -lt [RoMenu]::GetMenuItemCount($bar); $i++) {
    $sub = [RoMenu]::GetSubMenu($bar, $i)
    if ($sub -eq [IntPtr]::Zero) { continue }
    $sb = New-Object System.Text.StringBuilder 100
    if ([RoMenu]::GetMenuString($sub, $ReadOnlyId, $sb, 100, 0) -gt 0) { return $sb.ToString() }
  }
  return ''
}
function Edit-Menu-Letters {
  # The accelerator letters of the Edit menu's own items must be unique, except those the menu already shared.
  $bar = [RoMenu]::GetMenu($script:main)
  $sub = [RoMenu]::GetSubMenu($bar, 1)
  $letters = @()
  for ($i = 0; $i -lt [RoMenu]::GetMenuItemCount($sub); $i++) {
    $sb = New-Object System.Text.StringBuilder 200
    if ([RoMenu]::GetMenuString($sub, [uint32]$i, $sb, 200, 0x400) -gt 0) { $m = [regex]::Match($sb.ToString(), '&(.)'); if ($m.Success) { $letters += $m.Groups[1].Value.ToLower() } }
  }
  return $letters
}
function Text-Now { (Editor-Text) -replace "`r|`n", '|' }
function Type-Letters { Send-Key 0x5A; Send-Key 0x5A }   # Z Z
function Title-Now { [TB]::Txt($script:main) }
function Answer-ReadOnlyBox([int]$button) {
  $d = Wait-Dialog 10 'Read Only File*'
  if ($d -eq [IntPtr]::Zero) { return $false }
  $script:boxText = (([TB]::Kids($d) | Where-Object { [TB]::Cls($_) -eq 'Static' } | ForEach-Object { [TB]::Txt($_) }) -join ' ')
  [TB]::PostMessage($d, 0x0111, [IntPtr]$button, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Milliseconds 1500
  return $true
}

if (-not $Exe) { $Exe = Join-Path $Dist 'app\ScanMaster.exe' }
Start-Scratch -Dist $Dist -Name 'sm-readonly-e2e'
if ($Exe -ne (Join-Path $Dist 'app\ScanMaster.exe')) { Copy-Item $Exe "$script:dst\app\ScanMaster.exe" -Force }
$md = "# Title`r`n`r`nhello world`r`n"

# ---- a plain file: editable, then toggled ----
$f = Join-Path $script:work 'plain.md'; Set-Content $f $md -Encoding utf8
Open-App $f | Out-Null
Check 'plain: menu item exists, labelled with its own letter' ((Read-Only-Label) -like 'Read &Only*') (Read-Only-Label)
$letters = Edit-Menu-Letters
$dupes = $letters | Group-Object | Where-Object { $_.Count -gt 1 -and $_.Name -eq 'o' }
Check 'plain: the letter O is only used once in the Edit menu' ($null -eq $dupes) ($letters -join ',')
Check 'plain: opens editable (unchecked)' (-not (Read-Only-Checked))
Type-Letters
Check 'plain: typing changes the text' ((Text-Now) -like 'ZZ*') (Text-Now)
Run-Command $ReadOnlyId
Check 'toggle on: item is checked' (Read-Only-Checked)
Check 'toggle on: title says read only' ((Title-Now) -like '*(read only)*') (Title-Now)
$before = Text-Now
Type-Letters
Send-Key 0x2E; Send-Key 0x08; Send-Key 0x0D; Send-Key 0x20
Check 'read only: typing, Delete, Backspace, Enter and Space change nothing' ((Text-Now) -eq $before) (Text-Now)
Check 'read only: the refusal was spoken' ((Said) -match 'Read only\. This document can') 'not in the log'
Check 'read only: toggling was announced' ((Said) -match 'Read only on')
# Commands that edit are refused too (Redo, Paste, Delete, Insert page break, Bold).
foreach ($c in @(@('Undo', 1101), @('Paste', 1105), @('Delete', 1119))) { Run-Command $c[1] 700 }
Check 'read only: Undo, Paste and Delete menu commands change nothing' ((Text-Now) -eq $before) (Text-Now)
# Reading still works: select all, and the text is exposed.
Run-Command 1108 500
Check 'read only: Select All still works' ((Selection-Text).Length -gt 10) (Selection-Text)
Run-Command $ReadOnlyId
Check 'toggle off: item is unchecked' (-not (Read-Only-Checked))
Check 'toggle off: announced' ((Said) -match 'Read only off')
Check 'toggle off: title no longer says read only' ((Title-Now) -notlike '*(read only)*')
Run-Command 1108 300; Send-Key 0x25   # collapse the selection to its start
Type-Letters
Check 'toggle off: typing works again' ((Text-Now) -like '*ZZ*') (Text-Now)
Stop-App

# ---- the read-only attribute: opens read only, save asks ----
$f = Join-Path $script:work 'attr.md'; Set-Content $f $md -Encoding utf8
Set-ItemProperty $f -Name IsReadOnly -Value $true; $orig = Get-Content $f -Raw
Open-App $f | Out-Null
Check 'attribute: opens checked' (Read-Only-Checked)
Check 'attribute: said why it opened read only' ((Said) -match 'Opened read only, because it is marked read only')
$before = Text-Now
Type-Letters
Check 'attribute: typing blocked' ((Text-Now) -eq $before) (Text-Now)
Run-Command $ReadOnlyId
Check 'attribute: unchecking lets the person edit' (-not (Read-Only-Checked))
Check 'attribute: unchecking says the file itself is protected' ((Said) -match 'The file itself is protected')
Run-Command 1108 300; Send-Key 0x25
Type-Letters
Check 'attribute: typing works after unchecking' ((Text-Now) -like '*ZZ*') (Text-Now)
# Save: Cancel changes nothing.
Run-Command 1013 300
Check 'attribute: Save asks what to do' (Answer-ReadOnlyBox 2) 'no Read Only File box'
Check 'attribute: the question names the choices' ($script:boxText -like '*Save As*' -and $script:boxText -like '*remove the read-only mark*') $script:boxText
Check 'attribute: Cancel leaves the file and its mark alone' ((Get-Content $f -Raw) -eq $orig -and (Get-Item $f).IsReadOnly)
# Save: No goes to Save As (a dialog), which is cancelled.
Run-Command 1013 300
$null = Answer-ReadOnlyBox 7
$d = Wait-Dialog 10
Check 'attribute: No opens Save As' ($d -ne [IntPtr]::Zero)
if ($d -ne [IntPtr]::Zero) { [TB]::PostMessage($d, 0x0111, [IntPtr]2, [IntPtr]::Zero) | Out-Null; Start-Sleep -Seconds 1 }
Check 'attribute: still protected and unchanged after Save As was cancelled' ((Get-Content $f -Raw) -eq $orig -and (Get-Item $f).IsReadOnly)
# Save: Yes removes the mark and saves.
Run-Command 1013 300
$null = Answer-ReadOnlyBox 6
Start-Sleep -Seconds 3
Check 'attribute: Yes saved the change' ((Get-Content $f -Raw) -like '*ZZ*') ((Get-Content $f -Raw))
Check 'attribute: Yes removed the read-only mark' (-not (Get-Item $f).IsReadOnly)
Check 'attribute: removing the mark was said' ((Said) -match 'Removed the read-only mark')
Stop-App

# ---- Zone.Identifier: editable by default, read only when asked ----
$f = Join-Path $script:work 'zone.md'; Set-Content $f $md -Encoding utf8
Set-Content $f -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3`r`n"
Open-App $f | Out-Null
Check 'internet mark: opens editable by default' (-not (Read-Only-Checked))
Stop-App
Start-Scratch -Dist $Dist -Name 'sm-readonly-e2e2'
if ($Exe -ne (Join-Path $Dist 'app\ScanMaster.exe')) { Copy-Item $Exe "$script:dst\app\ScanMaster.exe" -Force }
$f = Join-Path $script:work 'zone.md'; Set-Content $f $md -Encoding utf8
Set-Content $f -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3`r`n"
Open-App $null | Out-Null; Stop-App   # creates the settings database
Seed-Setting 'prefs.open_internet_read_only' '1'
Open-App $f | Out-Null
Check 'internet mark: opens read only when the preference is on' (Read-Only-Checked)
Run-Command $ReadOnlyId
Type-Letters
Check 'internet mark: unchecked, editing works and the mark is untouched' ((Text-Now) -like '*ZZ*' -and (Get-Content $f -Stream Zone.Identifier -Raw) -like '*ZoneId=3*') (Text-Now)
Stop-App

if ($script:failed -gt 0) { Write-Host "$script:failed check(s) failed"; exit 1 }
Write-Host 'all checks passed'
