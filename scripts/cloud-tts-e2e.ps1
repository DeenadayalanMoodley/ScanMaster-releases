<#
.SYNOPSIS
    Checks Preferences > Cloud TTS and cloud voices end to end against a local mock server.
.DESCRIPTION
    Runs an isolated portable copy of dist\ScanMaster-rust (never your own install) and a mock
    OpenAI-compatible speech server on this computer (python, port 18980). Adds a provider through
    Preferences > Cloud TTS, checks its voices are fetched and offered in the Engine list and in Speech
    Settings, picks a voice there and presses Test Voice (the mock must receive the speech request),
    saves a speech profile, restarts the app and checks the profile still has the cloud voice.
    Uses posted messages to specific windows and UI Automation reads only (no global keyboard or mouse input).
    Run it with Windows PowerShell or pwsh; needs `python` on the PATH.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [int]$Port = 18980)
$ErrorActionPreference = 'Stop'
$dst = Join-Path $env:TEMP 'sm-cloudtts-e2e'
Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" } | Stop-Process -Force -ErrorAction SilentlyContinue
if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
New-Item -ItemType Directory $dst | Out-Null
Copy-Item "$Dist\ScanMaster.exe", "$Dist\ScanMaster.UpdateHelper.exe" $dst
Copy-Item "$Dist\app" "$dst\app" -Recurse
Set-Content "$dst\portable.marker" 'portable'

# The mock service: GET /v1/audio/voices lists two voices; POST /v1/audio/speech answers a short tone as WAV.
$mock = Join-Path $env:TEMP 'sm-cloudtts-mock.py'
$log = Join-Path $env:TEMP 'sm-cloudtts-mock.log'
Remove-Item $log -ErrorAction SilentlyContinue
@'
import http.server, json, math, struct, sys
port = int(sys.argv[1]); log = sys.argv[2]
def wav(seconds=0.6, rate=24000):
    data = b''.join(struct.pack('<h', int(8000 * math.sin(2 * math.pi * 440 * i / rate))) for i in range(int(seconds * rate)))
    return b'RIFF' + struct.pack('<I', 36 + len(data)) + b'WAVEfmt ' + struct.pack('<IHHIIHH', 16, 1, 1, rate, rate * 2, 2, 16) + b'data' + struct.pack('<I', len(data)) + data
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def reply(self, status, ctype, body):
        self.send_response(status); self.send_header('Content-Type', ctype); self.send_header('Content-Length', str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_GET(self):
        open(log, 'a').write('GET ' + self.path + '\n')
        if self.path.endswith('/audio/voices'): self.reply(200, 'application/json', json.dumps({'voices': ['af_mock', 'am_mock']}).encode())
        else: self.reply(404, 'text/plain', b'no')
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get('Content-Length', 0)))
        open(log, 'a').write('POST ' + self.path + ' ' + body.decode('utf8', 'replace') + '\n')
        if self.path.endswith('/audio/speech'): self.reply(200, 'audio/wav', wav())
        else: self.reply(404, 'text/plain', b'no')
http.server.ThreadingHTTPServer(('127.0.0.1', port), H).serve_forever()
'@ | Set-Content $mock -Encoding ascii
$server = Start-Process python -ArgumentList $mock, $Port, $log -PassThru -WindowStyle Hidden

Add-Type -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class CT {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, StringBuilder l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, string l);
  public static List<IntPtr> Tops(uint pid) { var l = new List<IntPtr>(); EnumWindows((h, x) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) l.Add(h); return true; }, IntPtr.Zero); return l; }
  public static string Cls(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  public static string EditText(IntPtr h) { int n = SendMessage(h, 0x000E, IntPtr.Zero, IntPtr.Zero).ToInt32(); var s = new StringBuilder(n + 2); SendMessage(h, 0x000D, (IntPtr)(n + 1), s); return s.ToString(); }
  public static string ListText(IntPtr h, int i) { int n = SendMessage(h, 0x018A, (IntPtr)i, IntPtr.Zero).ToInt32(); if (n < 0) return ""; var s = new StringBuilder(n + 2); SendMessage(h, 0x0189, (IntPtr)i, s); return s.ToString(); }
  public static string ComboText(IntPtr h, int i) { int n = SendMessage(h, 0x0149, (IntPtr)i, IntPtr.Zero).ToInt32(); if (n < 0) return ""; var s = new StringBuilder(n + 2); SendMessage(h, 0x0148, (IntPtr)i, s); return s.ToString(); }
}
'@

