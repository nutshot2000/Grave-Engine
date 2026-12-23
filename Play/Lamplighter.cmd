@echo off
cd /d "%~dp0.."
cargo build --release --bin grave-engine
if errorlevel 1 (
  echo Could not build the engine. See the message above.
  pause
  exit /b 1
)
start "" "target\release\grave-engine.exe" --play "games\lamplighter.game"
