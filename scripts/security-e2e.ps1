<#
.SYNOPSIS
    Checks the 2.72.0 protections in the real app: a test update feed variable is ignored, links that
    would run a program are left out of exported Word/EPUB/DAISY files, and huge or crafted files
    give a message instead of a hang or crash.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
$py = 'C:\Users\blind\AppData\Local\Programs\Python\Python312\python.exe'
Start-Scratch -Dist $Dist -Name 'sm-security'
Seed-Setting 'prefs.confirm_overwrite' '0'
$w = $script:work
# What the first message box of ours says, whether the program is still alive, and its peak memory.
function Open-Crafted([string]$file, [int]$seconds = 60) {
  $p = Start-Process "$script:dst\app\ScanMaster.exe" -ArgumentList "`"$file`"" -PassThru
  $main = [IntPtr]::Zero; $t0 = Get-Date; $maxWs = 0
  while (((Get-Date) - $t0).TotalSeconds -lt $seconds) {
    Start-Sleep -Milliseconds 500
    $child = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$script:dst*" } | Select-Object -First 1
    if (-not $child) { return @{ alive = $false; msg = 'PROCESS GONE'; ws = $maxWs; secs = ((Get-Date) - $t0).TotalSeconds } }
    $maxWs = [Math]::Max($maxWs, [int]($child.WorkingSet64 / 1MB))
    $script:proc = $child
    if ($child.MainWindowHandle -ne 0 -and $main -eq [IntPtr]::Zero) { $main = $child.MainWindowHandle; [TB]::ShowWindow($main, 6) | Out-Null; [TB]::ShowWindow($main, 0) | Out-Null }
    foreach ($h in [TB]::Tops([uint32]$child.Id)) {
      if ([TB]::IsWindowVisible($h) -and [TB]::Cls($h) -eq '#32770') {
        $msg = (([TB]::Kids($h) | Where-Object { [TB]::Cls($_) -eq 'Static' } | ForEach-Object { [TB]::Txt($_) }) -join ' ').Trim()
        [TB]::PostMessage($h, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null
        Start-Sleep -Milliseconds 800
        return @{ alive = $true; msg = "$msg"; ws = $maxWs; secs = ((Get-Date) - $t0).TotalSeconds }
      }
    }
    if ($main -ne [IntPtr]::Zero -and ((Get-Date) - $t0).TotalSeconds -gt 25) { break }
  }
  return @{ alive = $true; msg = $null; ws = $maxWs; secs = ((Get-Date) - $t0).TotalSeconds }
}
function Show-Result([string]$name, $r) { Write-Host ("       {0}: alive={1} after {2:N0}s, peak {3} MB, said: {4}" -f $name, $r.alive, $r.secs, $r.ws, $r.msg) }

# ---- 1. a test update feed variable is ignored: nothing may ask this local server
$srv = Join-Path $w 'feed-server.py'
@'
import http.server, sys
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        open(sys.argv[1], "a").write(self.path + "\n")
        body = b'[{"tag_name":"v99.0.0","prerelease":false,"draft":false,"assets":[]}]'
        self.send_response(200); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def log_message(self, *a): pass
http.server.HTTPServer(("127.0.0.1", 18765), H).serve_forever()
'@ | Set-Content $srv
$server = Start-Process $py -ArgumentList '-I', "`"$srv`"", "`"$(Join-Path $w 'hits.txt')`"" -PassThru -WindowStyle Hidden
Start-Sleep 1
$env:SCANMASTER_UPDATE_FEED = 'http://127.0.0.1:18765/releases'
$plain = Join-Path $w 'plain.html'; Set-Content $plain '<html><body><p>hi</p></body></html>'
try {
  $null = Open-App $plain
  try {
    Run-Command 1704 9000
    $d = Wait-Dialog 5
    if ($d -ne [IntPtr]::Zero) { Write-Host ("       update check said: " + ((([TB]::Kids($d) | Where-Object { [TB]::Cls($_) -eq 'Static' } | ForEach-Object { [TB]::Txt($_) }) -join ' '))) }
  } finally { Stop-App }
} finally { Remove-Item Env:\SCANMASTER_UPDATE_FEED; Stop-Process -Id $server.Id -Force }
$hits = if (Test-Path (Join-Path $w 'hits.txt')) { Get-Content (Join-Path $w 'hits.txt') } else { @() }
Check 'a released copy ignores SCANMASTER_UPDATE_FEED (the local feed was never asked)' ($hits.Count -eq 0) ($hits -join ',')

# ---- 2. links that would run a program or open a file are left out of exports
$bad = '<html><body><h1>Links</h1><p><a href="javascript:alert(1)">js</a> <a href="file:///C:/Windows/System32/calc.exe">file</a> <a href="vbscript:x">vb</a> <a href="ms-msdt:/id x">msdt</a> <a href="https://ok.example/page">good</a> <a href="mailto:a@b.example">mail</a></p></body></html>'
$badFile = Join-Path $w 'links.html'; Set-Content $badFile $bad -Encoding utf8
New-Item -ItemType Directory (Join-Path $w 'lk') | Out-Null
Set-Content (Join-Path $w 'lk\d3.opf') '<package><manifest><item media-type="application/x-dtbncx+xml"/></manifest></package>'
$null = Open-App $badFile
try { foreach ($t in 'lk\x.docx','lk\x.epub','lk\x.odt','lk\x.rtf','lk\x.html','lk\x.md','lk\d3.opf') { $null = Save-As-To (Join-Path $w $t) 0 } } finally { Stop-App }
Add-Type -AssemblyName System.IO.Compression.FileSystem
function Zip-Text([string]$zip) { $z = [IO.Compression.ZipFile]::OpenRead($zip); try { ($z.Entries | Where-Object { $_.Length -lt 4MB } | ForEach-Object { $s = New-Object IO.StreamReader($_.Open()); try { $s.ReadToEnd() } finally { $s.Dispose() } }) -join "`n" } finally { $z.Dispose() } }
$danger = 'javascript:|vbscript:|file:|ms-msdt:|calc\.exe'
foreach ($e in 'docx','epub','odt') {
  $f = Join-Path $w "lk\x.$e"
  if (Test-Path $f) { $t = Zip-Text $f; Check "$e has no dangerous link" (-not ($t -match $danger)) (([regex]::Matches($t, $danger) | Select-Object -First 3 | ForEach-Object { $_.Value }) -join ','); Check "$e keeps the good link" ($t -match 'https://ok.example/page') }
  else { Check "$e saved" $false 'missing' }
}
foreach ($e in 'rtf','html','md') {
  $f = Join-Path $w "lk\x.$e"
  if (Test-Path $f) { $t = Get-Content $f -Raw; Check "$e has no dangerous link" (-not ($t -match $danger)) (([regex]::Matches($t, $danger) | Select-Object -First 3 | ForEach-Object { $_.Value }) -join ',') }
  else { Check "$e saved" $false 'missing' }
}
$all = (Get-ChildItem (Join-Path $w 'lk') -File | Where-Object { $_.Extension -in '.xml','.ncx','.opf','.html','.smil' } | ForEach-Object { Get-Content $_.FullName -Raw }) -join "`n"
Check 'DAISY 3 has no dangerous link' (-not ($all -match $danger)) (([regex]::Matches($all, $danger) | Select-Object -First 3 | ForEach-Object { $_.Value }) -join ',')
Check 'DAISY 3 was written' ($all -match 'Links') ''

# ---- 3. huge and crafted files give a message, not a hang or a crash
$big = Join-Path $w 'huge.txt'
fsutil file createnew $big 570000000 | Out-Null
$r = Open-Crafted $big 60; Show-Result 'a 570 MB text file' $r
Check 'huge text file: refused with a message, program alive' ($r.alive -and $r.msg) "$($r.msg)"
Stop-App; Remove-Item $big -Force
$many = Join-Path $w 'many.html'
& $py -I -c "open(r'$many','w').write('<html><body>' + '<p>x</p>'*500500 + '</body></html>')"
$r = Open-Crafted $many 90; Show-Result '500,500 paragraphs' $r
Check 'half a million paragraphs: refused with a message, program alive' ($r.alive -and $r.msg) "$($r.msg)"
Stop-App
$epub = Join-Path $w 'repeat.epub'
$epubPy = Join-Path $w 'mkepub.py'
@"
import zipfile
z = zipfile.ZipFile(r'$epub','w')
z.writestr('mimetype','application/epub+zip',zipfile.ZIP_STORED)
z.writestr('META-INF/container.xml','<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="c.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
z.writestr('c.opf','<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="i"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="i">x</dc:identifier><dc:title>Repeat</dc:title><dc:language>en</dc:language></metadata><manifest><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/></manifest><spine>' + '<itemref idref="c1"/>'*20000 + '</spine></package>')
z.writestr('c1.xhtml','<html xmlns="http://www.w3.org/1999/xhtml"><body><p>ONLYONCE chapter text</p></body></html>')
z.close()
"@ | Set-Content $epubPy
& $py -I $epubPy
$null = Open-App $epub
try { $null = Save-As-To (Join-Path $w 'repeat.html') 0 } finally { Stop-App }
$h = if (Test-Path (Join-Path $w 'repeat.html')) { Get-Content (Join-Path $w 'repeat.html') -Raw } else { '' }
Check 'repeated chapter is read once' (([regex]::Matches($h, 'ONLYONCE')).Count -eq 1) "$(([regex]::Matches($h, 'ONLYONCE')).Count) times"
# a Word file that expands to a huge document.xml (a zip bomb)
$bomb = Join-Path $w 'bomb.docx'
$bombPy = Join-Path $w 'mkbomb.py'
@"
import zipfile
z = zipfile.ZipFile(r'$bomb','w',zipfile.ZIP_DEFLATED)
z.writestr('[Content_Types].xml','<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>')
z.writestr('_rels/.rels','<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>')
with z.open('word/document.xml','w', force_zip64=True) as f:
    f.write(b'<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>')
    chunk = b'<w:p><w:r><w:t>aaaaaaaaaaaaaaaaaaaaaaaa</w:t></w:r></w:p>' * 20000
    for i in range(700):
        f.write(chunk)
    f.write(b'</w:body></w:document>')
z.close()
"@ | Set-Content $bombPy
& $py -I $bombPy
Write-Host "       bomb.docx is $([int]((Get-Item $bomb).Length/1KB)) KB on disk"
$r = Open-Crafted $bomb 120; Show-Result 'zip-bomb docx (about 1.5 GB of XML)' $r
Check 'zip bomb: alive' $r.alive; Stop-App
$bytes = New-Object byte[] 5000; (New-Object Random 7).NextBytes($bytes)
foreach ($e in 'docx','epub','odt','pdf','rtf','smdx','doc','zip','html') {
  $f = Join-Path $w "random.$e"; [IO.File]::WriteAllBytes($f, $bytes)
  $r = Open-Crafted $f 30; Show-Result "random bytes as .${e}" $r
  Check "random .${e}: alive" $r.alive; Stop-App
}
$rtf = Join-Path $w 'deep.rtf'; & $py -I -c "open(r'$rtf','w').write('{\\rtf1 ' + '{'*200000 + 'x' + '}'*200000 + '}')"
$r = Open-Crafted $rtf 60; Show-Result 'RTF nested 200,000 deep' $r; Check 'deep RTF: alive' $r.alive; Stop-App
$deep = Join-Path $w 'deep.html'; & $py -I -c "open(r'$deep','w').write('<html><body>' + '<div>'*200000 + 'x' + '</div>'*200000 + '</body></html>')"
$r = Open-Crafted $deep 60; Show-Result 'HTML nested 200,000 deep' $r; Check 'deep HTML: alive' $r.alive; Stop-App
$said = Said
Write-Host '---- warnings, errors, panics in the log:'
($said -split "`n") | Where-Object { $_ -match 'WRN|ERR|panic|PANIC' } | Select-Object -First 30 | ForEach-Object { Write-Host "  $_" }
Write-Host "failed: $script:failed"
exit $script:failed