Add-Type -TypeDefinition @'
using System; using System.Text; using System.Runtime.InteropServices;
public class TV {
  [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint a, bool i, uint pid);
  [DllImport("kernel32.dll")] static extern IntPtr VirtualAllocEx(IntPtr p, IntPtr a, UIntPtr n, uint t, uint pr);
  [DllImport("kernel32.dll")] static extern bool VirtualFreeEx(IntPtr p, IntPtr a, UIntPtr n, uint t);
  [DllImport("kernel32.dll")] static extern bool WriteProcessMemory(IntPtr p, IntPtr a, byte[] b, UIntPtr n, out UIntPtr w);
  [DllImport("kernel32.dll")] static extern bool ReadProcessMemory(IntPtr p, IntPtr a, byte[] b, UIntPtr n, out UIntPtr r);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  // The text of a tree row, read from the other process's memory.
  public static string Text(IntPtr tree, IntPtr item) {
    uint pid; GetWindowThreadProcessId(tree, out pid);
    IntPtr proc = OpenProcess(0x0038 | 0x0010, false, pid); // VM_OPERATION | VM_WRITE | VM_READ
    IntPtr mem = VirtualAllocEx(proc, IntPtr.Zero, (UIntPtr)1024, 0x3000, 0x04);
    try {
      var b = new byte[56];
      BitConverter.GetBytes(0x11u).CopyTo(b, 0);                       // TVIF_TEXT | TVIF_HANDLE
      BitConverter.GetBytes(item.ToInt64()).CopyTo(b, 8);
      BitConverter.GetBytes((mem + 256).ToInt64()).CopyTo(b, 24);       // pszText
      BitConverter.GetBytes(250).CopyTo(b, 32);                         // cchTextMax
      UIntPtr n; WriteProcessMemory(proc, mem, b, (UIntPtr)56, out n);
      SendMessage(tree, 0x113E, IntPtr.Zero, mem);                      // TVM_GETITEMW
      var t = new byte[500]; ReadProcessMemory(proc, mem + 256, t, (UIntPtr)500, out n);
      return Encoding.Unicode.GetString(t).Split((char)0)[0];
    } finally { VirtualFreeEx(proc, mem, UIntPtr.Zero, 0x8000); CloseHandle(proc); }
  }
  static IntPtr Next(IntPtr tree, int flag, IntPtr item) { return SendMessage(tree, 0x110A, (IntPtr)flag, item); }
  // The first row (depth first) whose text is `name`, or zero.
  public static IntPtr Find(IntPtr tree, string name) {
    for (IntPtr n = Next(tree, 0, IntPtr.Zero); n != IntPtr.Zero; n = Next(tree, 1, n)) {
      var f = FindUnder(tree, n, name); if (f != IntPtr.Zero) return f;
    }
    return IntPtr.Zero;
  }
  static IntPtr FindUnder(IntPtr tree, IntPtr node, string name) {
    if (Text(tree, node) == name) return node;
    for (IntPtr c = Next(tree, 4, node); c != IntPtr.Zero; c = Next(tree, 1, c)) {
      var f = FindUnder(tree, c, name); if (f != IntPtr.Zero) return f;
    }
    return IntPtr.Zero;
  }
  public static void Select(IntPtr tree, IntPtr item) { SendMessage(tree, 0x110B, (IntPtr)9, item); }   // TVM_SELECTITEM, TVGN_CARET
  public static IntPtr Selected(IntPtr tree) { return Next(tree, 9, IntPtr.Zero); }
}
'@

