# Makes the release zip from what build.cmd built: dist\LiveLeonidaWeather-<version>.zip,
# and dist\SHA256SUMS.txt with its SHA-256. Run build.cmd first. Copies nothing to the game.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$asi = 'dist\LiveLeonidaWeather.asi'
if (-not (Test-Path $asi)) { throw "$asi does not exist. Run build.cmd first." }
$version = (Select-String -Path 'Cargo.toml' -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $version) { throw "No version in Cargo.toml." }

# The .asi must be newer than every source file, or it is not what the sources build.
$newest = Get-ChildItem src, Cargo.toml, Cargo.lock, build.rs -Recurse -File | Sort-Object LastWriteTime | Select-Object -Last 1
if ((Get-Item $asi).LastWriteTime -lt $newest.LastWriteTime) {
    throw "$asi is older than $($newest.FullName). Run build.cmd again."
}
# Nothing of this PC in it (build.cmd checks it too).
if (Select-String -Path $asi -SimpleMatch -Pattern $env:USERPROFILE -Quiet) { throw "$asi has $env:USERPROFILE in it." }

$name = "LiveLeonidaWeather-$version"
$stage = Join-Path 'dist' $name
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Path $stage | Out-Null
Copy-Item $asi, 'README.md', 'README.fr.md', 'CHANGELOG.md', 'LICENSE', 'THIRD_PARTY.md' -Destination $stage
$zip = "dist\$name.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path "$stage\*" -DestinationPath $zip
Remove-Item -Recurse -Force $stage

$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
"$hash  $name.zip" | Set-Content -Path 'dist\SHA256SUMS.txt' -Encoding ascii
Write-Host "Made: $zip"
Write-Host "SHA-256: $hash"
