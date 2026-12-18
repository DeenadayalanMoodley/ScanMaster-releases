<#
.SYNOPSIS
    Shared helpers for driving an isolated, hidden portable copy of ScanMaster in end-to-end checks.
.DESCRIPTION
    Dot-source this file. Nothing here uses global keyboard or mouse input: commands are posted
    (WM_COMMAND) to the copy's own main window, keys (WM_KEYDOWN) to its editor window, and dialogs are
    filled by sending messages to their own controls. The copy runs from a scratch folder with a
    portable.marker, so it never touches the real settings, database or keys.
    Usage:
        . scripts\app-e2e-lib.ps1
        Start-Scratch -Dist D:\Projects\ScanMaster\dist\ScanMaster-rust -Name sm-x
        $p = Open-App 'C:\path\file.html'
        Run-Command 1013 ; Save-As-To 'C:\path\out.docx' ; Stop-App
#>
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class TB {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EnumProc c, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc c, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", EntryPoint="SendMessageW", CharSet=CharSet.Unicode)] public static extern IntPtr SendText(IntPtr h, uint m, IntPtr w, string l);
  [DllImport("user32.dll", EntryPoint="SendMessageW", CharSet=CharSet.Unicode)] public static extern IntPtr SendSb(IntPtr h, uint m, IntPtr w, StringBuilder l);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int how);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", EntryPoint="GetParent")] public static extern IntPtr Parent(IntPtr h);
  [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr h);
  public static List<IntPtr> Kids(IntPtr parent) { var l = new List<IntPtr>(); EnumChildWindows(parent, (h, x) => { l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static List<IntPtr> Tops(uint pid) { var l = new List<IntPtr>(); EnumWindows((h, x) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static string Cls(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  public static string Txt(IntPtr h) { var s = new StringBuilder(1024); GetWindowText(h, s, 1024); return s.ToString(); }
}
'@
$script:failed = 0
function Check([string]$name, [bool]$ok, [string]$detail = '') {
  if ($ok) { Write-Host "[ok]   $name" } else { $script:failed++; if ($detail.Length -gt 600) { $detail = $detail.Substring(0, 600) + '...' }; Write-Host "[FAIL] $name $detail" }
}
function Start-Scratch([string]$Dist, [string]$Name) {
  $script:dst = Join-Path $env:TEMP $Name
  if (Test-Path $script:dst) { Remove-Item $script:dst -Recurse -Force }
  New-Item -ItemType Directory $script:dst | Out-Null
  Copy-Item "$Dist\app" "$script:dst\app" -Recurse
  Set-Content "$script:dst\portable.marker" 'portable'
  $script:work = Join-Path $script:dst 'work'
  New-Item -ItemType Directory $script:work | Out-Null
}
# Sets settings in the scratch copy's database before it starts (e.g. prefs.confirm_overwrite = 0).
function Seed-Setting([string]$key, [string]$value) {
  $py = 'C:\Users\blind\AppData\Local\Programs\Python\Python312\python.exe'
  & $py -c "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute('CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT)'); c.execute('INSERT OR REPLACE INTO settings VALUES (?,?)',(sys.argv[2],sys.argv[3])); c.commit()" "$script:dst\scan_master.db" $key $value
}
# File > Save; answers the accessibility check's "go ahead and save it anyway" (what it said is kept in $script:lastCheck).
function Save-Now {
  Run-Command 1013 300
  $d = Wait-Dialog 3 'Accessibility*'
  if ($d -ne [IntPtr]::Zero) { $script:lastCheck = (([TB]::Kids($d) | Where-Object { [TB]::Cls($_) -eq 'Static' } | ForEach-Object { [TB]::Txt($_) }) -join ' '); [TB]::PostMessage($d, 0x0111, [IntPtr]7, [IntPtr]::Zero) | Out-Null }
  Start-Sleep -Milliseconds 1200
}
function Run-Command([int]$id, [int]$ms = 1200) { [TB]::PostMessage($script:main, 0x0111, [IntPtr]$id, [IntPtr]::Zero) | Out-Null; Start-Sleep -Milliseconds $ms }
function Send-Key([int]$vk) {
  [TB]::PostMessage($script:editor, 0x0100, [IntPtr]$vk, [IntPtr]1) | Out-Null
  [TB]::PostMessage($script:editor, 0x0101, [IntPtr]$vk, [IntPtr]0xC0000001L) | Out-Null
  Start-Sleep -Milliseconds 700
}
function Open-App([string]$file) {
  $args_ = if ($file) { "`"$file`"" } else { '' }
  $p = if ($args_) { Start-Process "$script:dst\app\ScanMaster.exe" -ArgumentList $args_ -PassThru } else { Start-Process "$script:dst\app\ScanMaster.exe" -PassThru }
  $child = $null
  for ($i = 0; $i -lt 300; $i++) {
    $child = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$script:dst*" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    if ($child) { break }
    Start-Sleep -Milliseconds 100
  }
  if (-not $child) { throw 'no app window' }
  $script:proc = $child
  $script:main = $child.MainWindowHandle
  [TB]::ShowWindow($script:main, 6) | Out-Null
  [TB]::ShowWindow($script:main, 0) | Out-Null
  Start-Sleep -Seconds 8
  $script:editor = [IntPtr]::Zero
  foreach ($k in [TB]::Kids($script:main)) { if ([TB]::Cls($k) -like 'Qt6*QWindowIcon') { $script:editor = $k; break } }
  if ($script:editor -eq [IntPtr]::Zero) { throw 'no editor window' }
  return $child
}
function Stop-App {
  Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$script:dst*" } | Stop-Process -Force
  Start-Sleep -Seconds 2
}
# Finds a top-level dialog of the copy (not the main window), waiting for it.
function Wait-Dialog([int]$seconds = 15, [string]$titleLike = '*') {
  for ($i = 0; $i -lt $seconds * 5; $i++) {
    foreach ($h in [TB]::Tops([uint32]$script:proc.Id)) {
      if ($h -eq $script:main -or -not [TB]::IsWindowVisible($h)) { continue }
      $c = [TB]::Cls($h)
      if ($c -match '^(IME|MSCTFIME|tooltips|Qt|_q_|OleDde|WorkerW|ScanMasterPdfProgress|ScanMasterRustSpike)') { continue }
      if ([TB]::Txt($h) -like $titleLike) { return $h }
    }
    Start-Sleep -Milliseconds 200
  }
  return [IntPtr]::Zero
}
# Fills a small form dialog (Sort, Go to Cell, ...): the n-th edit or list box gets the n-th value ($null leaves it), then OK.
function Form-Fill([IntPtr]$dlg, [object[]]$values, [switch]$Cancel) {
  $inputs = @(); foreach ($k in ([TB]::Kids($dlg) | Sort-Object { [TB]::GetDlgCtrlID($_) })) { $c = [TB]::Cls($k); if (($c -eq 'Edit' -or $c -eq 'ComboBox') -and [TB]::GetDlgCtrlID($k) -gt 0) { $inputs += $k } }
  for ($i = 0; $i -lt $values.Count -and $i -lt $inputs.Count; $i++) {
    if ($null -eq $values[$i]) { continue }
    if ([TB]::Cls($inputs[$i]) -eq 'Edit') { [TB]::SendText($inputs[$i], 0x000C, [IntPtr]::Zero, [string]$values[$i]) | Out-Null }
    else { [TB]::SendMessage($inputs[$i], 0x014E, [IntPtr][int]$values[$i], [IntPtr]::Zero) | Out-Null }
  }
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]$(if ($Cancel) { 2 } else { 1 }), [IntPtr]::Zero) | Out-Null
  Start-Sleep -Milliseconds 1200
}
# As Form-Fill, but sends the values and presses OK without waiting for the form to go.
function Form-Fill-Raw([IntPtr]$dlg, [object[]]$values) {
  $inputs = @(); foreach ($k in ([TB]::Kids($dlg) | Sort-Object { [TB]::GetDlgCtrlID($_) })) { $c = [TB]::Cls($k); if (($c -eq 'Edit' -or $c -eq 'ComboBox') -and [TB]::GetDlgCtrlID($k) -gt 0) { $inputs += $k } }
  for ($i = 0; $i -lt $values.Count -and $i -lt $inputs.Count; $i++) { if ([TB]::Cls($inputs[$i]) -eq 'Edit') { [TB]::SendText($inputs[$i], 0x000C, [IntPtr]::Zero, [string]$values[$i]) | Out-Null } else { [TB]::SendMessage($inputs[$i], 0x014E, [IntPtr][int]$values[$i], [IntPtr]::Zero) | Out-Null } }
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null
}
# Runs a command that opens a form, fills it, returns the form's title (and its control labels) for the report.
function Run-Form([int]$id, [object[]]$values, [switch]$Cancel) {
  [TB]::PostMessage($script:main, 0x0111, [IntPtr]$id, [IntPtr]::Zero) | Out-Null
  $d = Wait-Dialog 10
  if ($d -eq [IntPtr]::Zero) { Write-Host "[FAIL] command $id opened no form"; $script:failed++; return '' }
  $title = [TB]::Txt($d)
  $labels = (([TB]::Kids($d) | Where-Object { [TB]::Cls($_) -eq 'Static' } | ForEach-Object { [TB]::Txt($_) }) -join ' | ')
  Form-Fill $d $values -Cancel:$Cancel
  return "$title :: $labels"
}
# Presses a button of a window by its name, through UI Automation (the Vista-style dialogs ignore posted commands).
function Press-Button([IntPtr]$hwnd, [string]$name) {
  $root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
  $cond = New-Object System.Windows.Automation.AndCondition((New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name)), (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)))
  $b = $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
  if (-not $b) { return $false }
  $pat = $null
  if ($b.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pat)) { $pat.Invoke(); return $true }
  Write-Host "[warn] button '$name' has no Invoke pattern"
  return $false
}
function Combo-Items([IntPtr]$combo) {
  $n = [int][TB]::SendMessage($combo, 0x0146, [IntPtr]::Zero, [IntPtr]::Zero)
  for ($i = 0; $i -lt $n; $i++) { $sb = New-Object System.Text.StringBuilder 400; [TB]::SendSb($combo, 0x0148, [IntPtr]$i, $sb) | Out-Null; $sb.ToString() }
}
function Describe-Window([IntPtr]$h) {
  foreach ($k in [TB]::Kids($h)) { "{0,8} id={1,5} {2,-24} '{3}'" -f $k, [TB]::GetDlgCtrlID($k), [TB]::Cls($k), [TB]::Txt($k) }
}
# Save As through the real common dialog: types the full path into the file name box and presses Save.
function Save-As-To([string]$path, [int]$filterIndex = 0, [int]$nimasAnswer = 7) {
  $script:saveStart = Get-Date
  Run-Command 1014 300
  $dlg = Wait-Dialog 20
  if ($dlg -eq [IntPtr]::Zero) { Write-Host '[FAIL] no Save As dialog'; $script:failed++; return $false }
  $edit = [IntPtr]::Zero
  foreach ($k in [TB]::Kids($dlg)) { if ([TB]::Cls($k) -eq 'Edit' -and [TB]::GetDlgCtrlID($k) -eq 1148) { $edit = $k } }
  if ($edit -eq [IntPtr]::Zero) { foreach ($k in [TB]::Kids($dlg)) { if ([TB]::Cls($k) -eq 'Edit') { $edit = $k; break } } }
  if ($edit -eq [IntPtr]::Zero) { Write-Host '[FAIL] Save As has no file name box'; Describe-Window $dlg; $script:failed++; return $false }
  if ($filterIndex -gt 0) {
    # The dialog keeps its own filter index: choose the entry through UI Automation, as a person would.
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($dlg)
    $cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::ComboBox)
    $wanted = $null
    foreach ($c in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $cond)) {
      $ex = $null
      if ($c.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$ex)) {
        $ex.Expand(); Start-Sleep -Milliseconds 300
        $items = $c.FindAll([System.Windows.Automation.TreeScope]::Descendants, (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::ListItem)))
        if ($items.Count -gt 5) { $wanted = $items[$filterIndex - 1]; $sel = $wanted.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern); $sel.Select(); Start-Sleep -Milliseconds 300; try { $ex.Collapse() } catch {}; break }
        try { $ex.Collapse() } catch {}
      }
    }
    if (-not $wanted) { Write-Host '[warn] no file type list found' }
  }
  [TB]::SendText($edit, 0x000C, [IntPtr]::Zero, $path) | Out-Null   # WM_SETTEXT
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null   # IDOK
  # Answer what follows: the overwrite question, and NIMAS's "not ready for the NIMAC" question.
  $seen = @{}
  for ($i = 0; $i -lt 40; $i++) {
    Start-Sleep -Milliseconds 250
    foreach ($h in [TB]::Tops([uint32]$script:proc.Id)) {
      if ($h -eq $script:main -or $h -eq $dlg -or -not [TB]::IsWindowVisible($h) -or [TB]::Cls($h) -ne '#32770') { continue }
      if ($seen.ContainsKey([string]$h)) { continue }; $seen[[string]$h] = 1
      $t = [TB]::Txt($h)
      if ($t -like 'Confirm Save*') { Press-Button $h 'Yes' }
      elseif ($t -like 'Saving File*' -or $t -like 'Save*') { $script:lastBox = (([TB]::Kids($h) | Where-Object { [TB]::Cls($_) -eq 'Static' } | ForEach-Object { [TB]::Txt($_) }) -join ' '); Write-Host "       [message box '$t'] $script:lastBox"; [TB]::PostMessage($h, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null }
      elseif ($t -like 'Accessibility*') { $script:lastCheck = (([TB]::Kids($h) | Where-Object { [TB]::Cls($_) -eq 'Static' } | ForEach-Object { [TB]::Txt($_) }) -join ' '); Write-Host "       [accessibility check] $script:lastCheck"; [TB]::PostMessage($h, 0x0111, [IntPtr]7, [IntPtr]::Zero) | Out-Null }
      elseif ($t -like 'NIMAS*') { $script:lastNimasText = (Describe-Window $h) -join "`n"; [TB]::PostMessage($h, 0x0111, [IntPtr]$nimasAnswer, [IntPtr]::Zero) | Out-Null }
    }
  }
  # Saving runs in the background: wait until something has been written and has stopped growing.
  $dir = Split-Path $path
  $last = -1; $still = 0
  for ($i = 0; $i -lt 60 -and $still -lt 3; $i++) {
    Start-Sleep -Milliseconds 500
    $size = (Get-ChildItem $dir -Recurse -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
    $newer = (Get-ChildItem $dir -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTime -gt $script:saveStart } | Measure-Object).Count
    if ($newer -gt 0 -and $size -eq $last) { $still++ } else { $still = 0 }
    $last = $size
  }
  return $true
}
# Everything the app logged (and so said), as one string.
function Said { (Get-ChildItem $script:dst -Recurse -Include scanmaster.log,scanmaster.old -ErrorAction SilentlyContinue | ForEach-Object { Get-Content $_.FullName -Raw }) -join "`n" }
function Grid-Size {
  $element = [System.Windows.Automation.AutomationElement]::FromHandle($script:editor)
  $pattern = $element.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
  $e = $pattern.GetSelection()[0].GetEnclosingElement()
  $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
  while ($e) {
    $grid = $null
    if ($e.TryGetCurrentPattern([System.Windows.Automation.GridPattern]::Pattern, [ref]$grid)) { return "$($grid.Current.RowCount)x$($grid.Current.ColumnCount)" }
    $e = $walker.GetParent($e)
  }
  return '(not in a table)'
}
# The whole text the editor exposes to UI Automation (what a screen reader can read).
function Editor-Text {
  $element = [System.Windows.Automation.AutomationElement]::FromHandle($script:editor)
  $pattern = $element.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
  return $pattern.DocumentRange.GetText(-1)
}
function Selection-Text {
  $element = [System.Windows.Automation.AutomationElement]::FromHandle($script:editor)
  $pattern = $element.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
  return $pattern.GetSelection()[0].GetText(-1)
}
