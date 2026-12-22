<#
.SYNOPSIS
    A web page written in UTF-8 but marked as Windows 1252 opens as nonsense; File > Reopen with Encoding reads it right.
.DESCRIPTION
    Runs an isolated copy (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no global input).
    Opens the file, checks the text is garbled (what a person would hear), opens the Reopen with Encoding dialog,
    chooses Unicode (UTF-8) in the list, checks the preview shows the real words, reopens, and checks the text.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
$ID_FILE_REOPEN_ENCODING = 1026
function EditText([IntPtr]$h) { $sb = New-Object System.Text.StringBuilder 4000; [TB]::SendSb($h, 0x000D, [IntPtr]3999, $sb) | Out-Null; return $sb.ToString() }
$LIST_ID = 7101; $PREVIEW_ID = 7102; $REOPEN_ID = 1

Start-Scratch -Dist $Dist -Name 'sm-encoding'
$file = Join-Path $script:work 'cafe.html'
$words = "caf$([char]0xE9) r$([char]0xE9)sum$([char]0xE9) na$([char]0xEF)ve"
$html = "<html><head><meta charset=`"windows-1252`"><title>Cafe</title></head><body><p>$words $words $words</p></body></html>"
[IO.File]::WriteAllBytes($file, (New-Object Text.UTF8Encoding($false)).GetBytes($html))   # UTF-8, though it says 1252
$mojibake = "caf$([char]0xC3)$([char]0xA9)"

$p = Open-App $file
try {
  $before = Editor-Text
  Check 'the page opens as nonsense (UTF-8 read as Windows 1252)' ($before.Contains($mojibake)) $before

  $stripBefore = [TB]::Kids($script:main) | Where-Object { [TB]::Cls($_) -eq 'SysTabControl32' } | Select-Object -First 1
  $tabsBefore = if ($stripBefore) { [int][TB]::SendMessage($stripBefore, 0x1304, [IntPtr]::Zero, [IntPtr]::Zero) } else { -1 }
  Run-Command $ID_FILE_REOPEN_ENCODING 700
  $dlg = Wait-Dialog 15 'Reopen with Encoding*'
  Check 'the Reopen with Encoding dialog opens' ($dlg -ne [IntPtr]::Zero) ''
  $list = [TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq $LIST_ID } | Select-Object -First 1
  $preview = [TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq $PREVIEW_ID } | Select-Object -First 1
  $n = [int][TB]::SendMessage($list, 0x018B, [IntPtr]::Zero, [IntPtr]::Zero)   # LB_GETCOUNT
  Check 'the list names the encodings' ($n -ge 15) "$n entries"
  Check 'the preview starts as the file was opened' ((EditText $preview).Contains($mojibake)) ((EditText $preview))

  # Entry 1 is Unicode (UTF-8): select it as a person would with the arrow key.
  [TB]::SendMessage($list, 0x0186, [IntPtr]1, [IntPtr]::Zero) | Out-Null   # LB_SETCURSEL
  [TB]::PostMessage($dlg, 0x0111, [IntPtr](($LIST_ID) -bor (1 -shl 16)), $list) | Out-Null   # LBN_SELCHANGE
  Start-Sleep -Milliseconds 600
  Check 'the preview shows the real words in UTF-8' ((EditText $preview).Contains($words)) ((EditText $preview))

  [TB]::PostMessage($dlg, 0x0111, [IntPtr]$REOPEN_ID, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Seconds 4
  # The reopened file replaces its tab: there are as many tabs as before (the blank one and the file).
  $strip = [TB]::Kids($script:main) | Where-Object { [TB]::Cls($_) -eq 'SysTabControl32' } | Select-Object -First 1
  $tabs = if ($strip) { [int][TB]::SendMessage($strip, 0x1304, [IntPtr]::Zero, [IntPtr]::Zero) } else { -1 }
  Check 'the file replaced its tab instead of being added to them' ($tabs -eq $tabsBefore) "tabs before $tabsBefore, after $tabs"
  # Each tab has an editor window of its own: the reopened file is one of them, read right.
  $found = ''
  foreach ($k in [TB]::Kids($script:main)) {
    if ([TB]::Cls($k) -like 'Qt6*QWindowIcon') { $script:editor = $k; $tx = ''; try { $tx = Editor-Text } catch {}; if ($tx.Contains($words)) { $found = $tx } }
  }
  Check 'the file reads right after Reopen' ($found.Length -gt 0) $found
} finally { Stop-App }
Write-Host "failed: $script:failed"
exit $script:failed
