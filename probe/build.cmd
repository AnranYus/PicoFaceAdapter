@echo off
setlocal
set VC_BIN=C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64
set VC_INC=C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\MSVC\14.44.35207\include
set VC_LIB=C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\MSVC\14.44.35207\lib\x64
set PATH=%VC_BIN%;%PATH%

set PROBE_DIR=c:\Users\Anran\Documents\src\pico-face-adapter\probe
if not exist "%PROBE_DIR%\pico_pipe_redirect\bin\win64" mkdir "%PROBE_DIR%\pico_pipe_redirect\bin\win64"

echo === Generating minimal import libs ===
lib /nologo /MACHINE:X64 /DEF:"%PROBE_DIR%\kernel32.def" /OUT:"%PROBE_DIR%\kernel32.lib"
if errorlevel 1 exit /b 1
lib /nologo /MACHINE:X64 /DEF:"%PROBE_DIR%\msvcrt.def" /OUT:"%PROBE_DIR%\msvcrt.lib"
if errorlevel 1 exit /b 1

echo === Building driver_pico_pipe_redirect.dll ===
cl /nologo /O2 /GS- /EHs-c- /GR- /I"%VC_INC%" /c "%PROBE_DIR%\driver_pico_pipe_redirect.cpp" /Fo:"%PROBE_DIR%\driver_pico_pipe_redirect.obj"
if errorlevel 1 exit /b 1
link /nologo /DLL /NODEFAULTLIB /ENTRY:DllMain /MACHINE:X64 ^
     "%PROBE_DIR%\driver_pico_pipe_redirect.obj" "%VC_LIB%\chkstk.obj" ^
     "%PROBE_DIR%\kernel32.lib" "%PROBE_DIR%\msvcrt.lib" ^
     /OUT:"%PROBE_DIR%\pico_pipe_redirect\bin\win64\driver_pico_pipe_redirect.dll"
if errorlevel 1 exit /b 1

echo === Building pico_pipe_proxy.exe ===
cl /nologo /O2 /GS- /EHs-c- /GR- /I"%VC_INC%" /c "%PROBE_DIR%\pico_pipe_proxy.cpp" /Fo:"%PROBE_DIR%\pico_pipe_proxy.obj"
if errorlevel 1 exit /b 1
link /nologo /SUBSYSTEM:CONSOLE /NODEFAULTLIB /ENTRY:mainCRTStartup /MACHINE:X64 ^
     "%PROBE_DIR%\pico_pipe_proxy.obj" "%VC_LIB%\chkstk.obj" ^
     "%PROBE_DIR%\kernel32.lib" "%PROBE_DIR%\msvcrt.lib" ^
     /OUT:"%PROBE_DIR%\pico_pipe_proxy.exe"
if errorlevel 1 exit /b 1

echo === Verifying DLL exports ===
dumpbin /EXPORTS "%PROBE_DIR%\pico_pipe_redirect\bin\win64\driver_pico_pipe_redirect.dll" | findstr HmdDriverFactory

echo === BUILD SUCCESS ===
