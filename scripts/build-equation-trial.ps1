<#
.SYNOPSIS
    Assembles the typeset-equation trial: a portable copy of ScanMaster (of the last released build, with this tree's
    program and editor library) in its own folder, with the NVDA add-on and a sample document.
.DESCRIPTION
    Never touches an installed copy or NVDA. The folder's data is its own (portable.marker).
    Needs the trial program (-AppExe; build with CARGO_TARGET_DIR set to its own folder) and native\qt_host\build-eqtrial\ScanMaster.Editor.QtHost.dll.
#>
param([string]$Dist = 'D:\Projects\ScanMaster\dist\ScanMaster-rust', [string]$Out = 'D:\Projects\ScanMaster\dist\ScanMaster-equation-trial',
       [string]$AppExe = 'D:\Projects\eqtrial-target\release\scanmaster-app.exe')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (Test-Path $Out) { Remove-Item $Out -Recurse -Force }
New-Item -ItemType Directory $Out | Out-Null
Copy-Item "$Dist\*" $Out -Recurse -Exclude 'scan_master.db', 'scanmaster.log', 'scanmaster.old'
Copy-Item $AppExe "$Out\app\ScanMaster.exe" -Force
Copy-Item "$root\native\qt_host\build-eqtrial\ScanMaster.Editor.QtHost.dll" "$Out\app\ScanMaster.Editor.QtHost.dll" -Force
Set-Content "$Out\portable.marker" 'portable'
Set-Content "$Out\equation-trial.marker" 'typeset equations and the NVDA equation file are on in this folder'
Copy-Item "$root\docs\equation-trial\Sample equations.html" $Out
Copy-Item "$root\docs\equation-trial\HOW TO TRY.txt" $Out
& "$PSScriptRoot\build-nvda-equation-addon.ps1" -Out "$Out\ScanMaster-equations.nvda-addon"
"Built $Out"
