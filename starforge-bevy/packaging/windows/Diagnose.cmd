@echo off
setlocal EnableExtensions DisableDelayedExpansion
pushd "%~dp0" || goto badfolder
if not exist ".\starforge-bevy.exe" goto incomplete
if not exist ".\assets\" goto incomplete
set "STARFORGE_ASSET_DIR=%~dp0assets"
if not defined WGPU_BACKEND set "WGPU_BACKEND=vulkan"
set "RUST_BACKTRACE=1"
set "RUST_LOG=info,bevy_render::renderer=debug,wgpu_core=info,wgpu_hal=info,naga=warn"
set "log=logs\startup.log"
set "rc="
if not exist ".\logs\" mkdir ".\logs" >nul 2>&1
if not exist ".\logs\" goto nolog
if exist "%log%\" goto nolog
if exist "logs\startup-previous.log\" goto nolog
if exist "%log%" move /y "%log%" "logs\startup-previous.log" >nul 2>&1
if exist "%log%" goto nolog
echo Recording this session to logs\startup.log.
echo Reproduce the issue in the game, then quit if it is still running.
call :run > "%log%" 2>&1
if defined rc goto finished

:nolog
set "log="
echo Cannot write logs\startup.log. Starting with console output only.
echo Use a writable folder to save diagnostics.
call :run

:finished
echo Game exit code: %rc%
if defined log echo See logs\startup.log for details. Check personal paths before sharing.
goto done

:run
echo STARFORGE Windows session diagnostics
set WGPU_BACKEND
echo Save folder:
".\starforge-bevy.exe" --print-saves-dir
".\starforge-bevy.exe"
set "rc=%errorlevel%"
echo Exit code: %rc%
exit /b %rc%

:incomplete
echo Missing game files. Extract the complete ZIP to a writable folder.
set "rc=2"

:done
popd
if not defined STARFORGE_NO_PAUSE pause
exit /b %rc%

:badfolder
echo Cannot access the package folder. Extract the ZIP before launching.
if not defined STARFORGE_NO_PAUSE pause
exit /b 1
