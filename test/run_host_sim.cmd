@echo off
rem Runs the built plugin in a stand-in VISE host and Kerosene (test\vise_host_sim.c),
rem without the game. Needs gcc on PATH, the headers vise.h and kerosene_addon.h, and a
rem network: the plugin makes a few real requests to Open-Meteo. Takes about half a minute.
rem Run build.cmd first. Copies nothing to the game.
rem
rem vise.h is looked for in %VISE_INCLUDE% and kerosene_addon.h in %KEROSENE_INCLUDE%, else
rem in the copies under third_party\.
setlocal
cd /d "%~dp0.."

if "%VISE_INCLUDE%"=="" set "VISE_INCLUDE=%~dp0..\third_party\vise"
if not exist "%VISE_INCLUDE%\vise.h" (
  echo vise.h is not in "%VISE_INCLUDE%". Set VISE_INCLUDE to the folder that has it.
  exit /b 2
)
if "%KEROSENE_INCLUDE%"=="" set "KEROSENE_INCLUDE=%~dp0..\third_party\kerosene"
if not exist "%KEROSENE_INCLUDE%\kerosene_addon.h" (
  echo kerosene_addon.h is not in "%KEROSENE_INCLUDE%". Set KEROSENE_INCLUDE to the folder that has it.
  exit /b 2
)
if not exist dist\LiveLeonidaWeather.asi (
  echo dist\LiveLeonidaWeather.asi does not exist. Run build.cmd first.
  exit /b 2
)

rem A folder of its own: the plugin writes its .toml and .log beside the .asi.
set "SIM=%~dp0..\target\host_sim"
if exist "%SIM%" rmdir /s /q "%SIM%"
mkdir "%SIM%" || exit /b 2
copy /y dist\LiveLeonidaWeather.asi "%SIM%\LiveLeonidaWeather.asi" >nul || exit /b 2

gcc -O1 -Wall -Wextra -I "%VISE_INCLUDE%" -I "%KEROSENE_INCLUDE%" test\vise_host_sim.c -o "%SIM%\vise_host_sim.exe" || exit /b 2
"%SIM%\vise_host_sim.exe" "%SIM%\LiveLeonidaWeather.asi" 20
set RESULT=%ERRORLEVEL%
echo.
echo === %SIM%\live_leonida_weather.log ===
type "%SIM%\live_leonida_weather.log"
exit /b %RESULT%
