@echo off
setlocal
set "ROOT=%~dp0"
if exist "%ROOT%target\release\syrt.exe" (
  "%ROOT%target\release\syrt.exe" %*
  exit /b %ERRORLEVEL%
)
if exist "%ROOT%target\debug\syrt.exe" (
  "%ROOT%target\debug\syrt.exe" %*
  exit /b %ERRORLEVEL%
)
echo syrt.cmd: could not find built syrt.exe under target\release or target\debug. 1>&2
echo syrt.cmd: build it with: cargo build --release 1>&2
exit /b 1