function Find-Window([uint32]$procId, [string]$class, [int]$seconds = 20) {
  for ($i = 0; $i -lt $seconds * 2; $i++) {
    foreach ($h in [CT]::Tops($procId)) { if ([CT]::Cls($h) -eq $class -and [CT]::IsWindowVisible($h)) { return $h } }
    Start-Sleep -Milliseconds 500
  }
  return [IntPtr]::Zero
}
function Item($dlg, [int]$id) { return [CT]::GetDlgItem($dlg, $id) }
function Command($dlg, [int]$id, [int]$code = 0) { [CT]::PostMessage($dlg, 0x0111, [IntPtr]($id + ($code -shl 16)), (Item $dlg $id)) | Out-Null }
function Set-Text($dlg, [int]$id, [string]$text) { [CT]::SendMessage((Item $dlg $id), 0x000C, [IntPtr]::Zero, $text) | Out-Null }
function Start-App {
  Start-Process "$dst\ScanMaster.exe" | Out-Null
  Start-Sleep -Seconds 9
  $p = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1
  if (-not $p) { throw 'no app window' }
  return $p
}
function Fail([string]$why) { throw $why }

$real = Start-App
try {
  $main = $real.MainWindowHandle
  # ---- Preferences > Cloud TTS > Add
  [CT]::PostMessage($main, 0x0111, [IntPtr]1513, [IntPtr]::Zero) | Out-Null            # Tools > Preferences
  $prefs = Find-Window $real.Id 'ScanMasterPreferencesDialogClass' 20
  if ($prefs -eq [IntPtr]::Zero) { Fail 'Preferences did not open' }
  $cats = Item $prefs 4301
  $names = 0..40 | ForEach-Object { [CT]::ListText($cats, $_) } | Where-Object { $_ }
  Write-Host ('[categories] ' + ($names -join ', '))
  $index = [Array]::IndexOf($names, 'Cloud TTS')
  if ($index -lt 0) { Fail 'no Cloud TTS category' }
  [CT]::SendMessage($cats, 0x0186, [IntPtr]$index, [IntPtr]::Zero) | Out-Null          # LB_SETCURSEL
  [CT]::SendMessage($prefs, 0x0111, [IntPtr](4301 + (1 -shl 16)), $cats) | Out-Null     # LBN_SELCHANGE
  Write-Host ('[page shown] Add button visible: ' + [CT]::IsWindowVisible((Item $prefs 5424)))
  if (-not [CT]::IsWindowVisible((Item $prefs 5424))) { Fail 'the Cloud TTS page is not shown' }
  Command $prefs 5424                                                                  # Add...
  $edit = Find-Window $real.Id 'ScanMasterCloudTtsEditClass' 10
  if ($edit -eq [IntPtr]::Zero) { Fail 'the add window did not open' }
  $kinds = Item $edit 7803
  Write-Host ('[services] ' + ((0..5 | ForEach-Object { [CT]::ComboText($kinds, $_) }) -join ' | '))
  [CT]::SendMessage($kinds, 0x014E, [IntPtr]1, [IntPtr]::Zero) | Out-Null              # OpenAI-compatible server
  [CT]::SendMessage($edit, 0x0111, [IntPtr](7803 + (1 -shl 16)), $kinds) | Out-Null
  Write-Host ('[info] ' + [CT]::EditText((Item $edit 7801)))
  Set-Text $edit 7805 'Mock TTS'
  Set-Text $edit 7809 "http://127.0.0.1:$Port/v1"
  Command $edit 7815                                                                   # Save (fetches the voices)
  for ($i = 0; $i -lt 40 -and [CT]::IsWindowVisible($edit); $i++) { Start-Sleep -Milliseconds 500 }
  if ([CT]::IsWindowVisible($edit)) { Fail ('the add window stayed open: ' + [CT]::EditText((Item $edit 7814))) }
  $row = [CT]::ListText((Item $prefs 5423), 0)
  Write-Host ("[provider row] $row")
  if ($row -notmatch 'Mock TTS, OpenAI-compatible server, 2 voices') { Fail 'the provider row is wrong' }
  Write-Host ('[status] ' + [CT]::EditText((Item $prefs 5427)))
  $engines = Item $prefs 4491
  $count = [CT]::SendMessage($engines, 0x0146, [IntPtr]::Zero, [IntPtr]::Zero).ToInt32()
  $list = (0..($count - 1) | ForEach-Object { [CT]::ComboText($engines, $_) })
  Write-Host ('[engine list] ' + ($list -join ' | '))
  if ($list -notcontains 'Cloud: Mock TTS') { Fail 'the Engine list does not offer the provider' }
  [CT]::PostMessage($prefs, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null         # close Preferences

  # ---- Speech Settings: pick the voice, test it, save a profile
  [CT]::PostMessage($main, 0x0111, [IntPtr]1648, [IntPtr]::Zero) | Out-Null
  $ss = Find-Window $real.Id 'ScanMasterSpeechSettingsDialogClass' 20
  if ($ss -eq [IntPtr]::Zero) { Fail 'Speech Settings did not open' }
  Start-Sleep -Seconds 2
  $tree = Item $ss 4201
  $voice = [TV]::Find($tree, 'af_mock')
  if ($voice -eq [IntPtr]::Zero) { Fail 'the voice af_mock is not in the voice tree' }
  if ([TV]::Find($tree, 'Mock TTS') -eq [IntPtr]::Zero) { Fail 'the provider Mock TTS is not in the voice tree' }
  Write-Host '[tree] Mock TTS > af_mock found'
  [TV]::Select($tree, $voice)
  Start-Sleep -Seconds 1
  Write-Host ('[selected] ' + [CT]::EditText((Item $ss 4202)))
  Command $ss 4207                                                                     # Test Voice
  for ($i = 0; $i -lt 40; $i++) { if ((Test-Path $log) -and ((Get-Content $log -Raw) -match 'POST /v1/audio/speech')) { break }; Start-Sleep -Milliseconds 500 }
  $seen = if (Test-Path $log) { Get-Content $log -Raw } else { '' }
  Write-Host ("[mock saw]`n$seen")
  if ($seen -notmatch 'POST /v1/audio/speech .*"voice":"af_mock"') { Fail 'the mock did not receive a speech request for af_mock' }
  Set-Text $ss 4216 'Cloud profile'
  Command $ss 4217                                                                     # Save Profile
  Start-Sleep -Seconds 2
  Write-Host ('[profiles] ' + [CT]::ComboText((Item $ss 4215), 0))
  [CT]::PostMessage($ss, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
  Start-Sleep -Seconds 1

  # ---- Restart: the profile keeps the cloud voice
  Stop-Process -Id $real.Id -Force
  Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" } | Stop-Process -Force -ErrorAction SilentlyContinue
  Start-Sleep -Seconds 2
  $real = Start-App
  $main = $real.MainWindowHandle
  [CT]::PostMessage($main, 0x0111, [IntPtr]1648, [IntPtr]::Zero) | Out-Null
  $ss = Find-Window $real.Id 'ScanMasterSpeechSettingsDialogClass' 20
  if ($ss -eq [IntPtr]::Zero) { Fail 'Speech Settings did not open after the restart' }
  Start-Sleep -Seconds 3
  $label = [CT]::EditText((Item $ss 4202))
  $tree = Item $ss 4201
  $isSelected = ([TV]::Selected($tree) -ne [IntPtr]::Zero) -and ([TV]::Text($tree, [TV]::Selected($tree)) -eq 'af_mock')
  Write-Host ("[after restart] label='$label' af_mock selected=$isSelected profile=" + [CT]::ComboText((Item $ss 4215), 0))
  if (-not $isSelected) { Fail 'the profile did not bring back the cloud voice' }
  Write-Host 'CLOUD TTS E2E PASSED'
} catch {
  Write-Host ('ERROR: ' + $_.Exception.Message)
  throw
} finally {
  Copy-Item "$dst\scanmaster.log" (Join-Path $env:TEMP 'cloudtts-e2e.log') -Force -ErrorAction SilentlyContinue
  Copy-Item "$dst\panic.log" (Join-Path $env:TEMP 'cloudtts-e2e.panic') -Force -ErrorAction SilentlyContinue
  Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dst*" } | Stop-Process -Force -ErrorAction SilentlyContinue
  Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue
  Start-Sleep 1
  Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue
}
