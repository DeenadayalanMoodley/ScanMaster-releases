# validate.ps1 - checks talking books made by Save as Audio with the official validators.
#
#   .\scripts\validate-talking-books\validate.ps1 <book> [<book> ...]
#
# A book is an .epub file, or a folder holding a DAISY 2.02 (ncc.html) or DAISY 3 (*.opf) book.
#   EPUB 3     - EPUBCheck (W3C)
#   DAISY 2.02 - DAISY Pipeline 2's DAISY 2.02 Validator (structure, links, timing, heading hierarchy)
#   DAISY 3    - every file against its official ANSI/NISO Z39.86-2005 DTD (package, NCX, SMIL,
#                DTBook, resources), and Pipeline 2's DTBook Validator
# The validators are downloaded once (SHA-256 checked) into %LOCALAPPDATA%\ScanMaster-dev\validators
# and run on ScanMaster's bundled Java (dist\ScanMaster-rust\tools\jre, or tools\jre).
# Exit code: the number of books with problems.
param([Parameter(Mandatory = $true, ValueFromRemainingArguments = $true)][string[]]$Books)
$ErrorActionPreference = 'Stop'
$repo = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$cache = Join-Path $env:LOCALAPPDATA 'ScanMaster-dev\validators'
New-Item -ItemType Directory -Force $cache | Out-Null
$java = @("$repo\dist\ScanMaster-rust\tools\jre\bin\java.exe", "$repo\tools\jre\bin\java.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $java) { throw "No Java found (dist\ScanMaster-rust\tools\jre or tools\jre)." }

function Fetch($url, $file, $sha) {
    $path = Join-Path $cache $file
    if (-not (Test-Path $path)) {
        Write-Host "Downloading $url"
        Invoke-WebRequest $url -OutFile "$path.part" -UseBasicParsing
        Move-Item "$path.part" $path
    }
    $actual = (Get-FileHash $path -Algorithm SHA256).Hash
    if ($actual -ne $sha) { Remove-Item $path; throw "$file has the wrong SHA-256 ($actual)" }
    $path
}

function EpubCheck {
    $jar = "$repo\tools\epubcheck\epubcheck.jar"
    if (-not (Test-Path $jar)) {
        $zip = Fetch 'https://github.com/w3c/epubcheck/releases/download/v5.4.0/epubcheck-5.4.0.zip' 'epubcheck-5.4.0.zip' '33350C61038E71DFB3D45A76AED04BF5481E6D5500CB780F6E98DB8BBD15A28C'
        $jar = Join-Path $cache 'epubcheck-5.4.0\epubcheck.jar'
        if (-not (Test-Path $jar)) { Expand-Archive $zip -DestinationPath $cache -Force }
    }
    $jar
}

$pipelineProc = $null
function Pipeline {
    try { Invoke-WebRequest 'http://localhost:8181/ws/alive' -UseBasicParsing -TimeoutSec 3 | Out-Null; return } catch {}
    $zip = Fetch 'https://github.com/daisy/pipeline-assembly/releases/download/v1.15.5/pipeline2-1.15.5_linux.zip' 'pipeline2-1.15.5_linux.zip' '0700ED616EA0A307F45286092533C58F782455461136C77C868BC80B796786A3'
    $home2 = Join-Path $cache 'daisy-pipeline'
    if (-not (Test-Path $home2)) { Write-Host "Unpacking DAISY Pipeline 2"; Expand-Archive $zip -DestinationPath $cache -Force }
    # The DTDs for the DAISY 3 check, from Pipeline's own modules.
    python "$PSScriptRoot\daisy3_dtd.py" --extract $home2
    $env:PIPELINE2_HOME = $home2; $env:PIPELINE2_DATA = "$home2\data"; $env:PIPELINE2_LOGDIR = "$home2\log"
    $env:PIPELINE2_WS_LOCALFS = 'true'; $env:PIPELINE2_WS_AUTHENTICATION = 'false'
    New-Item -ItemType Directory -Force "$home2\data", "$home2\log" | Out-Null
    $javaArgs = @(
        '--add-opens', 'java.base/java.security=ALL-UNNAMED', '--add-opens', 'java.base/java.net=ALL-UNNAMED',
        '--add-opens', 'java.base/java.lang=ALL-UNNAMED', '--add-opens', 'java.base/java.util=ALL-UNNAMED',
        '--add-opens', 'java.naming/javax.naming.spi=ALL-UNNAMED', '--add-opens', 'java.rmi/sun.rmi.transport.tcp=ALL-UNNAMED',
        '--add-exports=java.base/sun.net.www.protocol.http=ALL-UNNAMED', '--add-exports=java.base/sun.net.www.protocol.https=ALL-UNNAMED',
        '--add-exports=java.base/sun.net.www.protocol.jar=ALL-UNNAMED', '--add-exports=jdk.xml.dom/org.w3c.dom.html=ALL-UNNAMED',
        "-Dorg.daisy.pipeline.properties=$home2\etc\pipeline.properties",
        "-Dlogback.configurationFile=file:///$($home2 -replace '\\','/')/etc/logback.xml",
        "-Dorg.daisy.pipeline.logdir=$home2\log",
        '-classpath', "$home2\system\common\*;$home2\system\webservice\*",
        'org.daisy.pipeline.webservice.restlet.impl.PipelineWebService')
    Write-Host "Starting DAISY Pipeline 2"
    $script:pipelineProc = Start-Process $java -ArgumentList $javaArgs -WorkingDirectory $home2 -PassThru -WindowStyle Hidden `
        -RedirectStandardOutput "$home2\log\stdout.txt" -RedirectStandardError "$home2\log\stderr.txt"
    for ($i = 0; $i -lt 90; $i++) {
        Start-Sleep 2
        try { Invoke-WebRequest 'http://localhost:8181/ws/alive' -UseBasicParsing -TimeoutSec 3 | Out-Null; return } catch {}
    }
    throw 'DAISY Pipeline 2 did not start (see its log folder).'
}

$bad = 0
try {
    foreach ($book in $Books) {
        $book = (Resolve-Path $book).Path
        Write-Host "`n=== $book" -ForegroundColor Cyan
        $failed = $false
        if ($book -like '*.epub') {
            & $java -jar (EpubCheck) $book 2>&1 | ForEach-Object { "$_" } | Tee-Object -Variable out | Write-Host
            if ($LASTEXITCODE -ne 0 -or ($out -match '^(ERROR|FATAL|WARNING)\(')) { $failed = $true }
        } elseif (Test-Path (Join-Path $book 'ncc.html')) {
            Pipeline
            python "$PSScriptRoot\dp2_validate.py" daisy202 (Join-Path $book 'ncc.html') | Tee-Object -Variable out | Write-Host
            if (-not ($out -match '0 issues found') -or ($out -match '^  ERROR')) { $failed = $true }
        } elseif ($opf = Get-ChildItem $book -Filter *.opf | Select-Object -First 1) {
            Pipeline
            python "$PSScriptRoot\daisy3_dtd.py" $book | Tee-Object -Variable out | Write-Host
            if (-not ($out -match '^0 problem')) { $failed = $true }
            $dtbook = Get-ChildItem $book -Filter *.xml | Select-Object -First 1
            python "$PSScriptRoot\dp2_validate.py" dtbook $dtbook.FullName | Tee-Object -Variable out | Write-Host
            if (-not ($out -match '0 issues found')) { $failed = $true }
        } else {
            Write-Warning "Not a talking book: $book"; $failed = $true
        }
        if ($failed) { $bad++; Write-Host "PROBLEMS: $book" -ForegroundColor Red } else { Write-Host "VALID: $book" -ForegroundColor Green }
    }
} finally {
    if ($pipelineProc) { Stop-Process -Id $pipelineProc.Id -Force -ErrorAction SilentlyContinue }
}
exit $bad
