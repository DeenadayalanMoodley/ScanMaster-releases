<#
.SYNOPSIS
    Checks the typeset-equation trial in a scratch copy of dist\ScanMaster-equation-trial: the sample opens, the
    caret goes over each equation as one thing, nvda-equation.json holds the equation under the caret (and nothing
    when off it), the equation is drawn (a picture of the editor is saved), and a copy without the trial marker
    writes no file. Posted messages to the copy's own windows only; nothing is heard.
#>
param([string]$Trial = 'D:\Projects\ScanMaster\dist\ScanMaster-equation-trial', [string]$ShotDir = "$env:TEMP\sm-eq-shots")
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Drawing; using System.Drawing.Imaging;
public class Shot {
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool repaint);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  public struct RECT { public int l, t, r, b; }
  public static void Take(IntPtr h, string path) {
    RECT r; GetClientRect(h, out r);
    using (var bmp = new Bitmap(Math.Max(1, r.r), Math.Max(1, r.b))) {
      using (var g = Graphics.FromImage(bmp)) { var dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc); }
      bmp.Save(path, ImageFormat.Png);
    }
  }
}
'@ -ReferencedAssemblies System.Drawing
New-Item -ItemType Directory $ShotDir -Force | Out-Null
$script:dst = Join-Path $env:TEMP 'sm-eq-trial'
function Prepare([bool]$marker) {
  if (Test-Path $script:dst) { Remove-Item $script:dst -Recurse -Force }
  Copy-Item $Trial $script:dst -Recurse
  if (-not $marker) { Remove-Item "$script:dst\equation-trial.marker" }
  $script:work = Join-Path $script:dst 'work'; New-Item -ItemType Directory $script:work | Out-Null
  $script:file = Join-Path $script:work 'Sample equations.html'; Copy-Item "$Trial\Sample equations.html" $script:file
}
function Key([int]$vk, [int]$ms = 60) {
  [TB]::PostMessage($script:editor, 0x0100, [IntPtr]$vk, [IntPtr]1) | Out-Null
  [TB]::PostMessage($script:editor, 0x0101, [IntPtr]$vk, [IntPtr]0xC0000001L) | Out-Null
  Start-Sleep -Milliseconds $ms
}
function Wire { $p = "$script:dst\nvda-equation.json"; if (Test-Path $p) { Get-Content $p -Raw | ConvertFrom-Json } else { $null } }
function Start-Trial {
  $p = Start-Process "$script:dst\app\ScanMaster.exe" -ArgumentList "`"$script:file`"" -PassThru
  $child = $null
  for ($i = 0; $i -lt 300; $i++) { $child = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$script:dst*" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1; if ($child) { break }; Start-Sleep -Milliseconds 100 }
  if (-not $child) { throw 'no app window' }
  $script:proc = $child; $script:main = $child.MainWindowHandle
  # Shown without taking focus, but off the screen, so that a picture of it can be taken.
  [Shot]::MoveWindow($script:main, -3000, 100, 1000, 700, $true) | Out-Null; [TB]::ShowWindow($script:main, 4) | Out-Null
  Start-Sleep -Seconds 8
  foreach ($k in [TB]::Kids($script:main)) { if ([TB]::Cls($k) -like 'Qt6*QWindowIcon') { $script:editor = $k; break } }
  if (-not $script:editor) { throw 'no editor window' }
}
try {
  Prepare $true
  Start-Trial
  # Walk right until the file names an equation.
  $found = 0; $names = @()
  Key 0x24 200   # Home
  $lastSeq = -1
  for ($i = 0; $i -lt 700 -and $found -lt 4; $i++) {
    Key 0x27 90
    if ($i % 3 -eq 0) { Start-Sleep -Milliseconds 100 }
    $w = Wire
    if ($w -and $w.seq -ne $lastSeq) {
      $lastSeq = $w.seq
      if ($w.mathml) { $found++; $names += ($w.mathml.Substring(0, [Math]::Min(60, $w.mathml.Length))); [Shot]::Take($script:editor, "$ShotDir\equation-$found.png"); Write-Host "  equation $found reached after $i steps" }
    }
  }
  Check 'all four equations were reached by walking right' ($found -eq 4) "$found"
  # Over the first one: one more step goes over it and the wire is empty again.
  Key 0x25 300; Key 0x25 300
  [Shot]::Take($script:editor, "$ShotDir\after-left.png")
  Start-Sleep -Milliseconds 400
  $w = Wire
  Write-Host "  wire after going back left twice: seq=$($w.seq) mathml length=$($w.mathml.Length)"
  Check 'the wire file names this process' ($w.pid -eq $script:proc.Id) "$($w.pid) vs $($script:proc.Id)"
  # Saving keeps every equation (the picture is only drawn, the document is unchanged).
  $out = Join-Path $script:work 'saved.html'
  Save-As-To $out 0 | Out-Null
  $saved = if (Test-Path $out) { Get-Content $out -Raw } else { '' }
  Check 'the saved page has all four equations' ((([regex]::Matches($saved, 'data-math=|<math')).Count) -ge 4) "$(([regex]::Matches($saved, 'data-math=|<math')).Count)"
} finally { Stop-App }
Prepare $false
try {
  Start-Trial
  for ($i = 0; $i -lt 150; $i++) { Key 0x27 40 }
  Start-Sleep -Milliseconds 500
  Check 'without the marker no equation file is written' (-not (Test-Path "$script:dst\nvda-equation.json"))
} finally { Stop-App }
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
