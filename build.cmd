@echo off
rem Tests and builds the plugin, and checks that a VISE host and Kerosene can find its
rem entry points.
rem Copies nothing to the game.
setlocal
cd /d "%~dp0"

echo === Tests (cargo test) ===
cargo test || exit /b 1

echo.
echo === Release build ===
rem The compiler writes the paths of its sources into the file, your user folder among them.
rem They are replaced, so that the .asi says nothing about the PC it was built on.
cargo build --release --config "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=%USERPROFILE%=~','--remap-path-prefix=%CD%=.']" || exit /b 1
if not exist dist mkdir dist
copy /y target\release\live_leonida_weather.dll dist\LiveLeonidaWeather.asi >nul || exit /b 1

echo.
echo === Entry points for the VISE host ===
for %%E in (vise_plugin_init vise_plugin_shutdown) do (
  findstr /m /c:"%%E" dist\LiveLeonidaWeather.asi >nul || (echo MISSING %%E: a VISE host would not load the mod & exit /b 1)
  echo   %%E: found
)

echo.
echo === Entry points for the Kerosene menu ===
for %%E in (kerosene_addon_info kerosene_addon_init kerosene_addon_shutdown kerosene_addon_manifest) do (
  findstr /m /c:"%%E" dist\LiveLeonidaWeather.asi >nul || (echo MISSING %%E: Kerosene would not see the mod & exit /b 1)
  echo   %%E: found
)

echo.
echo === Nothing of this PC in the file ===
powershell -NoProfile -Command "if (Select-String -Path 'dist\LiveLeonidaWeather.asi' -SimpleMatch -Pattern $env:USERPROFILE -Quiet) { exit 1 }" || (echo The .asi still has "%USERPROFILE%" in it & exit /b 1)
echo   no path of this PC's user folder: ok

echo.
echo Done: dist\LiveLeonidaWeather.asi
echo Optional, needs gcc and a network: test\run_host_sim.cmd runs it in a stand-in VISE host and Kerosene.
