@echo off
setlocal EnableExtensions DisableDelayedExpansion
pushd "%~dp0" || goto badfolder
if not exist ".\starforge-bevy.exe" goto incomplete
set "STARFORGE_ASSET_DIR=%~dp0assets"
".\starforge-bevy.exe" --art-audit
set "rc=%errorlevel%"
echo.
echo Asset audit exit code: %rc%
echo Reports: target\art-audit
goto done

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
