# stage-tessdata.ps1
# Downloads all Tesseract tessdata_fast language packs into
# dist\ScanMaster\tools\tesseract\tessdata\ so the Inno Setup
# installer can include them as optional components.
#
# Usage:  .\installer\stage-tessdata.ps1
#         .\installer\stage-tessdata.ps1 -Languages eng,fra,deu   # subset

param(
    [string[]]$Languages
)

$ErrorActionPreference = 'Stop'

$baseUrl = 'https://github.com/tesseract-ocr/tessdata_fast/raw/main'
$destDir = Join-Path $PSScriptRoot '..\dist\ScanMaster\tools\tesseract\tessdata'

$allLanguages = @(
    'afr','amh','ara','asm','aze','bel','ben','bod','bos','bre',
    'bul','cat','ceb','ces','chi_sim','chi_tra','chr','cos','cym','dan',
    'deu','div','dzo','ell','eng','enm','epo','est','eus','fao',
    'fas','fil','fin','fra','frk','frm','fry','gla','gle','glg',
    'grc','guj','hat','heb','hin','hrv','hun','hye','iku','ind',
    'isl','ita','ita_old','jav','jpn','kan','kat','kaz','khm','kir',
    'kmr','kor','lao','lat','lav','lit','ltz','mal','mar','mkd',
    'mlt','mon','mri','msa','mya','nep','nld','nor','oci','ori',
    'pan','pol','por','pus','ron','rus','san','sin','slk','slv',
    'snd','spa','spa_old','sqi','srp','srp_latn','sun','swa','swe','syr',
    'tam','tat','tel','tgk','tha','tir','ton','tur','uig','ukr',
    'urd','uzb','vie','yid','yor'
)

if ($Languages -and $Languages.Count -gt 0) {
    $langs = $Languages
} else {
    $langs = $allLanguages
}

if (-not (Test-Path $destDir)) {
    New-Item -ItemType Directory -Path $destDir -Force | Out-Null
}

# Also grab osd.traineddata (always needed)
if ('osd' -notin $langs) {
    $langs = @('osd') + $langs
}

$total = $langs.Count
$done = 0

foreach ($lang in $langs) {
    $done++
    $file = "$lang.traineddata"
    $dest = Join-Path $destDir $file
    if (Test-Path $dest) {
        Write-Host "[$done/$total] $file already exists, skipping"
        continue
    }
    $url = "$baseUrl/$file"
    Write-Host "[$done/$total] Downloading $file ..."
    try {
        Invoke-WebRequest -Uri $url -OutFile $dest -UseBasicParsing
    } catch {
        Write-Warning "Failed to download $file : $_"
    }
}

Write-Host "`nDone. $total language packs staged in:`n  $destDir"
