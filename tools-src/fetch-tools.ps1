#Requires -Version 7
<#
.SYNOPSIS
    Downloads the bundled third-party tools used by ScanMaster's offline
    proofing pipeline (Hunspell dictionaries, WordNet, LanguageTool, JRE).

.DESCRIPTION
    Populates tools\ at the repo root, which build-release.ps1 then mirrors
    into dist\ScanMaster\tools\. None of these are committed to git.

    Layout produced:
        tools\
            dictionaries\<lang>\<stem>.aff + .dic
            wordnet\dict\                    <- WordNet 3.1 database
            languagetool\languagetool-server.jar (+ supporting jars)
            jre\bin\java.exe                 <- Temurin 17 headless JRE

.NOTES
    These downloads are large (~500 MB total) and require an internet
    connection. Re-running is safe — existing folders are skipped unless
    -Force is passed.
#>

param(
    [switch]$Force,
    [switch]$Dictionaries,
    [switch]$WordNet,
    [switch]$LanguageTool,
    [switch]$Jre,
    [switch]$All
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if (-not ($Dictionaries -or $WordNet -or $LanguageTool -or $Jre)) { $All = $true }
if ($All) { $Dictionaries = $true; $WordNet = $true; $LanguageTool = $true; $Jre = $true }

$RepoRoot = Split-Path -Parent $PSScriptRoot
$ToolsDir = Join-Path $RepoRoot 'tools'
$CacheDir = Join-Path $PSScriptRoot 'cache'
New-Item -ItemType Directory -Force $ToolsDir | Out-Null
New-Item -ItemType Directory -Force $CacheDir | Out-Null

function Get-File($url, $outFile) {
    if (Test-Path $outFile) { Write-Host "  cached: $outFile" -ForegroundColor DarkGray; return }
    Write-Host "  downloading $url" -ForegroundColor DarkGray
    Invoke-WebRequest -Uri $url -OutFile $outFile -UseBasicParsing
}

function Expand-To($zip, $dest) {
    if (Test-Path $dest) { Remove-Item $dest -Recurse -Force }
    New-Item -ItemType Directory -Force $dest | Out-Null
    Expand-Archive -Path $zip -DestinationPath $dest -Force
}

# ---------------------------------------------------------------------------
# Hunspell dictionaries (LibreOffice + wooorm/dictionaries mirror)
# ---------------------------------------------------------------------------
if ($Dictionaries) {
    Write-Host ""
    Write-Host "=== Hunspell dictionaries ===" -ForegroundColor Cyan
    $dictRoot = Join-Path $ToolsDir 'dictionaries'
    if ($Force -and (Test-Path $dictRoot)) { Remove-Item $dictRoot -Recurse -Force }
    New-Item -ItemType Directory -Force $dictRoot | Out-Null

    # lang folder name -> (aff URL, dic URL)
    $langs = @{
        'en-US' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/en/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/en/index.dic')
        'en-GB' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/en-GB/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/en-GB/index.dic')
        'en-AU' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/en-AU/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/en-AU/index.dic')
        'en-CA' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/en-CA/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/en-CA/index.dic')
        'fr-FR' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/fr/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/fr/index.dic')
        'de-DE' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/de/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/de/index.dic')
        'es-ES' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/es/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/es/index.dic')
        'it-IT' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/it/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/it/index.dic')
        'pt-PT' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/pt/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/pt/index.dic')
        'pt-BR' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/pt-BR/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/pt-BR/index.dic')
        'nl-NL' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/nl/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/nl/index.dic')
        'sv-SE' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/sv/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/sv/index.dic')
        'da-DK' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/da/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/da/index.dic')
        'nb-NO' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/nb/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/nb/index.dic')
        'pl-PL' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/pl/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/pl/index.dic')
        'ru-RU' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/ru/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/ru/index.dic')
        'cs-CZ' = @(
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/cs/index.aff',
            'https://raw.githubusercontent.com/wooorm/dictionaries/main/dictionaries/cs/index.dic')
    }

    foreach ($lang in $langs.Keys) {
        $dst = Join-Path $dictRoot $lang
        New-Item -ItemType Directory -Force $dst | Out-Null
        $stem = $lang -replace '-', '_'
        $aff  = Join-Path $dst "$stem.aff"
        $dic  = Join-Path $dst "$stem.dic"
        try {
            Get-File $langs[$lang][0] $aff
            Get-File $langs[$lang][1] $dic
            Write-Host "  ok: $lang" -ForegroundColor Green
        } catch {
            Write-Host "  FAILED: $lang -- $($_.Exception.Message)" -ForegroundColor Yellow
        }
    }
}

# ---------------------------------------------------------------------------
# WordNet 3.1 (Princeton)
# ---------------------------------------------------------------------------
if ($WordNet) {
    Write-Host ""
    Write-Host "=== WordNet 3.1 ===" -ForegroundColor Cyan
    $wnDir = Join-Path $ToolsDir 'wordnet'
    if ($Force -and (Test-Path $wnDir)) { Remove-Item $wnDir -Recurse -Force }
    if (-not (Test-Path (Join-Path $wnDir 'dict'))) {
        $tgz   = Join-Path $CacheDir 'wn3.1.dict.tar.gz'
        Get-File 'https://wordnetcode.princeton.edu/wn3.1.dict.tar.gz' $tgz
        New-Item -ItemType Directory -Force $wnDir | Out-Null
        Write-Host "  extracting WordNet..." -ForegroundColor DarkGray
        tar -xzf $tgz -C $wnDir
        Write-Host "  ok" -ForegroundColor Green
    } else {
        Write-Host "  already present, skipping" -ForegroundColor DarkGray
    }
}

# ---------------------------------------------------------------------------
# LanguageTool (offline server)
# ---------------------------------------------------------------------------
if ($LanguageTool) {
    Write-Host ""
    Write-Host "=== LanguageTool ===" -ForegroundColor Cyan
    $ltDir = Join-Path $ToolsDir 'languagetool'
    if ($Force -and (Test-Path $ltDir)) { Remove-Item $ltDir -Recurse -Force }
    if (-not (Test-Path (Join-Path $ltDir 'languagetool-server.jar'))) {
        $zip   = Join-Path $CacheDir 'LanguageTool-stable.zip'
        Get-File 'https://languagetool.org/download/LanguageTool-stable.zip' $zip
        $tmp = Join-Path $CacheDir 'lt-extract'
        Expand-To $zip $tmp
        $inner = Get-ChildItem $tmp -Directory | Select-Object -First 1
        if ($null -ne $inner) {
            if (Test-Path $ltDir) { Remove-Item $ltDir -Recurse -Force }
            Move-Item $inner.FullName $ltDir
        }
        Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
        Write-Host "  ok" -ForegroundColor Green
    } else {
        Write-Host "  already present, skipping" -ForegroundColor DarkGray
    }
}

# ---------------------------------------------------------------------------
# Temurin 17 JRE (headless, Windows x64)
# ---------------------------------------------------------------------------
if ($Jre) {
    Write-Host ""
    Write-Host "=== Temurin 17 JRE ===" -ForegroundColor Cyan
    $jreDir = Join-Path $ToolsDir 'jre'
    if ($Force -and (Test-Path $jreDir)) { Remove-Item $jreDir -Recurse -Force }
    if (-not (Test-Path (Join-Path $jreDir 'bin\java.exe'))) {
        $zip = Join-Path $CacheDir 'temurin17-jre.zip'
        # Adoptium API: latest LTS 17 JRE for Windows x64
        Get-File 'https://api.adoptium.net/v3/binary/latest/17/ga/windows/x64/jre/hotspot/normal/eclipse?project=jdk' $zip
        $tmp = Join-Path $CacheDir 'jre-extract'
        Expand-To $zip $tmp
        $inner = Get-ChildItem $tmp -Directory | Select-Object -First 1
        if ($null -ne $inner) {
            if (Test-Path $jreDir) { Remove-Item $jreDir -Recurse -Force }
            Move-Item $inner.FullName $jreDir
        }
        Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
        Write-Host "  ok" -ForegroundColor Green
    } else {
        Write-Host "  already present, skipping" -ForegroundColor DarkGray
    }
}

Write-Host ""
Write-Host "=== Done ===" -ForegroundColor Green
Write-Host "tools\ contents:"
Get-ChildItem $ToolsDir | ForEach-Object { Write-Host "  $($_.Name)" }
