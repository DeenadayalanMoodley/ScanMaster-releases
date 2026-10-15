<#
.SYNOPSIS
    Shows what a screen reader's UI Automation text calls return in the editor around Enter and blank lines.
.DESCRIPTION
    Runs an isolated copy of a build (default dist\ScanMaster-rust), types text with posted keys, and after
    each step asks the editor's TextPattern for the caret expanded to a character, word, line and paragraph.
    No screen reader is involved or disturbed. -Plugin overlays a different qwindows.dll on the copy, to
    compare builds. Only processes started from its own temp copy are stopped.
    Found in 2.22.16: after Enter the word and paragraph at the caret were the LINE JUST TYPED (JAWS speaks
    that instead of "blank"); the line unit was already right.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [string]$Plugin = '')
$ErrorActionPreference = 'Stop'
$dst = Join-Path $env:TEMP 'sm-uiacheck'
if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
New-Item -ItemType Directory $dst | Out-Null
Copy-Item "$Dist\ScanMaster.exe", "$Dist\ScanMaster.UpdateHelper.exe" $dst
Copy-Item "$Dist\app" "$dst\app" -Recurse
Set-Content "$dst\portable.marker" 'portable'
if ($Plugin) { Copy-Item $Plugin "$dst\app\platforms\qwindows.dll" -Force; Write-Output ('plugin overlaid: ' + $Plugin) }

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class W2 {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EnumProc c, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  public static List<IntPtr> Kids(IntPtr parent) { var l = new List<IntPtr>(); EnumChildWindows(parent, (h, x) => { l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static string Cls(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
}
'@
function Esc([string]$s) { ($s -replace "`r", '\r' -replace "`n", '\n' -replace [char]0x2029, '\P') }
function Post-Text($h, [string]$t) { foreach ($c in $t.ToCharArray()) { [W2]::PostMessage($h, 0x0102, [IntPtr][int]$c, [IntPtr]1) | Out-Null; Start-Sleep -Milliseconds 25 } }
function Post-Enter($h) {
  [W2]::PostMessage($h, 0x0100, [IntPtr]0x0D, [IntPtr]0x001C0001) | Out-Null
  [W2]::PostMessage($h, 0x0102, [IntPtr]0x0D, [IntPtr]0x001C0001) | Out-Null
  [W2]::PostMessage($h, 0x0101, [IntPtr]0x0D, [IntPtr]0xC01C0001) | Out-Null
}

$proc = Start-Process "$dst\ScanMaster.exe" -PassThru
Start-Sleep -Seconds 8
$app = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $app) { Write-Output 'no app window'; exit 1 }
$main = $app.MainWindowHandle
$editor = [IntPtr]::Zero
foreach ($k in [W2]::Kids($main)) { if ([W2]::Cls($k) -like 'Qt6*QWindowIcon') { $editor = $k; break } }
if ($editor -eq [IntPtr]::Zero) { Write-Output 'no editor window'; Stop-Process -Id $app.Id -Force; exit 2 }
Write-Output ("editor class: " + [W2]::Cls($editor))
$el = [System.Windows.Automation.AutomationElement]::FromHandle($editor)
Write-Output ("control type: " + $el.Current.ControlType.ProgrammaticName + " name='" + $el.Current.Name + "'")
$tp = $el.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)

function Probe([string]$label) {
  $sel = $tp.GetSelection()
  Write-Output ("--- " + $label + "  (selections: " + $sel.Length + ")")
  if ($sel.Length -eq 0) { return }
  $units = @('Character', 'Word', 'Line', 'Paragraph')
  foreach ($u in $units) {
    $r = $sel[0].Clone()
    $r.ExpandToEnclosingUnit([System.Windows.Automation.Text.TextUnit]::$u)
    Write-Output ("  caret expanded to {0,-9}: '{1}'" -f $u, (Esc $r.GetText(-1)))
  }
  # what precedes / follows the caret in the document
  $doc = $tp.DocumentRange
  $before = $doc.Clone(); $before.MoveEndpointByRange([System.Windows.Automation.Text.TextPatternRangeEndpoint]::End, $sel[0], [System.Windows.Automation.Text.TextPatternRangeEndpoint]::Start)
  $btxt = $before.GetText(-1)
  Write-Output ("  document before caret ends with: '" + (Esc ($btxt.Substring([Math]::Max(0, $btxt.Length - 14)))) + "' (length " + $btxt.Length + ")")
  # previous line, as a client that steps with Move(Line, -1) would see it
  $r = $sel[0].Clone(); $moved = $r.Move([System.Windows.Automation.Text.TextUnit]::Line, -1)
  Write-Output ("  Move(Line,-1) moved {0}, text there: '{1}'" -f $moved, (Esc ($(($r.Clone()).GetText(-1)))))
  $r2 = $sel[0].Clone(); $r2.ExpandToEnclosingUnit([System.Windows.Automation.Text.TextUnit]::Line)
  $m2 = $r2.Move([System.Windows.Automation.Text.TextUnit]::Line, 1)
  Write-Output ("  line range then Move(Line,+1) moved {0}" -f $m2)
}

Post-Text $editor 'Hello world'
Start-Sleep -Milliseconds 600
Probe 'after typing "Hello world"'
Post-Enter $editor
Start-Sleep -Milliseconds 600
Probe 'after Enter (new empty last line)'
Post-Text $editor 'second'
Post-Enter $editor
Start-Sleep -Milliseconds 600
Probe 'after typing "second" and Enter'
Post-Enter $editor
Start-Sleep -Milliseconds 600
Probe 'after a second Enter (two blank lines at the end)'
foreach ($i in 1..2) { [W2]::PostMessage($editor, 0x0100, [IntPtr]0x26, [IntPtr]0x00480001) | Out-Null; [W2]::PostMessage($editor, 0x0101, [IntPtr]0x26, [IntPtr]0xC0480001) | Out-Null; Start-Sleep -Milliseconds 400 }
Probe 'after Up Up (on the line "second"?)'
[W2]::PostMessage($editor, 0x0100, [IntPtr]0x28, [IntPtr]0x00500001) | Out-Null; [W2]::PostMessage($editor, 0x0101, [IntPtr]0x28, [IntPtr]0xC0500001) | Out-Null
Start-Sleep -Milliseconds 500
Probe 'after Down (on the first blank line?)'
Stop-Process -Id $app.Id -Force
Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue


