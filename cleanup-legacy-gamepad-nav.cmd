@echo off
rem Removes the machine-wide gamepad-navigation override that older versions
rem of Reverse Controller wrote under HKLM and never cleaned up.
rem
rem The app no longer writes that key: it turns the setting off for the
rem current user only, and puts it back when it stops. This script just
removes the leftover from the old builds.
rem
rem Run this file as administrator.

set "KEY=HKLM\SOFTWARE\Microsoft\Input\Settings\ControllerProcessor\ControllerToVKMapping"

net session >nul 2>&1
if %errorlevel% neq 0 (
    echo Requesting administrator approval...
    powershell -NoProfile -Command "Start-Process -FilePath '%~f0' -Verb RunAs"
    exit /b
)

echo Before:
reg query "%KEY%" /v Enabled 2>nul

reg delete "%KEY%" /v Enabled /f >nul 2>&1

echo.
echo After:
reg query "%KEY%" /v Enabled 2>nul || echo   (no override left - Windows behaves normally again)
echo.
echo Done. Press any key to close.
pause >nul
