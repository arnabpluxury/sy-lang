@echo off
setlocal
set "ROOT=%~dp0"
if exist "%ROOT%target\release\syc.exe" (
  "%ROOT%target\release\syc.exe" %*
  exit /b %ERRORLEVEL%
)
if exist "%ROOT%target\debug\syc.exe" (
  "%ROOT%target\debug\syc.exe" %*
  exit /b %ERRORLEVEL%
)
echo syc.cmd: could not find built syc.exe under target\release or target\debug. 1>&2
echo syc.cmd: build it with: cargo build --release 1>&2
exit /b 1
