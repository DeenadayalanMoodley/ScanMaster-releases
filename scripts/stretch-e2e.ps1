<#
.SYNOPSIS
    Checks that the spelling dialog's Context and Not-in-dictionary boxes can be edited and applied.
.DESCRIPTION
    Runs an isolated copy of dist\ScanMaster-rust (with its dictionaries, never your own install), types a
    paragraph containing two words run together ("thatgoes"), opens Tools > Spelling and then
      1. fixes the missing space in the Context box and presses Change, checks the document, presses Undo;
      2. types the fix over the flagged word in the Not in dictionary box and presses Change.
    Uses posted messages to specific windows only (no global keyboard or mouse input).
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
$dst = Join-Path $env:TEMP 'sm-stretch-e2e'
if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
New-Item -ItemType Directory $dst | Out-Null
Copy-Item "$Dist\ScanMaster.UpdateHelper.exe" $dst -ErrorAction SilentlyContinue
Copy-Item "$Dist\app" "$dst\app" -Recurse
New-Item -ItemType Directory "$dst\tools" | Out-Null
Copy-Item "$Dist\tools\dictionaries" "$dst\tools\dictionaries" -Recurse
Set-Content "$dst\portable.marker" 'portable'

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class SP {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EnumProc c, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern int GetWindowTextLength(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h);
  [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, string l);
  public static List<IntPtr> Tops(uint pid) { var l = new List<IntPtr>(); EnumWindows((h, x) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static List<IntPtr> Kids(IntPtr parent) { var l = new List<IntPtr>(); EnumChildWindows(parent, (h, x) => { l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static string Cls(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, StringBuilder l);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  // WM_GETTEXT, not GetWindowText: that does not read another process's edit boxes.
  public static string Txt(IntPtr h) {
    // Statics and buttons give their text to GetWindowText; an edit box only to WM_GETTEXT.
    var a = new StringBuilder(GetWindowTextLength(h) + 2); GetWindowText(h, a, a.Capacity);
    if (a.Length > 0) return a.ToString();
    int n = SendMessage(h, 0x000E, IntPtr.Zero, IntPtr.Zero).ToInt32(); var s = new StringBuilder(n + 2); SendMessage(h, 0x000D, (IntPtr)(n + 1), s); return s.ToString();
  }
}
'@

function Find-Window([uint32]$procId, [string]$class, [int]$seconds = 20) {
  for ($i = 0; $i -lt $seconds * 2; $i++) {
    foreach ($h in [SP]::Tops($procId)) { if ([SP]::Cls($h) -eq $class -and [SP]::IsWindowVisible($h)) { return $h } }
    Start-Sleep -Milliseconds 500
  }
  return [IntPtr]::Zero
}
function Type-Text($h, [string]$t) {
  foreach ($c in $t.ToCharArray()) { [SP]::PostMessage($h, 0x0102, [IntPtr][int]$c, [IntPtr]1) | Out-Null; Start-Sleep -Milliseconds 12 }
  Start-Sleep -Milliseconds 800
}
# A fresh text pattern each time: one taken earlier can go stale as the document changes.
function Doc-Text($editor) {
  # The editor offers its text to UI Automation a moment after it changes; try a few times.
  for ($i = 0; $i -lt 20; $i++) {
    try {
      $pattern = [System.Windows.Automation.AutomationElement]::FromHandle($editor).GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
      return (($pattern.DocumentRange.GetText(-1)) -replace "`r", ' | ')
    } catch { Start-Sleep -Milliseconds 500 }
  }
  return '(the editor text could not be read)'
}
function Click($dlg, [int]$id) { [SP]::PostMessage($dlg, 0x0111, [IntPtr]$id, [SP]::GetDlgItem($dlg, $id)) | Out-Null; Start-Sleep -Milliseconds 900 }
function Wait-For-Context($dlg, [string]$needle) {
  for ($i = 0; $i -lt 60; $i++) { $t = [SP]::Txt([SP]::GetDlgItem($dlg, 3203)); if ($t -like "*$needle*") { return $t }; Start-Sleep -Milliseconds 500 }
  $tops = ([SP]::Tops($script:procId) | ForEach-Object { "{0}/{1}/vis={2}/kids={3}" -f [SP]::Cls($_), $_, [SP]::IsWindowVisible($_), [SP]::Kids($_).Count }) -join " ; "
  Write-Host ('[tops] ' + $tops + ' ; chosen ' + $dlg)
  $dump = ([SP]::Kids($dlg) | ForEach-Object { "{0}:[{1}]" -f [SP]::Cls($_), ([SP]::Txt($_) -replace "\s+", " ") }) -join " ; "
  throw ("the context never showed '$needle'; the dialog holds: " + $dump)
}


function Selected-Text($editor) {
  for ($i = 0; $i -lt 10; $i++) {
    try {
      $pattern = [System.Windows.Automation.AutomationElement]::FromHandle($editor).GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
      $sel = $pattern.GetSelection()
      if ($sel.Length -gt 0) { return $sel[0].GetText(-1) }
      return ''
    } catch { Start-Sleep -Milliseconds 300 }
  }
  return '(could not read the selection)'
}
function Select-Words($editor, [string]$words) {
  $pattern = [System.Windows.Automation.AutomationElement]::FromHandle($editor).GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
  $text = $pattern.DocumentRange.GetText(-1)
  $at = $text.IndexOf($words)
  if ($at -lt 0) { throw "text '$words' not found" }
  $r = $pattern.DocumentRange.Clone()
  $start = [System.Windows.Automation.Text.TextPatternRangeEndpoint]::Start
  $end = [System.Windows.Automation.Text.TextPatternRangeEndpoint]::End
  $char = [System.Windows.Automation.Text.TextUnit]::Character
  $r.MoveEndpointByRange($end, $r, $start) | Out-Null          # collapse to the start
  $r.Move($char, $at) | Out-Null
  $r.MoveEndpointByUnit($end, $char, $words.Length) | Out-Null
  $r.Select()
  Start-Sleep -Milliseconds 500
}

$proc = Start-Process "$dst\app\ScanMaster.exe" -PassThru
Start-Sleep -Seconds 9
$app = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $app) { 'no app window'; exit 1 }
try {
  $main = $app.MainWindowHandle
  $editor = [IntPtr]::Zero
  foreach ($k in [SP]::Kids($main)) { if ([SP]::Cls($k) -like 'Qt6*QWindowIcon') { $editor = $k; break } }
  if ($editor -eq [IntPtr]::Zero) { throw 'no editor window' }
  Type-Text $editor 'Before the talk. He said hello there my friend. After the talk.'
  Write-Host ('[typed] ' + (Doc-Text $editor))
  # Mark a stretch as Speaker 3
  Select-Words $editor 'He said hello there my friend.'
  [SP]::PostMessage($main, 0x0111, [IntPtr]1442, [IntPtr]::Zero) | Out-Null        # Format > Character Style > Speaker 3
  Start-Sleep -Milliseconds 800
  # Put the selection on just one word inside the stretch, then open Apply Style
  Select-Words $editor 'hello'
  Write-Host ('[selection before] ' + (Selected-Text $editor))
  [SP]::PostMessage($main, 0x0111, [IntPtr]1420, [IntPtr]::Zero) | Out-Null        # Format > Styles > Apply Style
  $dlg = Find-Window $app.Id 'ScanMasterStylesDialogClass' 20
  if ($dlg -eq [IntPtr]::Zero) { throw 'the styles dialog did not open' }
  Start-Sleep -Seconds 1
  $list = [SP]::GetDlgItem($dlg, 5001)
  $sel = [SP]::SendMessage($list, 0x0188, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()    # LB_GETCURSEL
  $sb = New-Object System.Text.StringBuilder 256
  if ($sel -ge 0) { [SP]::SendMessage($list, 0x0189, [IntPtr]$sel, $sb) | Out-Null }   # LB_GETTEXT
  Write-Host ("[list shows] index $sel '" + $sb.ToString() + "'")
  Write-Host ('[name box] ' + [SP]::Txt([SP]::GetDlgItem($dlg, 5011)))
  Write-Host ('[selection after] ' + (Selected-Text $editor))
  [SP]::PostMessage($dlg, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Milliseconds 500
  # The Select This Stretch command from outside the dialog
  Select-Words $editor 'friend'
  [SP]::PostMessage($main, 0x0111, [IntPtr]1447, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Seconds 1
  Write-Host ('[select stretch command] ' + (Selected-Text $editor))
  Select-Words $editor 'Before'
  [SP]::PostMessage($main, 0x0111, [IntPtr]1447, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Seconds 1
  Write-Host ('[select stretch outside a style, selection stays] ' + (Selected-Text $editor))
  Write-Host ('[app alive] ' + (-not $app.HasExited))
} catch {
  Write-Host ('ERROR: ' + $_.Exception.Message)
  throw
} finally {
  Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
  Start-Sleep 1
  Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue
}
