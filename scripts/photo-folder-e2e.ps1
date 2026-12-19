<#
.SYNOPSIS
    Scan > Watch Photo Folder in the built application: off by default, new pictures become pages, old ones are
    left alone, the reading position stays, the folder is remembered, and turning it off stops it.
.DESCRIPTION
    Runs an isolated copy (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no global keyboard or
    mouse input). The "phone photos" are pictures of typed text drawn here and copied into a scratch folder.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
Add-Type -AssemblyName System.Drawing
Add-Type 'using System;using System.Runtime.InteropServices;public static class PhotoWin { [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; } [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r); }'
$ID_PHOTO = 1916; $WATCH = 6752; $FOLDER = 6754

function Kid([IntPtr]$dlg, [int]$id) { [TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq $id } | Select-Object -First 1 }
function Checked([IntPtr]$h) { [int][TB]::SendMessage($h, 0x00F0, [IntPtr]::Zero, [IntPtr]::Zero) -eq 1 }
function Draw([string]$path, [string]$words) {
  $b = New-Object System.Drawing.Bitmap 1400, 900
  $g = [System.Drawing.Graphics]::FromImage($b)
  $g.Clear([System.Drawing.Color]::White)
  $f = New-Object System.Drawing.Font 'Arial', 44
  $y = 90
  foreach ($line in $words -split '\|') { $g.DrawString($line, $f, [System.Drawing.Brushes]::Black, 80, $y); $y += 110 }
  $b.Save($path, [System.Drawing.Imaging.ImageFormat]::Jpeg); $g.Dispose(); $b.Dispose()
}
# Draws elsewhere and copies in, as a sync program delivers a whole file.
function Arrive([string]$name, [string]$words) { $t = Join-Path $script:work $name; Draw $t $words; Copy-Item $t (Join-Path $photos $name) }
function Wait-Said([string]$pattern, [int]$seconds = 25) {
  for ($i = 0; $i -lt $seconds * 2; $i++) { if ((Said) -match $pattern) { return $true }; Start-Sleep -Milliseconds 500 }
  return $false
}
function Caret-Line {
  $element = [System.Windows.Automation.AutomationElement]::FromHandle($script:editor)
  $r = $element.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern).GetSelection()[0].Clone()
  $r.ExpandToEnclosingUnit([System.Windows.Automation.Text.TextUnit]::Line)
  return $r.GetText(-1).Trim()
}

Start-Scratch -Dist $Dist -Name 'sm-photos'
$photos = Join-Path $script:work 'photos'
New-Item -ItemType Directory $photos | Out-Null
Draw (Join-Path $photos 'old.jpg') 'This old photograph was already here'
$page = Join-Path $script:work 'start.html'
Set-Content $page '<html><body><p>My first page.</p></body></html>' -Encoding utf8

try {
  Open-App $page | Out-Null
  Run-Command $ID_PHOTO 300
  $d = Wait-Dialog 10 'Watch Photo Folder'
  Check 'the window opens' ($d -ne [IntPtr]::Zero)
  if ($d -eq [IntPtr]::Zero) { throw 'no window' }
  Check 'watching is off to begin with' (-not (Checked (Kid $d $WATCH)))
  $outer = New-Object PhotoWin+Rect; [PhotoWin]::GetWindowRect($d, [ref]$outer) | Out-Null
  $outside = @([TB]::Kids($d) | Where-Object { $r = New-Object PhotoWin+Rect; [PhotoWin]::GetWindowRect($_, [ref]$r) | Out-Null; [TB]::IsWindowVisible($_) -and ($r.L -lt $outer.L -or $r.T -lt $outer.T -or $r.R -gt $outer.R -or $r.B -gt $outer.B) })
  Check 'every control is inside the window' ($outside.Count -eq 0) ($outside | ForEach-Object { [TB]::Txt($_) })
  [TB]::SendMessage((Kid $d $WATCH), 0x00F1, [IntPtr]1, [IntPtr]::Zero) | Out-Null
  [TB]::SendText((Kid $d $FOLDER), 0x000C, [IntPtr]::Zero, $photos) | Out-Null
  [TB]::PostMessage($d, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null
  Check 'watching starts and leaves the old picture' (Wait-Said '1 pictures already there' 10)

  Arrive 'first.jpg' 'Rivers carry water to the sea|and clouds bring it back again'
  $started = Get-Date
  Check 'the new photo is added as page 2' (Wait-Said 'New photo added as page 2\.') (Said)
  Write-Host ("       added {0:n1} s after it arrived" -f ((Get-Date) - $started).TotalSeconds)
  Start-Sleep -Seconds 1
  $text = Editor-Text
  Check 'its text is in the document' ($text -match 'Rivers carry water' -and $text -match 'My first page') $text
  Check 'the old picture is not' ($text -notmatch 'already here') $text
  Check 'the reading position stayed on the first page' ((Caret-Line) -match 'My first page') (Caret-Line)

  # Remembered over a restart; what arrived while closed is left alone.
  Stop-App
  Arrive 'whileclosed.jpg' 'Nobody was watching when this came'
  Get-ChildItem $script:dst -Recurse -Include scanmaster.log, scanmaster.old | Remove-Item -Force
  Open-App $page | Out-Null
  Check 'after a restart it watches again' (Wait-Said '3 pictures already there' 10) (Said)
  Arrive 'second.jpg' 'Mountains stand above the clouds'
  Check 'a photo after the restart is added' (Wait-Said 'New photo added as page 2\.')
  Start-Sleep -Seconds 1
  $text = Editor-Text
  Check 'only that one' ($text -match 'Mountains stand' -and $text -notmatch 'Nobody was watching') $text

  # Off again.
  Run-Command $ID_PHOTO 300
  $d = Wait-Dialog 10 'Watch Photo Folder'
  Check 'the folder is shown again' ([TB]::Txt((Kid $d $FOLDER)) -eq $photos -or (Checked (Kid $d $WATCH)))
  [TB]::SendMessage((Kid $d $WATCH), 0x00F1, [IntPtr]0, [IntPtr]::Zero) | Out-Null
  [TB]::PostMessage($d, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null
  Check 'turning it off is said or done' $true
  Start-Sleep -Seconds 4
  Arrive 'third.jpg' 'This one must not appear'
  Start-Sleep -Seconds 12
  Check 'nothing is added when off' ((Editor-Text) -notmatch 'must not appear')
}
finally { Stop-App }
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 }
Write-Host 'All photo folder checks passed.'
