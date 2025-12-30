@echo off
setlocal EnableExtensions
set "ROOT=%~dp0"
set "OUT=%ROOT%out"
set "PF86=%SystemDrive%\PROGRA~2"
set "WIXBIN="
set "REPO="
pushd "%ROOT%.." >nul 2>nul
set "REPO=%CD%"
popd >nul 2>nul

set "CANDLE=candle.exe"
set "LIGHT=light.exe"
set "HEAT=heat.exe"
set "EXT_UTIL=WixUtilExtension"
set "EXT_UI=WixUIExtension"

where candle.exe >nul 2>nul
if errorlevel 1 goto :try_default

where light.exe >nul 2>nul
if errorlevel 1 (
  echo WiX Toolset light.exe not found on PATH. Install WiX Toolset and try again. 1>&2
  exit /b 1
)

where heat.exe >nul 2>nul
if errorlevel 1 (
  echo WiX Toolset heat.exe not found on PATH. Install WiX Toolset and try again. 1>&2
  exit /b 1
)
goto :have_wix

:try_default
if exist "%PF86%\WiX Toolset v3.14\bin\candle.exe" goto :use_default_314
if exist "%PF86%\WiX Toolset v3.11\bin\candle.exe" goto :use_default_311

for /d %%D in ("%PF86%\WiX Toolset v3.*") do (
  if exist "%%D\bin\candle.exe" set "WIXBIN=%%D\bin"
)
if not "%WIXBIN%"=="" goto :use_wixbin

echo WiX Toolset not found on PATH and default WiX v3.11 folder not found. 1>&2
echo Install WiX Toolset v3.11 (candle.exe/light.exe) and try again. 1>&2
exit /b 1

:use_default_314
set "WIXBIN=%PF86%\WiX Toolset v3.14\bin"
set "CANDLE=%PF86%\WiX Toolset v3.14\bin\candle.exe"
set "LIGHT=%PF86%\WiX Toolset v3.14\bin\light.exe"
set "HEAT=%PF86%\WiX Toolset v3.14\bin\heat.exe"
goto :have_wix

:use_default_311
set "WIXBIN=%PF86%\WiX Toolset v3.11\bin"
set "CANDLE=%PF86%\WiX Toolset v3.11\bin\candle.exe"
set "LIGHT=%PF86%\WiX Toolset v3.11\bin\light.exe"
set "HEAT=%PF86%\WiX Toolset v3.11\bin\heat.exe"
goto :have_wix

:use_wixbin
set "CANDLE=%WIXBIN%\candle.exe"
set "LIGHT=%WIXBIN%\light.exe"
set "HEAT=%WIXBIN%\heat.exe"

:have_wix
if not "%WIXBIN%"=="" (
  set "EXT_UTIL=%WIXBIN%\WixUtilExtension.dll"
  set "EXT_UI=%WIXBIN%\WixUIExtension.dll"
)
if not exist "%OUT%" mkdir "%OUT%" >nul 2>nul

if not exist "%REPO%\stdlib\lib" (
  echo Stdlib folder not found: %REPO%\stdlib\lib 1>&2
  exit /b 1
)

if not exist "%REPO%\runtime" (
  mkdir "%REPO%\runtime" >nul 2>nul
)

"%HEAT%" dir "%REPO%\stdlib\lib" -cg cgStdlib -dr LIBFOLDER -srd -gg -g1 -sfrag -var var.StdlibRoot -out "%OUT%\Stdlib.wxs"
if errorlevel 1 exit /b 1

"%HEAT%" dir "%REPO%\runtime" -cg cgRuntimeFiles -dr RUNTIMEFOLDER -srd -gg -g1 -sfrag -var var.RuntimeRoot -out "%OUT%\Runtime.wxs"
if errorlevel 1 exit /b 1

del /q "%OUT%\SyLang.wixobj" 1>nul 2>nul
del /q "%OUT%\Stdlib.wixobj" 1>nul 2>nul
del /q "%OUT%\Runtime.wixobj" 1>nul 2>nul

"%CANDLE%" -nologo -arch x64 -dRepoRoot="%REPO%" -ext "%EXT_UTIL%" -ext "%EXT_UI%" -out "%OUT%\SyLang.wixobj" "%ROOT%SyLang.wxs"
if errorlevel 1 exit /b 1

"%CANDLE%" -nologo -arch x64 -dStdlibRoot="%REPO%\stdlib\lib" -out "%OUT%\Stdlib.wixobj" "%OUT%\Stdlib.wxs"
if errorlevel 1 exit /b 1

"%CANDLE%" -nologo -arch x64 -dRuntimeRoot="%REPO%\runtime" -out "%OUT%\Runtime.wixobj" "%OUT%\Runtime.wxs"
if errorlevel 1 exit /b 1

"%LIGHT%" -nologo -ext "%EXT_UTIL%" -ext "%EXT_UI%" -out "%OUT%\SyLang.msi" "%OUT%\SyLang.wixobj" "%OUT%\Stdlib.wixobj" "%OUT%\Runtime.wixobj"
if errorlevel 1 exit /b 1

echo Built: %OUT%\SyLang.msi
