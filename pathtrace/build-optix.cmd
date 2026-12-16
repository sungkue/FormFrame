@echo off
setlocal
if "%~4"=="" (
  echo usage: build-optix.cmd device.cu host.cu device.ptx host.exe
  exit /b 2
)
if not defined OPTIX_INCLUDE set "OPTIX_INCLUDE=%~dp0optix-dev\include"
if not exist "%OPTIX_INCLUDE%\optix.h" (
  echo Set OPTIX_INCLUDE to the optix-dev include directory.
  exit /b 2
)
if not defined VSCMD_VER (
  for /f "usebackq delims=" %%v in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -find VC\Auxiliary\Build\vcvars64.bat`) do call "%%v" >nul
)
set "FLAGS=--use-local-env -std=c++17 -O3"
nvcc %FLAGS% -I"%OPTIX_INCLUDE%" -ptx -arch=compute_89 "%~1" -o "%~3" || exit /b 1
nvcc %FLAGS% -I"%OPTIX_INCLUDE%" -arch=sm_89 -Xcompiler=/EHsc "%~2" -o "%~4" -lcuda || exit /b 1
cl /nologo /O2 /EHsc /openmp /LD "%~dp0travel.cpp" /link /OUT:"%~dp4travel.dll" || exit /b 1
