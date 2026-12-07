@echo off
rem Runs setup.ps1 (Windows PowerShell, no execution-policy change needed). Arguments are passed on,
rem for example:  setup.cmd -KicadPath "D:\KiCad\10.0"   or   setup.cmd -Yes   or   setup.cmd -DryRun
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0setup.ps1" %*
if errorlevel 1 (
  echo.
  echo Setup stopped with an error. See the message above.
  pause
  exit /b 1
)
