@echo off
setlocal
if not defined VSCMD_VER (
  for /f "usebackq delims=" %%v in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -find VC\Auxiliary\Build\vcvars64.bat`) do call "%%v" >nul
)
cl /nologo /O2 /EHsc /openmp /LD "%~dp0travel.cpp" /link /OUT:travel.dll || exit /b 1
