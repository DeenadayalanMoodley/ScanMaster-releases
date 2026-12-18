<#
.SYNOPSIS
    A long session in the real program: the same few commands again and again (table edits and undo, find a cell,
    save, Save As to other formats), watching memory, handles and whether the program still answers.
.DESCRIPTION
    Prints the working set and handle count every 25 rounds and the time one UI Automation question takes
    (a program that has stopped answering takes seconds). Fails when memory grows by more than 150 MB over the run,
    the program stops answering, or Windows Error Reporting records a fault for the copy.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [int]$Rounds = 150)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
Start-Scratch -Dist $Dist -Name 'sm-soak'
Seed-Setting 'prefs.confirm_overwrite' '0'
$w = $script:work
$doc = Join-Path $w 'soak.html'
Set-Content $doc '<html><body><h1>Soak</h1><table><thead><tr><th>Item</th><th>Qty</th></tr></thead><tbody><tr><td>b</td><td>3</td></tr><tr><td>a</td><td>1</td></tr></tbody></table><p>one</p><ul><li>x</li><li>y</li></ul></body></html>' -Encoding utf8
$started = Get-Date
$null = Open-App $doc
$p = $script:proc
function Sample([int]$round) {
  $p.Refresh()
  $t0 = Get-Date
  $g = Grid-Size
  $ms = [int]((Get-Date) - $t0).TotalMilliseconds
  Write-Host ("round {0,4}: {1,4} MB, {2,5} handles, {3,4} threads, UIA answer {4} ms ({5})" -f $round, [int]($p.WorkingSet64 / 1MB), $p.HandleCount, $p.Threads.Count, $ms, $g)
  return @{ ws = [int]($p.WorkingSet64 / 1MB); ms = $ms }
}
try {
  Send-Key 0x27; Start-Sleep 2
  $first = Sample 0
  $slow = 0
  for ($i = 1; $i -le $Rounds; $i++) {
    Run-Command 1340 150            # row below
    Run-Command 1342 150            # column right
    Run-Command 1101 100            # undo
    Run-Command 1101 100            # undo
    Run-Command 1380 100            # read position
    Run-Command 1467 100            # read row
    if ($i % 10 -eq 0) { Save-Now }
    if ($i % 30 -eq 0) { $null = Save-As-To (Join-Path $w "soak$i.docx") 0; $null = Save-As-To (Join-Path $w "soak$i.html") 0 }
    if ($i % 25 -eq 0) { $s = Sample $i; if ($s.ms -gt 3000) { $slow++ } }
  }
  $last = Sample $Rounds
  Check 'memory grew by less than 150 MB' (($last.ws - $first.ws) -lt 150) "$($first.ws) -> $($last.ws) MB"
  Check 'the program kept answering' ($slow -eq 0 -and $last.ms -lt 3000) "slow samples: $slow"
  Check 'the table is still 2x2 (every edit was undone)' ((Grid-Size) -eq '2x2') (Grid-Size)
} finally { Stop-App }
$said = Said
$bad = ($said -split "`n") | Where-Object { $_ -match ' (WRN|ERR) |panic|PANIC' }
Check 'no warnings, errors or panics in the log' ($bad.Count -eq 0) (($bad | Select-Object -First 5) -join ' | ')
$wer = Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = $started } -ErrorAction SilentlyContinue | Where-Object { $_.Message -match 'ScanMaster' -and $_.LevelDisplayName -in 'Error', 'Warning' -and $_.ProviderName -match 'Application Error|Windows Error Reporting|Application Hang' }
Check 'no crash or hang recorded by Windows' (-not $wer) (($wer | Select-Object -First 2 | ForEach-Object { $_.Message.Substring(0, 150) }) -join ' | ')
Write-Host ("took {0:N0} minutes" -f ((Get-Date) - $started).TotalMinutes)
Write-Host "failed: $script:failed"
exit $script:failed
