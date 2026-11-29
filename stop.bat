@echo off
setlocal

taskkill /IM pchelper.exe /F >nul 2>&1
if errorlevel 1 (
    echo PCHelper is not running.
) else (
    echo PCHelper stopped.
)

endlocal
