@echo off
setlocal
set "ROOT=%~dp0"
if exist "%ROOT%target\release\sy.exe" (
  "%ROOT%target\release\sy.exe" %*
  exit /b %ERRORLEVEL%
)
if exist "%ROOT%target\debug\sy.exe" (
  "%ROOT%target\debug\sy.exe" %*
  exit /b %ERRORLEVEL%
)
echo sy.cmd: could not find built sy.exe under target\release or target\debug. 1>&2
echo sy.cmd: build it with: cargo build --release 1>&2
exit /b 1
