<#
.SYNOPSIS
    How much memory a very large web page (about 500,500 paragraphs) takes when opened in the real app.
.DESCRIPTION
    Makes the page, opens it in an isolated copy (scripts\app-e2e-lib.ps1: no global input), and samples the
    program's private memory and working set every second until it has settled. Prints the peak and the settled
    numbers (megabytes) and the time to open. The copy is stopped at the end.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [int]$Paragraphs = 500500)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\app-e2e-lib.ps1"
Start-Scratch -Dist $Dist -Name 'sm-bigpage'
$file = Join-Path $script:work 'big.html'
$sb = New-Object System.Text.StringBuilder
[void]$sb.Append('<html><head><title>Big</title></head><body>')
for ($i = 1; $i -le $Paragraphs; $i++) { [void]$sb.Append("<p>x $i</p>`n") }
[void]$sb.Append('</body></html>')
[IO.File]::WriteAllText($file, $sb.ToString(), (New-Object Text.UTF8Encoding($false)))
Write-Host ("page: {0:n1} MB, {1} paragraphs" -f ((Get-Item $file).Length / 1MB), $Paragraphs)

$started = Get-Date
$p = Start-Process "$script:dst\app\ScanMaster.exe" -ArgumentList "`"$file`"" -PassThru
try {
  $peakPrivate = 0; $peakWs = 0; $last = 0; $stable = 0; $rows = @()
  for ($t = 0; $t -lt 400; $t++) {
    Start-Sleep -Seconds 1
    $proc = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$script:dst*" } | Select-Object -First 1
    if (-not $proc) { continue }
    $private = [math]::Round($proc.PrivateMemorySize64 / 1MB); $ws = [math]::Round($proc.WorkingSet64 / 1MB)
    $peakPrivate = [math]::Max($peakPrivate, $private); $peakWs = [math]::Max($peakWs, $ws)
    if ($t % 5 -eq 0) { $rows += ("  t={0,3}s private={1,5} MB working set={2,5} MB" -f $t, $private, $ws) }
    if ([math]::Abs($private - $last) -lt 5 -and $t -gt 10) { $stable++ } else { $stable = 0 }
    $last = $private
    if ($stable -ge 20) { break }
  }
  $rows | ForEach-Object { Write-Host $_ }
  $proc = Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$script:dst*" } | Select-Object -First 1
  Write-Host ("settled: private {0} MB, working set {1} MB" -f [math]::Round($proc.PrivateMemorySize64 / 1MB), [math]::Round($proc.WorkingSet64 / 1MB))
  Write-Host ("peak:    private {0} MB, working set {1} MB" -f $peakPrivate, $peakWs)
  Write-Host ("seconds until it stopped growing: {0:n0}" -f ((Get-Date) - $started).TotalSeconds)
  $script:proc = $proc; $script:main = $proc.MainWindowHandle
  $script:editor = [IntPtr]::Zero
  foreach ($k in [TB]::Kids($script:main)) { if ([TB]::Cls($k) -like 'Qt6*QWindowIcon') { $script:editor = $k; break } }
  if ($script:editor -ne [IntPtr]::Zero) { $tx = Editor-Text; Write-Host ("editor text length: {0:n0} characters; starts: {1}" -f $tx.Length, $tx.Substring(0, [math]::Min(30, $tx.Length)).Replace("`r", ' ').Replace("`n", ' ')) }
} finally { Stop-App }
