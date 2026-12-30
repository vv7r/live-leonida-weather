# Copies the built .asi to the game's mods folder. Run ONLY when the user asks.
# If there is already an .asi with that name, it keeps a dated copy first.
# It never touches live_leonida_weather.toml: the plugin writes it at its first load,
# and your own settings stay as they are on an update.
# With the game open under ViceHook: press Insert in the game afterwards to reload the plugins.
param(
    [string]$Asi = (Join-Path $PSScriptRoot 'dist\LiveLeonidaWeather.asi'),
    [string]$Mods = $env:GTA6_MODS_DIR
)
$ErrorActionPreference = 'Stop'
if (-not $Mods) {
    $noted = Join-Path $PSScriptRoot '..\mods-folder.txt'
    if (Test-Path $noted) { $Mods = "$(Get-Content $noted -Raw -Encoding UTF8)".Trim().Trim('"') }
}
if (-not $Mods) {
    throw "Give the mods folder (the one with Kerosene.asi or the VISE host's files): -Mods <folder>, or the GTA6_MODS_DIR variable."
}
if (-not (Test-Path $Asi)) { throw "$Asi does not exist. Build it first with build.cmd." }
if (-not (Test-Path $Mods -PathType Container)) { throw "The mods folder $Mods does not exist." }
# The plugin needs a VISE host: VISE itself, or ViceHook 0.13.0 or newer, which runs VISE plugins.
if (-not (Test-Path (Join-Path $Mods 'ViceHook.dll'))) {
    Write-Warning "There is no ViceHook.dll in $Mods. The mod only loads when a VISE host (VISE, or ViceHook 0.13.0 or newer) loads the .asi files of this folder."
}
$target = Join-Path $Mods (Split-Path $Asi -Leaf)
if (Test-Path $target) {
    $backup = "$target.before-$(Get-Date -Format 'yyyyMMdd-HHmmss')"
    Copy-Item $target $backup
    Write-Host "Backup: $backup"
}
Copy-Item $Asi $target -Force
Write-Host "Installed: $target"
Write-Host "Settings: F4 > Addons > Live Leonida Weather in the Kerosene menu, or live_leonida_weather.toml beside the .asi."
Write-Host "To remove it, delete LiveLeonidaWeather.asi, live_leonida_weather.toml and live_leonida_weather.log."
