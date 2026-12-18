<#
.SYNOPSIS
    Checks Scan > Batch Report and Scan > Compare OCR Results in the built application.
.DESCRIPTION
    Runs an isolated copy of the app (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no
    global keyboard or mouse input; its own scratch portable home, never a real install) on a scanned sample PDF
    made by scripts\make-batch-sample.py: imports it with Tesseract, saves the batch report (the
    SCANMASTER_TEST_BATCH_REPORT_PATH hook skips the Save dialog), compares two engines on the first page,
    uses a result, and asks the AI question, answering No. Nothing is sent anywhere.
.PARAMETER Dist
    A folder with an `app` folder in it (default: the built release).
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
$py = 'C:\Users\blind\AppData\Local\Programs\Python\Python312\python.exe'
$ID_COMPARE = 1912; $ID_REPORT = 1913
Start-Scratch -Dist $Dist -Name 'sm-batch-compare'
New-Item -ItemType Directory (Join-Path $script:dst 'tools') | Out-Null
Copy-Item (Join-Path $Dist 'tools\tesseract') (Join-Path $script:dst 'tools\tesseract') -Recurse   # Tesseract and its language data
$sample = Join-Path $script:dst 'sample'
& $py (Join-Path $PSScriptRoot 'make-batch-sample.py') $sample | Out-Null
Seed-Setting 'prefs.ai_enabled' '1'
Seed-Setting 'prefs.ai_provider' 'openai'
Seed-Setting 'prefs.ai_model_openai' 'gpt-4o-mini'
Seed-Setting 'prefs.ai_api_key_openai' 'sk-test-not-real'
Seed-Setting 'prefs.ai_api_key_openrouter' 'sk-or-test-not-real'
$report = Join-Path $script:work 'report.html'
$env:SCANMASTER_TEST_BATCH_REPORT_PATH = $report

