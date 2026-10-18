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
$dst = Join-Path $env:TEMP 'sm-spell-e2e'
if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
New-Item -ItemType Directory $dst | Out-Null
Copy-Item "$Dist\ScanMaster.exe", "$Dist\ScanMaster.UpdateHelper.exe" $dst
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

$paragraph = 'The quick brown fox jumps over the lazy dog. Then the old story thatgoes on and on for many years.'
$proc = Start-Process "$dst\ScanMaster.exe" -PassThru -RedirectStandardError (Join-Path $env:TEMP 'spell-edit-e2e.err') -RedirectStandardOutput (Join-Path $env:TEMP 'spell-edit-e2e.out')
Start-Sleep -Seconds 9
$app = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $app) { 'no app window'; exit 1 }
try {
  $main = $app.MainWindowHandle
  $editor = [IntPtr]::Zero
  foreach ($k in [SP]::Kids($main)) { if ([SP]::Cls($k) -like 'Qt6*QWindowIcon') { $editor = $k; break } }
  if ($editor -eq [IntPtr]::Zero) { throw 'no editor window' }
  Type-Text $editor $paragraph
  # Check from the top of the document.
  [SP]::PostMessage($editor, 0x0100, [IntPtr]0x24, [IntPtr]0x00470001) | Out-Null   # Home
  [SP]::PostMessage($editor, 0x0101, [IntPtr]0x24, [IntPtr]0xC0470001) | Out-Null
  [SP]::PostMessage($editor, 0x0100, [IntPtr]0x24, [IntPtr]0x00470001) | Out-Null    # again, to be sure of the start of the line
  Start-Sleep -Milliseconds 500
  Write-Host ('[typed]    ' + (Doc-Text $editor))

  [SP]::PostMessage($main, 0x0111, [IntPtr]1500, [IntPtr]::Zero) | Out-Null          # Tools > Spelling
  $script:procId = $app.Id; $dlg = Find-Window $app.Id 'ScanMasterSpellCheckDialogClass' 20
  if ($dlg -eq [IntPtr]::Zero) { throw 'the spelling dialog did not open' }
  $context = Wait-For-Context $dlg 'thatgoes'
  Write-Host ('[flagged]  word "' + [SP]::Txt([SP]::GetDlgItem($dlg, 3201)) + '", context "' + $context + '"')

  # Change the language in the dialog: it must not crash, and the check restarts.
  $combo = [SP]::Kids($dlg) | Where-Object { [SP]::Cls($_) -eq 'ComboBox' } | Select-Object -First 1
  foreach ($i in 0, 3, 1) {
    [SP]::SendMessage($combo, 0x014E, [IntPtr]$i, [IntPtr]::Zero) | Out-Null          # CB_SETCURSEL
    [SP]::PostMessage($dlg, 0x0111, [IntPtr](0x10000 + [SP]::GetDlgCtrlID($combo)), $combo) | Out-Null   # CBN_SELCHANGE
    Start-Sleep -Milliseconds 1500
    Write-Host ('[language ' + $i + '] app alive: ' + (-not $app.HasExited) + ', status: ' + [SP]::Txt([SP]::GetDlgItem($dlg, 3215)))
  }
  $context = Wait-For-Context $dlg 'thatgoes'
  # 1. Fix the missing space in the Context box.
  [SP]::SendMessage([SP]::GetDlgItem($dlg, 3203), 0x000C, [IntPtr]::Zero, $context.Replace('thatgoes', 'that goes')) | Out-Null   # WM_SETTEXT
  Click $dlg 3211
  Start-Sleep 2; Write-Host ('[alive after Change] ' + (-not $app.HasExited))
  Write-Host ('[status]   ' + [SP]::Txt([SP]::GetDlgItem($dlg, 3215)))
  Write-Host ('[after 1]  ' + (Doc-Text $editor))
  Write-Host ('[alive after read] ' + (-not $app.HasExited))
  Write-Host ('[status]   ' + [SP]::Txt([SP]::GetDlgItem($dlg, 3215)))
  # Undo puts it back, and the checker comes back to the same word.
  Click $dlg 3214
  Write-Host ('[undone]   ' + (Doc-Text $editor))
  $context = Wait-For-Context $dlg 'thatgoes'

  Write-Host ('[before 2] word "' + [SP]::Txt([SP]::GetDlgItem($dlg, 3201)) + '" status "' + [SP]::Txt([SP]::GetDlgItem($dlg, 3215)) + '"')
  Write-Host ('[buttons enabled] change ' + [SP]::IsWindowEnabled([SP]::GetDlgItem($dlg, 3211)) + ' undo ' + [SP]::IsWindowEnabled([SP]::GetDlgItem($dlg, 3214)) + ' visible ' + [SP]::IsWindowVisible([SP]::GetDlgItem($dlg, 3211)))
  # 2. Type the fix over the flagged word.
  [SP]::SendMessage([SP]::GetDlgItem($dlg, 3201), 0x000C, [IntPtr]::Zero, 'that goes') | Out-Null
  Click $dlg 3211
  Write-Host ('[status 2] ' + [SP]::Txt([SP]::GetDlgItem($dlg, 3215)))
  Write-Host ('[after 2]  ' + (Doc-Text $editor))
  [SP]::PostMessage($dlg, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null           # close
} catch {
  Write-Host ('ERROR: ' + $_.Exception.Message)
  Write-Host $_.ScriptStackTrace
  throw
} finally {
  # Keep the copy's log: it says what the program did if the test fails.
  Start-Sleep 2
  Copy-Item "$dst\scanmaster.log" (Join-Path $env:TEMP 'spell-edit-e2e.log') -Force -ErrorAction SilentlyContinue
  Copy-Item "$dst\panic.log" (Join-Path $env:TEMP 'spell-edit-e2e.panic') -Force -ErrorAction SilentlyContinue
  $alive = -not $app.HasExited
  Write-Host ('[app] still running at the end: ' + $alive)
  Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
  Start-Sleep 1
  Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue
}
