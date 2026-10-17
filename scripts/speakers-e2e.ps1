<#
.SYNOPSIS
    End-to-end check of Tools > Detect Speakers with AI against a local Ollama model.
.DESCRIPTION
    Runs an isolated copy of dist\ScanMaster-rust (never your own install), seeds it to use a local Ollama model,
    types a short story with three speakers into the editor, runs the command, reads the characters it lists,
    applies the styles, then undoes once and runs it again to show that ONE undo took every style off.
    Uses posted messages to specific windows only (no global keyboard or mouse input).
    Needs: Ollama running with the model (default llama3.1:8b), and `python` on the PATH.
#>
param(
    [string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust',
    [string]$Model = 'llama3.1:8b',
    # A folder to save pictures of the window in (setup screen, and the characters found).
    [string]$ShotDir = '',
    # A text file to use instead of the built-in story (straight quotation marks; one paragraph per line).
    [string]$StoryFile = '',
    # After applying, check that this style exists in the copy's settings (for example 'Speaker 5': made on the spot).
    [string]$ExpectStyle = ''
)
$ErrorActionPreference = 'Stop'
$dst = Join-Path $env:TEMP 'sm-speakers-e2e'
if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
New-Item -ItemType Directory $dst | Out-Null
Copy-Item "$Dist\ScanMaster.exe", "$Dist\ScanMaster.UpdateHelper.exe" $dst
Copy-Item "$Dist\app" "$dst\app" -Recurse
Set-Content "$dst\portable.marker" 'portable'

# Seed: AI on, a local Ollama model.
$seed = Join-Path $dst 'seed.py'
@'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
c.execute("CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT)")
for k, v in [("prefs.ai_enabled", "1"), ("prefs.ai_provider", "ollama"), ("prefs.ai_model_ollama", sys.argv[2]), ("prefs.ai_model", sys.argv[2])]:
    c.execute("INSERT OR REPLACE INTO settings VALUES (?, ?)", (k, v))
c.commit()
'@ | Set-Content $seed -Encoding ascii
python $seed "$dst\scan_master.db" $Model
Remove-Item $seed

Add-Type -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class E2E {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr p, EnumProc c, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, StringBuilder l);
  public static List<IntPtr> Tops(uint pid) { var l = new List<IntPtr>(); EnumWindows((h, x) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static List<IntPtr> Kids(IntPtr parent) { var l = new List<IntPtr>(); EnumChildWindows(parent, (h, x) => { l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static string Cls(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  public static string Txt(IntPtr h) { var s = new StringBuilder(4096); GetWindowText(h, s, 4096); return s.ToString(); }
  public static string ListItem(IntPtr list, int i) { int n = SendMessage(list, 0x018A, (IntPtr)i, IntPtr.Zero).ToInt32(); var s = new StringBuilder(n + 2); SendMessage(list, 0x0189, (IntPtr)i, s); return s.ToString(); }
}
'@

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public class Shot {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint f);
}
'@
function Take-Shot($h, [string]$name) {
  if (-not $ShotDir) { return }
  New-Item -ItemType Directory -Force $ShotDir | Out-Null
  $r = New-Object Shot+RECT; [Shot]::GetWindowRect($h, [ref]$r) | Out-Null
  $bmp = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
  $g = [System.Drawing.Graphics]::FromImage($bmp); $hdc = $g.GetHdc(); [Shot]::PrintWindow($h, $hdc, 2) | Out-Null; $g.ReleaseHdc($hdc); $g.Dispose()
  $bmp.Save((Join-Path $ShotDir $name)); $bmp.Dispose()
}
function Find-Window([uint32]$procId, [string]$class, [int]$seconds = 20) {
  for ($i = 0; $i -lt $seconds * 2; $i++) {
    foreach ($h in [E2E]::Tops($procId)) { if ([E2E]::Cls($h) -eq $class -and [E2E]::IsWindowVisible($h)) { return $h } }
    Start-Sleep -Milliseconds 500
  }
  return [IntPtr]::Zero
}
function Type-Text($h, [string]$t) {
  foreach ($c in $t.ToCharArray()) {
    if ($c -eq "`n") {
      [E2E]::PostMessage($h, 0x0100, [IntPtr]0x0D, [IntPtr]0x001C0001) | Out-Null
      [E2E]::PostMessage($h, 0x0102, [IntPtr]0x0D, [IntPtr]0x001C0001) | Out-Null
      [E2E]::PostMessage($h, 0x0101, [IntPtr]0x0D, [IntPtr]0xC01C0001) | Out-Null
    } else { [E2E]::PostMessage($h, 0x0102, [IntPtr][int]$c, [IntPtr]1) | Out-Null }
    Start-Sleep -Milliseconds 12
  }
  Start-Sleep -Milliseconds 800
}
function Run-Dialog($app, $main, [string]$label) {
  [E2E]::PostMessage($main, 0x0111, [IntPtr]1515, [IntPtr]::Zero) | Out-Null   # Tools > Detect Speakers
  $dlg = Find-Window $app.Id 'ScanMasterSpeakerDetectDialogClass' 20
  if ($dlg -eq [IntPtr]::Zero) { throw "${label}: the dialog did not open" }
  Start-Sleep -Milliseconds 800
  Take-Shot $dlg "$($label -replace ' ','_')-1-setup.png"
  Write-Host ("[$label] info: " + ([E2E]::Txt([E2E]::GetDlgItem($dlg, 7401)) -replace "\s+", ' '))
  [E2E]::PostMessage([E2E]::GetDlgItem($dlg, 7406), 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null   # Detect Speakers
  $list = [E2E]::GetDlgItem($dlg, 7408)
  $start = Get-Date
  while (-not [E2E]::IsWindowVisible($list)) {
    if (((Get-Date) - $start).TotalSeconds -gt 240) { throw "${label}: no result after 240 s; status: " + [E2E]::Txt([E2E]::GetDlgItem($dlg, 7405)) }
    Start-Sleep -Seconds 2
  }
  Write-Host ("[$label] took {0:N0} s" -f ((Get-Date) - $start).TotalSeconds)
  $count = [E2E]::SendMessage($list, 0x018B, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()
  for ($i = 0; $i -lt $count; $i++) { Write-Host ("[$label] character: " + [E2E]::ListItem($list, $i)) }
  Take-Shot $dlg "$($label -replace ' ','_')-2-characters.png"
  Write-Host ("[$label] summary: " + ([E2E]::Txt([E2E]::GetDlgItem($dlg, 7413)) -replace "\s+", ' '))
  return $dlg
}

$story = "The kitchen was quiet until Mara came in, shaking rain from her coat.`n" +
  "`"You are late,`" said her father, Joseph, without looking up from the stove.`n" +
  "`"The bus broke down,`" Mara said. `"I walked the last two miles.`"`n" +
  "Her brother Daniel laughed from the doorway. `"You always have a story,`" he said.`n" +
  "`"It is not a story, Daniel,`" she answered. `"Look at my shoes.`"`n" +
  "Joseph finally turned. `"Sit down, both of you. Supper is ready.`""

if ($StoryFile) { $story = (Get-Content $StoryFile -Raw -Encoding UTF8).TrimEnd() -replace "`r`n", "`n" }
$proc = Start-Process "$dst\ScanMaster.exe" -PassThru
Start-Sleep -Seconds 9
$app = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $app) { 'no app window'; exit 1 }
try {
  $main = $app.MainWindowHandle
  $editor = [IntPtr]::Zero
  foreach ($k in [E2E]::Kids($main)) { if ([E2E]::Cls($k) -like 'Qt6*QWindowIcon') { $editor = $k; break } }
  if ($editor -eq [IntPtr]::Zero) { throw 'no editor window' }
  Type-Text $editor $story
  # What the editor holds now (UI Automation text), to see exactly what was typed.
  Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
  $tp = [System.Windows.Automation.AutomationElement]::FromHandle($editor).GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
  Write-Host ('[typed] ' + ($tp.DocumentRange.GetText(-1) -replace "`r", ' | '))

  $dlg = Run-Dialog $app $main 'first run'
  # Apply the styles (a message box then tells the result).
  [E2E]::PostMessage([E2E]::GetDlgItem($dlg, 7414), 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
  $box = Find-Window $app.Id '#32770' 20
  if ($box -ne [IntPtr]::Zero) {
    foreach ($k in [E2E]::Kids($box)) { if ([E2E]::Cls($k) -eq 'Static' -and [E2E]::Txt($k).Length -gt 5) { Write-Host ('[apply] message: ' + [E2E]::Txt($k)) } }
    [E2E]::PostMessage([E2E]::GetDlgItem($box, 1), 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null   # OK
  } else { Write-Host '[apply] no message box appeared' }
  Start-Sleep -Seconds 2
  Get-Content "$dst\scanmaster.log" | Where-Object { $_ -match '\[Speakers\]' } | ForEach-Object { Write-Host ('[log] ' + $_) }

  if ($ExpectStyle) {
    $check = Join-Path $dst 'check.py'
    @'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
print(c.execute("SELECT data FROM styles WHERE name = ? COLLATE NOCASE", (sys.argv[2],)).fetchone())
'@ | Set-Content $check -Encoding ascii
    Write-Host ("[style] " + $ExpectStyle + " in the settings: " + (python $check "$dst\scan_master.db" $ExpectStyle))
    Remove-Item $check
  }
  # One Undo, then run it again: nothing should be left styled, so nothing is "left alone".
  [E2E]::PostMessage($main, 0x0111, [IntPtr]1101, [IntPtr]::Zero) | Out-Null   # Edit > Undo
  Start-Sleep -Seconds 2
  $dlg = Run-Dialog $app $main 'after one undo'
  [E2E]::PostMessage($dlg, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null   # close the dialog
}
finally {
  Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
  Start-Sleep 1
  Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue
}
