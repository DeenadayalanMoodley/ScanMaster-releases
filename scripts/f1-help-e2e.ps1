<#
.SYNOPSIS
    F1 in a dialog opens that dialog's section of the help.
.DESCRIPTION
    Runs an isolated copy (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no global input).
    The copy writes the help address it would open to a file (SCANMASTER_TEST_HELP_LOG) instead of starting a
    browser. Opens several dialogs, posts F1 to each, and checks the address; Preferences must follow its category.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
$ID_EDIT_FIND = 1115; $ID_TOOLS_WORD_COUNT = 1504; $ID_TOOLS_PREFERENCES = 1513; $ID_SCAN_DOCUMENT = 1900
$CATEGORY_LIST = 4301

Start-Scratch -Dist $Dist -Name 'sm-f1help'
$log = Join-Path $script:dst 'help-log.txt'
$env:SCANMASTER_TEST_HELP_LOG = $log
function Last-Help { if (Test-Path $log) { (Get-Content $log | Select-Object -Last 1) } else { '' } }
function Press-F1([IntPtr]$h) {
  [TB]::PostMessage($h, 0x0100, [IntPtr]0x70, [IntPtr]1) | Out-Null
  [TB]::PostMessage($h, 0x0101, [IntPtr]0x70, [IntPtr]0xC0000001L) | Out-Null
  Start-Sleep -Milliseconds 800
}
function Close-Dialog([IntPtr]$h) { [TB]::PostMessage($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null; Start-Sleep -Milliseconds 500 }
try {
  Open-App $null | Out-Null

  Run-Command $ID_SCAN_DOCUMENT 500
  $dlg = Wait-Dialog 20 'Scan*'
  Press-F1 $dlg
  Check 'F1 in the Scan window opens the scanning section' ((Last-Help) -match 'scanning_ocr\.html#scan-a-paper-document$') (Last-Help)
  # F1 on a control inside the dialog counts too.
  $kid = [TB]::Kids($dlg) | Select-Object -First 1
  Remove-Item $log -ErrorAction SilentlyContinue
  Press-F1 $kid
  Check 'F1 on a control in the dialog does the same' ((Last-Help) -match 'scanning_ocr\.html#scan-a-paper-document$') (Last-Help)
  Close-Dialog $dlg

  Run-Command $ID_TOOLS_WORD_COUNT 500
  $dlg = Wait-Dialog 15 'Word Count*'
  Remove-Item $log -ErrorAction SilentlyContinue
  Press-F1 $dlg
  Check 'F1 in Word Count opens the formatting page' ((Last-Help) -match 'formatting\.html$') (Last-Help)
  Close-Dialog $dlg

  Run-Command $ID_TOOLS_PREFERENCES 700
  $dlg = Wait-Dialog 15 'Preferences*'
  $list = [TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq $CATEGORY_LIST } | Select-Object -First 1
  Start-Sleep -Seconds 2
  Remove-Item $log -ErrorAction SilentlyContinue
  Press-F1 $dlg
  Check 'F1 in Preferences opens the General section' ((Last-Help) -match 'preferences\.html#general$') (Last-Help)
  [TB]::SendMessage($list, 0x0186, [IntPtr]6, [IntPtr]::Zero) | Out-Null   # LB_SETCURSEL: Cloud OCR
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]($CATEGORY_LIST -bor (1 -shl 16)), $list) | Out-Null
  Start-Sleep -Milliseconds 500
  Remove-Item $log -ErrorAction SilentlyContinue
  Press-F1 $dlg
  Check 'F1 follows the Preferences category' ((Last-Help) -match 'preferences\.html#cloud-ocr$') (Last-Help)
  Close-Dialog $dlg

  # The main window keeps its own F1: the manual (it is not a dialog).
  Remove-Item $log -ErrorAction SilentlyContinue
  Press-F1 $script:editor
  Check 'F1 in the document is left to the main window (no dialog help)' (-not ((Last-Help) -match '#')) (Last-Help)
  Write-Host 'All F1 help checks passed.'
} finally { Stop-App }
