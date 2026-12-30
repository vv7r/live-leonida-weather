@echo off
rem Turns cover.svg and icon.svg into docs\cover.png (1920x1080) and docs\icon.png (512x512) with Edge.
rem Run make_art.py first.
setlocal
cd /d "%~dp0"
set "EDGE=%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe"
if not exist "%EDGE%" set "EDGE=%ProgramFiles%\Microsoft\Edge\Application\msedge.exe"
if not exist "%EDGE%" (echo Microsoft Edge was not found. & exit /b 1)
"%EDGE%" --headless --disable-gpu --hide-scrollbars --default-background-color=00000000 --window-size=1920,1080 --screenshot="%~dp0..\cover.png" "file:///%~dp0cover.svg" >nul 2>&1
"%EDGE%" --headless --disable-gpu --hide-scrollbars --default-background-color=00000000 --window-size=512,512 --screenshot="%~dp0..\icon.png" "file:///%~dp0icon.svg" >nul 2>&1
dir /b "%~dp0..\cover.png" "%~dp0..\icon.png"
