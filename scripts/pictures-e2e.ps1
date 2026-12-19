<#
.SYNOPSIS
    Picture Properties, Check AI Description (with the question before sending) and Export as PDF in the built application.
.DESCRIPTION
    Runs an isolated copy (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no global keyboard or
    mouse input). The AI is a stand-in on this computer at 127.0.0.2, which the program treats as another machine, so
    it must ask before sending; the stand-in writes down every request it gets.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
$py = 'C:\Users\blind\AppData\Local\Programs\Python\Python312\python.exe'
$ID_PICTURE = 1431; $ID_CHECK_AI = 1432; $ID_EXPORT_PDF = 1433
$PURPOSE = 5121; $ALT = 5122
$port = 8765
Add-Type 'using System;using System.Runtime.InteropServices;public static class PicturesWin { [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr h); [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; } [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r); }'

function Kid([IntPtr]$dlg, [int]$id) { [TB]::Kids($dlg) | Where-Object { [TB]::GetDlgCtrlID($_) -eq $id } | Select-Object -First 1 }
function Box-Text([IntPtr]$h) { (([TB]::Kids($h) | Where-Object { [TB]::Cls($_) -eq 'Static' } | ForEach-Object { [TB]::Txt($_) }) -join ' ') }
function Answer([IntPtr]$h, [int]$button) { [TB]::PostMessage($h, 0x0111, [IntPtr]$button, [IntPtr]::Zero) | Out-Null; Start-Sleep -Milliseconds 800 }

Start-Scratch -Dist $Dist -Name 'sm-pictures'
$log = Join-Path $script:work 'requests.txt'
$server = Join-Path $script:work 'stand_in.py'
Set-Content $server @'
import http.server, json, sys
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get('content-length', 0)))
        with open(sys.argv[2], 'a') as f: f.write('%s %d images=%s\n' % (self.path, len(body), b'"images"' in body))
        out = json.dumps({'message': {'role': 'assistant', 'content': 'Red circle\nBlue square\nGreen triangle'}, 'done': True}).encode()
        self.send_response(200); self.send_header('content-type', 'application/json'); self.send_header('content-length', str(len(out))); self.end_headers(); self.wfile.write(out)
    def log_message(self, *a): pass
http.server.HTTPServer(('127.0.0.2', int(sys.argv[1])), H).serve_forever()
'@
$mock = Start-Process $py -ArgumentList '-I', "`"$server`"", $port, "`"$log`"" -PassThru -WindowStyle Hidden
& $py -c "import struct,zlib,sys; w=h=40; raw=b''.join(b'\x00'+b'\xdc\x14\x14'*w for _ in range(h)); c=lambda t,d: struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d)); open(sys.argv[1],'wb').write(b'\x89PNG\r\n\x1a\n'+c(b'IHDR',struct.pack('>IIBBBBB',w,h,8,2,0,0,0))+c(b'IDAT',zlib.compress(raw))+c(b'IEND',b''))" "$script:work\dot.png"
$page = Join-Path $script:work 'pictures.html'
Set-Content $page '<html><body><p><img src="dot.png" alt="A dot"></p><p>Some words after the picture.</p></body></html>' -Encoding utf8
foreach ($s in @{ 'prefs.ai_enabled' = '1'; 'prefs.ai_provider' = 'ollama'; 'prefs.ai_model_ollama' = 'stand-in'; 'prefs.ai_ollama_host' = "http://127.0.0.2:$port"; 'prefs.export_pdf_pictures' = '0' }.GetEnumerator()) { Seed-Setting $s.Key $s.Value }

