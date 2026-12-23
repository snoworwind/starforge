@echo off
setlocal
cd /d "%~dp0"
if not exist starforge-bevy.exe (
 echo Place this file beside starforge-bevy.exe.
 pause
 exit /b 1
)
echo 1 Normal   2 Original lighting loop   3 No sun cascades
echo 4 No sun contact shadows   5 No volumetric sunlight
choice /c 12345 /n /m "Select a capture [1-5]: "
set "probe=%errorlevel%"
set "flags="
if "%probe%"=="2" set "flags=--no-solar-culling"
if "%probe%"=="3" set "flags=--no-sun-cascades"
if "%probe%"=="4" set "flags=--no-sun-contact"
if "%probe%"=="5" set "flags=--no-sun-volumetric"
set "log=solar-%probe%-%RANDOM%.log"
echo Recording to %log%. Exit the game to finish.
starforge-bevy.exe --frame-profile --gpu-timings --lod-log %flags% >"%log%" 2>&1
echo Log saved in %CD%\%log%
pause
