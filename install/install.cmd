@echo off
rem For double-clicking: runs install.ps1 and keeps the window open, so that its messages can be read.
if not exist "%~dp0install.ps1" (
  echo Unpack the zip first: right-click it and choose "Extract all".
  echo Then double-click install.cmd in the unpacked folder.
  echo.
  pause
  exit /b 1
)
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" %*
set code=%errorlevel%
echo.
pause
exit /b %code%
