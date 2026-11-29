@echo off
setlocal
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

echo Building PCHelper...
cargo build --offline
if errorlevel 1 (
    echo Offline build failed, trying online build...
    cargo build
    if errorlevel 1 (
        echo Build failed.
        exit /b 1
    )
)

echo Starting PCHelper...
start "" "%~dp0target\debug\pchelper.exe"
endlocal
