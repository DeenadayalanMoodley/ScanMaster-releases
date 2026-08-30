@echo off
setlocal
cd /d "%~dp0"
set "SCANMASTER_HOME=%~dp0"
".venv\Scripts\python.exe" -m scanmaster_app.app
