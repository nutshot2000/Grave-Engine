@echo off
cd /d "%~dp0.."
rem Build first (quick when nothing changed) so you always play the latest version.
cargo build --release --bin keelwatch
if errorlevel 1 (
  echo.
  echo Keelwatch could not be built. If it is already open, close it and try again.
  pause
  exit /b 1
)
start "" "target\release\keelwatch.exe"