try {
  Open-App $page | Out-Null

  # Picture Properties: mark it decorative.
  Run-Command $ID_PICTURE 300
  $d = Wait-Dialog 10 'Picture Properties'
  Check 'Picture Properties opens on the picture' ($d -ne [IntPtr]::Zero)
  if ($d -ne [IntPtr]::Zero) {
    $combo = Kid $d $PURPOSE
    if (-not $combo) { Write-Host ('  window: ' + (Box-Text $d)); Write-Host ('  text: ' + (Get-Content $page -Raw)); throw 'not the dialog' }
    # Every control lies wholly inside the window (run again with SCANMASTER_TEST_DPI=200 for a large display scaling).
    $outer = New-Object PicturesWin+Rect; [PicturesWin]::GetWindowRect($d, [ref]$outer) | Out-Null
    $outside = @([TB]::Kids($d) | Where-Object { $r = New-Object PicturesWin+Rect; [PicturesWin]::GetWindowRect($_, [ref]$r) | Out-Null; [TB]::IsWindowVisible($_) -and ($r.L -lt $outer.L -or $r.T -lt $outer.T -or $r.R -gt $outer.R -or $r.B -gt $outer.B) })
    Check "all of Picture Properties is visible ($($outer.R - $outer.L) by $($outer.B - $outer.T))" ($outside.Count -eq 0) ($outside | ForEach-Object { [TB]::Txt($_) })
    Check 'five purposes, informative chosen' (@(Combo-Items $combo).Count -eq 5 -and [int][TB]::SendMessage($combo, 0x0147, [IntPtr]::Zero, [IntPtr]::Zero) -eq 0)
    $sb = New-Object System.Text.StringBuilder 400; [TB]::SendSb((Kid $d $ALT), 0x000D, [IntPtr]400, $sb) | Out-Null
    Check 'the description is shown' ($sb.ToString() -eq 'A dot') $sb.ToString()
    [TB]::SendMessage($combo, 0x014E, [IntPtr]1, [IntPtr]::Zero) | Out-Null
    Answer $d 1
    Save-Now
    $saved = Get-Content $page -Raw
    Check 'saved as decorative, with an empty description' ($saved -match 'alt=""' -and $saved -match 'data-purpose="decorative"') $saved
    Run-Command $ID_PICTURE 300
    $d = Wait-Dialog 10 'Picture Properties'
    $combo = Kid $d $PURPOSE
    Check 'it is still decorative, with the description box off' ([int][TB]::SendMessage($combo, 0x0147, [IntPtr]::Zero, [IntPtr]::Zero) -eq 1 -and -not [PicturesWin]::IsWindowEnabled((Kid $d $ALT)))
    [TB]::SendMessage($combo, 0x014E, [IntPtr]4, [IntPtr]::Zero) | Out-Null
    [TB]::SendText((Kid $d $ALT), 0x000C, [IntPtr]::Zero, 'A red square') | Out-Null
    Answer $d 1
    Save-Now
    $saved = Get-Content $page -Raw
    Check 'changed to complex with a description' ($saved -match 'alt="A red square"' -and $saved -match 'data-purpose="complex"') $saved
  }

  # Check AI Description: No sends nothing, Yes sends the sample and reports.
  Run-Command $ID_CHECK_AI 300
  $q = Wait-Dialog 10 'Send to an online service?'
  Check 'it asks before sending' ($q -ne [IntPtr]::Zero)
  if ($q -ne [IntPtr]::Zero) {
    $text = Box-Text $q
    Check 'the question says what and to whom' ($text -match 'sample picture' -and $text -match 'Ollama.*stand-in') $text
    Answer $q 7
    Start-Sleep -Seconds 2
    Check 'No sends nothing' (-not (Test-Path $log))
  }
  Run-Command $ID_CHECK_AI 300
  $q = Wait-Dialog 10 'Send to an online service?'
  if ($q -ne [IntPtr]::Zero) { Answer $q 6 }
  $r = Wait-Dialog 30 'Check AI Description'
  $text = if ($r -ne [IntPtr]::Zero) { Box-Text $r } else { '' }
  Check 'Yes sends the picture' ((Test-Path $log) -and (Get-Content $log -Raw) -match 'images=True')
  Check 'the answer is reported as passed' ($text -match '^\s*Passed:') $text
  if ($r -ne [IntPtr]::Zero) { Answer $r 1 }

  # Export as PDF: the searchable one, then the remembered picture-only choice on a document with no scans.
  foreach ($kind in 'searchable', 'pictures') {
    if ($kind -eq 'pictures') { Stop-App; Seed-Setting 'prefs.export_pdf_pictures' '1'; Open-App $page | Out-Null }
    $out = Join-Path $script:work "$kind.pdf"
    Run-Command $ID_EXPORT_PDF 500
    $dlg = Wait-Dialog 20 'Export as PDF'
    Check "the export window opens ($kind)" ($dlg -ne [IntPtr]::Zero)
    if ($dlg -eq [IntPtr]::Zero) { continue }
    $edit = [TB]::Kids($dlg) | Where-Object { [TB]::Cls($_) -eq 'Edit' } | Select-Object -First 1
    [TB]::SendText($edit, 0x000C, [IntPtr]::Zero, $out) | Out-Null
    Answer $dlg 1
    $done = [IntPtr]::Zero
    for ($i = 0; $i -lt 60 -and $done -eq [IntPtr]::Zero; $i++) {
      foreach ($h in [TB]::Tops([uint32]$script:proc.Id)) { if ([TB]::IsWindowVisible($h) -and [TB]::Txt($h) -eq 'Export as PDF' -and (Box-Text $h) -match 'PDF was') { $done = $h } }
      Start-Sleep -Milliseconds 300
    }
    $text = if ($done -ne [IntPtr]::Zero) { Box-Text $done } else { '' }
    if ($kind -eq 'searchable') {
      Check 'a message says the PDF was exported' ($text -match 'was exported') $text
      Check 'the file is a PDF' ((Test-Path $out) -and ([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($out), 0, 5) -eq '%PDF-'))
    } else {
      Check 'the picture-only choice is remembered, and says why there is nothing to export' ($text -match 'no scanned page pictures' -and -not (Test-Path $out)) $text
    }
    if ($done -ne [IntPtr]::Zero) { Answer $done 1 }
  }
} finally {
  Stop-App
  Stop-Process -Id $mock.Id -Force -ErrorAction SilentlyContinue
}
if ($script:failed -gt 0) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
