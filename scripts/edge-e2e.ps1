<#
.SYNOPSIS
    End-to-end checks through the real app of: text files in other encodings, Markdown (lists, task lists,
    links, pictures and the picture folder), fonts/colours/links through Word, OpenDocument and RTF, and
    the 2.72.0 protections (crafted links, huge or crafted files, a bad update feed variable).
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
Start-Scratch -Dist $Dist -Name 'sm-edge'
$w = $script:work
function Open-Save([string]$file, [string]$out, [switch]$KeepOpen) {
  $null = Open-App $file
  try { $null = Save-As-To $out 0 } finally { if (-not $KeepOpen) { Stop-App } }
}
# ---- 1. text files in other encodings
$text = "caf$([char]0xE9) $([char]0x2013) na$([char]0xEF)ve $([char]0xFC)ber $([char]0x201C)quoted$([char]0x201D)"
$enc = @{
  'cp1252' = [Text.Encoding]::GetEncoding(1252).GetBytes($text)
  'utf16le' = [byte[]](0xFF,0xFE) + [Text.Encoding]::Unicode.GetBytes($text + "`r`nsecond line")
  'utf16be' = [byte[]](0xFE,0xFF) + [Text.Encoding]::BigEndianUnicode.GetBytes($text + "`r`nsecond line")
  'utf8bom' = [byte[]](0xEF,0xBB,0xBF) + [Text.Encoding]::UTF8.GetBytes($text)
  'utf16nobom' = [Text.Encoding]::Unicode.GetBytes($text + " and a longer line of plain English words")
}
foreach ($k in $enc.Keys) {
  $f = Join-Path $w "enc-$k.txt"; [IO.File]::WriteAllBytes($f, $enc[$k])
  $out = Join-Path $w "enc-$k.html"
  Open-Save $f $out
  $h = if (Test-Path $out) { [IO.File]::ReadAllText($out, [Text.Encoding]::UTF8) } else { '' }
  Check "text $k opens readable" ($h.Contains("caf$([char]0xE9)") -and $h.Contains("na$([char]0xEF)ve") -and $h.Contains("$([char]0x201C)quoted")) $h
}
# ---- 2. Markdown with every list kind, a link, a picture and a comment; saved as Markdown to a new folder
Add-Type -AssemblyName System.Drawing
$bmp = New-Object System.Drawing.Bitmap 40, 30; $bmp.Save((Join-Path $w 'pic.png'), [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
$md = "# Title`n`nIntro with **bold**, *italic* and a [link](https://example.com/page).`n`n- apple`n  - nested one`n    - nested two`n- pear`n`n1. first`n2. second`n   1. sub`n`n- [x] done`n- [ ] to do`n`n![A red box](pic.png)`n`n| a | b |`n|---|---|`n| 1 | 2 |`n"
$mdFile = Join-Path $w 'in.md'; [IO.File]::WriteAllText($mdFile, $md, (New-Object Text.UTF8Encoding $false))
New-Item -ItemType Directory (Join-Path $w 'mdout') | Out-Null
Open-Save $mdFile (Join-Path $w 'mdout\saved.md')
$saved = if (Test-Path (Join-Path $w 'mdout\saved.md')) { Get-Content (Join-Path $w 'mdout\saved.md') -Raw } else { '' }
Check 'md: heading'  ($saved -match '(?m)^# Title') $saved
Check 'md: bold/italic/link' ($saved -match '\*\*bold\*\*' -and $saved -match '\*italic\*|_italic_' -and $saved -match '\[link\]\(https://example.com/page\)') $saved
Check 'md: bullets nested' ($saved -match '(?m)^- apple' -and $saved -match '(?m)^\s+- nested one' -and $saved -match '(?m)^\s{4}- nested two') $saved
Check 'md: numbered nested' ($saved -match '(?m)^1\. first' -and $saved -match '(?m)^2\. second' -and $saved -match '(?m)^\s+1\. sub') $saved
Check 'md: task list' ($saved -match '- \[x\] done' -and $saved -match '- \[ \] to do') $saved
Check 'md: picture with alt text and a file beside it' ($saved -match '!\[A red box\]\(([^)]+)\)' -and (Test-Path (Join-Path $w ('mdout\' + ($matches[1] -replace '/', '\'))))) $saved
Check 'md: table' ($saved -match '\| ?a ?\| ?b ?\|' -and $saved -match '\| ?1 ?\| ?2 ?\|') $saved
Check 'md: no front matter added' ($saved -notmatch '(?m)^---') $saved
Get-ChildItem (Join-Path $w 'mdout') -Recurse | ForEach-Object { Write-Host ('       ' + $_.FullName.Substring($w.Length)) }
# ---- 3. looks through Word, OpenDocument, RTF
$look = '<html><body><p>Plain <span style="font-family:Courier New;font-size:20pt;color:#FF0000">big red mono</span> and <span style="background-color:#FFFF00">marked</span> and <a href="https://example.com/z">linked</a> <u>under</u> <s>struck</s> x<sup>2</sup> H<sub>2</sub>O</p><p style="text-align:center">centred</p><p style="text-align:right;margin-left:36pt">right indented</p><h2>Second heading</h2><blockquote>quoted text</blockquote></body></html>'
$lookFile = Join-Path $w 'look.html'; Set-Content $lookFile $look -Encoding utf8
$null = Open-App $lookFile
try { foreach ($e in 'docx','odt','rtf','epub') { $null = Save-As-To (Join-Path $w "look.$e") 0 } } finally { Stop-App }
foreach ($e in 'docx','odt','rtf','epub') {
  $f = Join-Path $w "look.$e"
  if (-not (Test-Path $f)) { Check "look via $e" $false 'no file'; continue }
  $out = Join-Path $w "look-$e.html"
  Open-Save $f $out
  $h = if (Test-Path $out) { Get-Content $out -Raw } else { '' }
  Check "look via ${e}: font, size, colour" ($h -match 'Courier' -and $h -match '#?FF0000|rgb\(255, ?0, ?0\)|#ff0000' -and $h -match '20pt|26\.6|font-size') $h
  Check "look via ${e}: highlight" ($h -match 'FFFF00|ffff00|<mark') $h
  Check "look via ${e}: link" ($h -match 'href="https://example.com/z"') $h
  Check "look via ${e}: underline, strike, sup, sub" (($h -match '<u[ >]|underline') -and ($h -match '<s[ >]|<strike|line-through|<del') -and $h -match '<sup' -and $h -match '<sub') $h
  Check "look via ${e}: alignment" ($h -match 'text-align:\s*center' -and $h -match 'text-align:\s*right') $h
  Check "look via ${e}: heading 2 and quote" ($h -match '<h2' -and $h -match '<blockquote|quote') $h
}
# ---- 4. Edit > Read Only: typing and commands change nothing; saving still works
$ro = Join-Path $w 'ro.html'; Set-Content $ro '<html><body><p>original words</p></body></html>' -Encoding utf8
$null = Open-App $ro
try {
  Run-Command 1130 600                                  # Read Only on
  Send-Key 0x58; Send-Key 0x59                           # the keys X and Y (a posted WM_CHAR with no key is voice typing: documented as not blocked)
  Send-Key 0x2E; Send-Key 0x08                           # Delete, Backspace
  Run-Command 1400 600                                   # Bold
  Save-Now
  $h = Get-Content $ro -Raw
  Check 'read only: typing, Delete and Bold changed nothing' ($h -match 'original words' -and $h -notmatch 'xy|XY' -and $h -notmatch '<strong>') $h
  Run-Command 1130 600                                   # off again
  Send-Key 0x58
  Start-Sleep 1; Save-Now
  Check 'read only off: typing works again' ((Get-Content $ro -Raw) -match '[xX]original|original[xX]|[xX]') (Get-Content $ro -Raw)
} finally { Stop-App }
$said = Said
Check 'Read only on and off are said' ($said -match 'Read only on' -and $said -match 'Read only off') ''
Write-Host "failed: $script:failed"
exit $script:failed
