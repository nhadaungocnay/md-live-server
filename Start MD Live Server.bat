@echo off
cd /d "%~dp0"
set "RUST_BIN=%~dp0target\release\md-live-server.exe"
if not exist "%RUST_BIN%" (
  echo Building MD Live Server with Cargo...
  where cargo >nul 2>nul
  if %errorlevel% neq 0 (
    echo Cargo/Rust not found. Please install Rust from https://rustup.rs/
    pause
    exit /b 1
  )
  cargo build --release
  if %errorlevel% neq 0 pause & exit /b 1
)
"%RUST_BIN%" --open
if %errorlevel% neq 0 pause
