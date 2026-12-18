$ErrorActionPreference = 'Stop'
$env:Path = 'C:\Users\blind\AppData\Local\Programs\Python\Python312;' + $env:Path
$v = '2.84.0'
Set-Location D:\Projects\ScanMaster
python scripts\build-help.py
python scripts\build-help.py --check
cargo test --manifest-path rust\Cargo.toml -p scanmaster-core -p scanmaster-app -p scanmaster-speech-hosts 2>&1 | Select-String 'test result|FAILED|panicked'
.\build-release-rust.ps1 -Portable 2>&1 | Out-Null
$exe = 'dist\ScanMaster-rust\app\ScanMaster.exe'
if (-not [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe)).Contains($v)) { throw 'exe lacks version' }
'PART A DONE'