function List-Items([IntPtr]$list) {
  $n = [int][TB]::SendMessage($list, 0x018B, [IntPtr]::Zero, [IntPtr]::Zero)   # LB_GETCOUNT
  for ($i = 0; $i -lt $n; $i++) {
    $len = [int][TB]::SendMessage($list, 0x018A, [IntPtr]$i, [IntPtr]::Zero)     # LB_GETTEXTLEN
    $sb = New-Object System.Text.StringBuilder ($len + 2)
    [TB]::SendSb($list, 0x0189, [IntPtr]$i, $sb) | Out-Null                       # LB_GETTEXT
    $sb.ToString()
  }
}
function Child([IntPtr]$dlg, [int]$id) { foreach ($k in [TB]::Kids($dlg)) { if ([TB]::GetDlgCtrlID($k) -eq $id) { return $k } }; return [IntPtr]::Zero }
# The message boxes of the copy (class #32770), newest first.
function Message-Box([string]$titleLike, [int]$seconds = 10) {
  for ($i = 0; $i -lt $seconds * 5; $i++) {
    foreach ($h in [TB]::Tops([uint32]$script:proc.Id)) {
      if ([TB]::Cls($h) -eq '#32770' -and [TB]::IsWindowVisible($h) -and [TB]::Txt($h) -like $titleLike -and $script:closedBoxes -notcontains [string]$h) { return $h }
    }
    Start-Sleep -Milliseconds 200
  }
  return [IntPtr]::Zero
}
function Box-Text([IntPtr]$h) { (([TB]::Kids($h) | Where-Object { [TB]::Cls($_) -eq 'Static' } | ForEach-Object { [TB]::Txt($_) }) -join ' ').Trim() }
# Presses a message box's button (1 = OK, 7 = No) and waits for it to go.
function Close-Box([IntPtr]$h, [int]$id = 1) {
  [TB]::PostMessage($h, 0x0111, [IntPtr]$id, [IntPtr]::Zero) | Out-Null
  for ($i = 0; $i -lt 20 -and [TB]::IsWindowVisible($h); $i++) { Start-Sleep -Milliseconds 100 }
  if ([TB]::IsWindowVisible($h)) { Write-Host "       [box '$([TB]::Txt($h))' ignored button $id; closing it]"; [TB]::PostMessage($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null; Start-Sleep -Milliseconds 800 }
  $script:closedBoxes += [string]$h
}
$script:closedBoxes = @()
# An edit box's text (WM_GETTEXT works across the dialog's own controls).
function Edit-Static([IntPtr]$h) { [TB]::Txt($h) }
function Edit-Value([IntPtr]$h) { $sb = New-Object System.Text.StringBuilder 20000; [TB]::SendSb($h, 0x000D, [IntPtr]20000, $sb) | Out-Null; $sb.ToString() }

try {
  # 1. A batch report with nothing scanned says so (and saves nothing).
  $p = Open-App $null
  Run-Command $ID_REPORT 500
  $box = Message-Box 'Batch Report' 5
  Check 'Batch Report with no batch says so' ($box -ne [IntPtr]::Zero -and (Box-Text $box) -like '*no pages in a batch*') (Box-Text $box)
  if ($box -ne [IntPtr]::Zero) { [TB]::PostMessage($box, 0x0111, [IntPtr]1, [IntPtr]::Zero) | Out-Null }
  Check 'no report file yet' (-not (Test-Path $report))
  Stop-App

  # 2. Import the scanned PDF with Tesseract.
  $p = Open-App (Join-Path $sample 'batch.pdf')
  $dlg = Wait-Dialog 20 'Import PDF'
  Check 'Import PDF dialog opened' ($dlg -ne [IntPtr]::Zero)
  $method = Child $dlg 6102
  $items = @(Combo-Items $method)
  $tess = [array]::FindIndex($items, [Predicate[object]] { param($s) $s -eq 'Tesseract' })
  Check 'Tesseract is offered' ($tess -ge 0) ($items -join '; ')
  [TB]::SendMessage($method, 0x014E, [IntPtr]$tess, [IntPtr]::Zero) | Out-Null
  [TB]::PostMessage($dlg, 0x0111, [IntPtr]6106, [IntPtr]::Zero) | Out-Null
  $text = ''
  for ($i = 0; $i -lt 240; $i++) { Start-Sleep -Milliseconds 500; try { $text = Editor-Text } catch { }; if ($text -match 'Chapter Two|Chapter') { Start-Sleep -Seconds 2; $text = Editor-Text; break } }
  
  # 3. The batch report.
  Run-Command $ID_REPORT 2500
  Check 'the report was saved' (Test-Path $report)
  $html = if (Test-Path $report) { Get-Content $report -Raw -Encoding UTF8 } else { '' }
  Check 'HTML: language, title, caption, column headers' ($html -match '<html lang="en">' -and $html -match '<title>Batch report: ' -and $html -match '<caption>' -and $html -match '<th scope="col">Page</th>')
  $rows = [regex]::Matches($html, '<th scope="row">(\d+)</th><td>(\w+)</td><td>([^<]*)</td><td>([^<]*)</td><td>([^<]*)</td><td>([^<]*)</td>')
  Check 'one row for each of the four pages' ($rows.Count -eq 4) "$($rows.Count) rows"
  if ($rows.Count -eq 4) {
    Check 'page 1 read by Tesseract with a confidence' ($rows[0].Groups[2].Value -eq 'Read' -and $rows[0].Groups[3].Value -eq 'Tesseract' -and $rows[0].Groups[4].Value -match '^\d+%$') $rows[0].Value
    Check 'page 1 first line is the heading' ($rows[0].Groups[6].Value -like 'Chapter One*') $rows[0].Groups[6].Value
    Check 'page 2 is blank' ($rows[1].Groups[2].Value -eq 'Blank') $rows[1].Value
    Check 'page 3 read' ($rows[2].Groups[2].Value -eq 'Read') $rows[2].Value
    Write-Host "       page 4: $($rows[3].Groups[2].Value) - $($rows[3].Groups[6].Value)"
    Check 'page 4 (tiny) is blank or failed, and says why when it failed' (($rows[3].Groups[2].Value -eq 'Blank') -or ($rows[3].Groups[2].Value -eq 'Failed' -and $rows[3].Groups[6].Value.Length -gt 0))
  }

  # 4. Compare OCR Results on the first page.
  Run-Command $ID_COMPARE 1500
  $cmp = Wait-Dialog 10 'Compare OCR Results'
  Check 'the Compare OCR Results window opened' ($cmp -ne [IntPtr]::Zero)
  if ($cmp -ne [IntPtr]::Zero) {
    $labels = @(7102..7107 | ForEach-Object { [TB]::Txt((Child $cmp $_)) })
    Write-Host "       engines: $($labels -join ' | ')"
    $win = Child $cmp 7102; $tes = Child $cmp 7103
    foreach ($c in @($win, $tes)) { [TB]::SendMessage($c, 0x00F1, [IntPtr]1, [IntPtr]::Zero) | Out-Null }   # BM_SETCHECK on
    [TB]::PostMessage($cmp, 0x0111, [IntPtr]7108, [IntPtr]::Zero) | Out-Null
    $results = Child $cmp 7110; $diffs = Child $cmp 7114
    $res = @(); for ($i = 0; $i -lt 120; $i++) { Start-Sleep -Milliseconds 500; $res = @(List-Items $results); if ($res.Count -ge 2) { break } }
    Check 'results listed with engine, time and confidence' ($res.Count -ge 2 -and $res[0] -match 'seconds' -and $res[1] -match 'Tesseract: [\d.]+ seconds, confidence \d+%') ($res -join ' || ')
    $d = @(List-Items $diffs)
    Write-Host "       differences: $($d -join ' || ')"
    Check 'differences read as sentences, or say there are none' ($d.Count -ge 1 -and ($d[0] -like 'No differences*' -or $d[0] -match '^(line \d+|after line \d+|before line 1): .* says ')) ($d -join ' || ')
    Check 'status says how many were compared' ((Child $cmp 7117) -ne [IntPtr]::Zero -and (Edit-Static (Child $cmp 7117)) -match '^Compared [23] engines') ((Edit-Static (Child $cmp 7117)))
    Check 'the Results label carries the summary' ([TB]::Txt((Child $cmp 7109)) -like '&Results - Compared*') ([TB]::Txt((Child $cmp 7109)))
    # Use the Tesseract result (second in the list).
    [TB]::SendMessage($results, 0x0186, [IntPtr]1, [IntPtr]::Zero) | Out-Null   # LB_SETCURSEL
    [TB]::PostMessage($cmp, 0x0111, [IntPtr](7110 -bor (1 -shl 16)), [IntPtr]$results) | Out-Null   # LBN_SELCHANGE
    Start-Sleep -Milliseconds 600
    Check 'the text box shows the selected engine''s text' ((Edit-Value (Child $cmp 7112)) -match 'night') (Edit-Value (Child $cmp 7112))
    [TB]::PostMessage($cmp, 0x0111, [IntPtr]7118, [IntPtr]::Zero) | Out-Null
    $box = Message-Box 'Compare OCR Results' 8
    Check 'Use This Result says what it did' ($box -ne [IntPtr]::Zero -and (Box-Text $box) -like 'Page 1 now has the text read by Tesseract*') (Box-Text $box)
    if ($box -ne [IntPtr]::Zero) { Close-Box $box 1 }
    Start-Sleep -Milliseconds 800

    # Ask AI: the question says what is sent, and No sends nothing.
    # The window shows the default provider (OpenAI); choosing OpenRouter and a model there is what is used.
    $prov = Child $cmp 7122
    $names = @(Combo-Items $prov)
    Check 'the AI provider list shows the default first' ($names.Count -ge 2 -and $names[0] -eq 'OpenAI') ($names -join ', ')
    $or = [array]::IndexOf($names, 'OpenRouter')
    Check 'OpenRouter is offered' ($or -ge 0) ($names -join ', ')
    [TB]::SendMessage($prov, 0x014E, [IntPtr]$or, [IntPtr]::Zero) | Out-Null
    [TB]::PostMessage($cmp, 0x0111, [IntPtr](7122 -bor (1 -shl 16)), [IntPtr]$prov) | Out-Null   # CBN_SELCHANGE
    Start-Sleep -Milliseconds 600
    [TB]::SendText((Child $cmp 7124), 0x000C, [IntPtr]::Zero, 'google/gemma-4') | Out-Null
    [TB]::PostMessage($cmp, 0x0111, [IntPtr]7119, [IntPtr]::Zero) | Out-Null
    $box = Message-Box 'Compare OCR Results' 8
    $q = if ($box -ne [IntPtr]::Zero) { Box-Text $box } else { '' }
    Write-Host "       question: $q"
    Check 'the AI question says what is sent and to whom' ($q -like 'Send this to OpenRouter (model google/gemma-4)*' -and $q -like '*What is not sent: the picture of the page*' -and $q -like '*will not change your text*') $q
    if ($box -ne [IntPtr]::Zero) { Close-Box $box 7 }   # IDNO
    $box2 = Message-Box 'Compare OCR Results' 5
    Check 'answering No says Nothing was sent' ($box2 -ne [IntPtr]::Zero -and (Box-Text $box2) -eq 'Nothing was sent.') (Box-Text $box2)
    if ($box2 -ne [IntPtr]::Zero) { Close-Box $box2 1 }
    Start-Sleep -Milliseconds 500
    Check 'the status line says Nothing was sent' ((Edit-Static (Child $cmp 7117)) -eq 'Nothing was sent.') ((Edit-Static (Child $cmp 7117)))
    $db = "$script:dst\scan_master.db"
    $saved = & $py -c "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); print([r[1] for r in c.execute('select key,value from settings where key in (?,?)',('prefs.ai_task_compare_provider','prefs.ai_task_compare_model'))])" $db
    Check 'the choice is kept for the Comparing OCR results job' ($saved -match 'enc:p1:.*enc:p1:' -or ($saved -match 'openrouter' -and $saved -match 'gemma-4')) $saved
    [TB]::PostMessage($cmp, 0x0111, [IntPtr]2, [IntPtr]::Zero) | Out-Null
  }
} finally {
  Stop-App
  Remove-Item Env:\SCANMASTER_TEST_BATCH_REPORT_PATH -ErrorAction SilentlyContinue
}
if ($script:failed -gt 0) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
