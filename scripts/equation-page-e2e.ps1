<#
.SYNOPSIS
    Insert > Explore Equation opens the equation as a web page for the screen reader, safely, and removes it again.
.DESCRIPTION
    An isolated copy (scripts\app-e2e-lib.ps1: posted messages to the copy's own windows, no global input, no screen
    reader, no browser: the copy writes the page's path to SCANMASTER_TEST_EQUATION_LOG instead of opening it).
    Opens an HTML file whose equation is MathML with hostile parts (script, event handler, link, style), puts the cursor on it,
    chooses Explore Equation, then checks the page that was written: a real <math> element with the equation, MathCAT's
    speech, nothing that runs or loads, a content security policy; and that closing the program removes the page.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [string]$AppExe = '', [string]$Dll = '')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'app-e2e-lib.ps1')
$ID_INSERT_EXPLORE_EQUATION = 1317
Start-Scratch -Dist $Dist -Name 'sm-eqpage'
if ($AppExe) { Copy-Item $AppExe "$script:dst\app\ScanMaster.exe" -Force }
if ($Dll) { Copy-Item $Dll "$script:dst\app\ScanMaster.Editor.QtHost.dll" -Force }
$log = Join-Path $script:dst 'equation-log.txt'
$env:SCANMASTER_TEST_EQUATION_LOG = $log
$doc = Join-Path $script:work 'equation.html'
Set-Content $doc -Encoding UTF8 -Value @'
<!DOCTYPE html><html><body><p><math xmlns="http://www.w3.org/1998/Math/MathML" onload="alert(1)"><mrow><mi onclick="alert(2)" style="background:url(http://evil.example/x)">x</mi><mo>=</mo><mfrac><mrow><mo>&#x2212;</mo><mi>b</mi><mo>&#xB1;</mo><msqrt><msup><mi>b</mi><mn>2</mn></msup></msqrt></mrow><mrow><mn>2</mn><mi>a</mi></mrow></mfrac></mrow><script>alert(3)</script></math></p></body></html>
'@
try {
  Open-App $doc | Out-Null
  Run-Command $ID_INSERT_EXPLORE_EQUATION 3000
  Check 'a page was written for the equation' (Test-Path $log) (Said | Select-Object -Last 3 | Out-String)
  $page = if (Test-Path $log) { (Get-Content $log | Select-Object -Last 1).Trim() } else { '' }
  Check 'the page file exists' ($page -ne '' -and (Test-Path $page)) $page
  $html = if ($page -and (Test-Path $page)) { Get-Content $page -Raw -Encoding UTF8 } else { '' }
  Check 'the equation is a real math element with its parts' ($html -match '<math display="block"><mrow><mi>x</mi><mo>=</mo><mfrac>' -and $html -match '<msqrt><msup><mi>b</mi><mn>2</mn></msup></msqrt>') $html
  Check 'it has a heading and says how MathCAT speaks it' ($html -match '<h1>Equation</h1>' -and $html -match 'Spoken: x is equal to') $html
  Check 'it has a content security policy that allows nothing from outside' ($html -match "default-src 'none'")
  $bad = @('<script', 'onload', 'onclick', 'alert', 'evil.example', 'style="', 'http://', 'https://') | Where-Object { $html.ToLower().Contains($_) }
  Check 'nothing that runs or loads got through' ($html -ne '' -and -not $bad) ($bad -join ', ')
  # Closing the program removes the page.
  [TB]::PostMessage($script:main, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
  for ($i = 0; $i -lt 20 -and (Get-Process ScanMaster -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$script:dst*" }); $i++) { Start-Sleep -Seconds 1 }
  Check 'the page is removed when the program closes' ($page -ne '' -and -not (Test-Path $page)) $page
} finally { Stop-App }
if ($script:failed) { Write-Host "$script:failed check(s) failed"; exit 1 } else { Write-Host 'all checks passed' }
