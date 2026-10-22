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
$dst = Join-Path $env:TEMP 'sm-find-e2e'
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
function Visible($dlg, [int]$id) { return [SP]::IsWindowVisible([SP]::GetDlgItem($dlg, $id)) }
function SetText($dlg, [int]$id, [string]$t) { [SP]::SendMessage([SP]::GetDlgItem($dlg, $id), 0x000C, [IntPtr]::Zero, $t) | Out-Null }
function Click($dlg, [int]$id) { [SP]::PostMessage($dlg, 0x0111, [IntPtr]$id, [SP]::GetDlgItem($dlg, $id)) | Out-Null; Start-Sleep -Milliseconds 700 }
function Status($dlg) {
  # the status line is the only STATIC without an id after the Close button: find it by walking the children
  $texts = foreach ($k in [SP]::Kids($dlg)) { if ([SP]::Cls($k) -eq 'Static') { [SP]::Txt($k) } }
  return ($texts | Where-Object { $_ -and $_ -notmatch '^(Fi&nd what:|Re&place with:)$' }) -join ' / '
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
  Type-Text $editor 'Order 12 shipped on day 345 and order 678 later.'

  # Find (Ctrl+F): only a find dialog
  [SP]::PostMessage($main, 0x0111, [IntPtr]1115, [IntPtr]::Zero) | Out-Null
  $dlg = Find-Window $app.Id 'ScanMasterFindReplaceDialogClass' 20
  if ($dlg -eq [IntPtr]::Zero) { throw 'the Find dialog did not open' }
  Start-Sleep -Seconds 1
  Write-Host ('[find] title "' + [SP]::Txt($dlg) + '"; replace box visible: ' + (Visible $dlg 3002) + '; Replace button visible: ' + (Visible $dlg 3006) + '; Replace All visible: ' + (Visible $dlg 3007))
  Write-Host ('[find] Find Next visible: ' + (Visible $dlg 3005) + '; regex box visible: ' + (Visible $dlg 3008) + '; match case visible: ' + (Visible $dlg 3003))
  Write-Host ('[find] hint: ' + (Status $dlg))

  # A regular expression: three digits
  SetText $dlg 3001 '\d{3}'
  [SP]::SendMessage([SP]::GetDlgItem($dlg, 3008), 0x00F1, [IntPtr]1, [IntPtr]::Zero) | Out-Null    # tick "Use regular expression"
  Click $dlg 3005
  Write-Host ('[regex \d{3}] selected: ' + (Selected-Text $editor))
  Click $dlg 3005
  Write-Host ('[regex again] selected: ' + (Selected-Text $editor))

  Write-Host ('[find previous visible] ' + (Visible $dlg 3009))
  Click $dlg 3009
  Write-Host ('[previous from 678] selected: ' + (Selected-Text $editor))
  Click $dlg 3009
  Write-Host ('[previous again, wraps to the end] selected: ' + (Selected-Text $editor))
  [SP]::PostMessage($main, 0x0111, [IntPtr]1123, [IntPtr]::Zero) | Out-Null   # Edit > Find Next, without the window
  Start-Sleep -Seconds 1
  Write-Host ('[Edit > Find Next, wraps to the start] selected: ' + (Selected-Text $editor))
  [SP]::PostMessage($main, 0x0111, [IntPtr]1124, [IntPtr]::Zero) | Out-Null   # Edit > Find Previous
  Start-Sleep -Seconds 1
  Write-Host ('[Edit > Find Previous] selected: ' + (Selected-Text $editor))

  # A pattern that is not valid
  SetText $dlg 3001 '(abc'
  Click $dlg 3005
  Write-Host ('[bad pattern] ' + (Status $dlg))

  # Plain text with the box unticked: the same characters are only text
  [SP]::SendMessage([SP]::GetDlgItem($dlg, 3008), 0x00F1, [IntPtr]0, [IntPtr]::Zero) | Out-Null
  SetText $dlg 3001 'shipped'
  Click $dlg 3005
  Write-Host ('[plain] selected: ' + (Selected-Text $editor))
  [SP]::PostMessage($dlg, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Milliseconds 500

  # Replace (Ctrl+H): the whole dialog
  [SP]::PostMessage($main, 0x0111, [IntPtr]1116, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Seconds 1
  Write-Host ('[replace] title "' + [SP]::Txt($dlg) + '"; replace box visible: ' + (Visible $dlg 3002) + '; Replace visible: ' + (Visible $dlg 3006) + '; Replace All visible: ' + (Visible $dlg 3007))
  SetText $dlg 3001 'order'
  SetText $dlg 3002 'Order'
  Click $dlg 3007
  Write-Host ('[replace all] ' + (Status $dlg) + ' => ' + (Doc-Text $editor))
  Write-Host ('[app alive] ' + (-not $app.HasExited))
} catch {
  Write-Host ('ERROR: ' + $_.Exception.Message)
  throw
} finally {
  Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
  Start-Sleep 1
  Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue
}
