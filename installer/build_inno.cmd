@echo off
setlocal

where iscc.exe >nul 2>nul
if errorlevel 1 (
  echo Inno Setup compiler not found on PATH. Install Inno Setup and try again. 1>&2
  echo Expected iscc.exe available. 1>&2
  exit /b 1
)

iscc.exe "%~dp0setup.iss"
