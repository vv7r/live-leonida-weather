# Publishes the version in Cargo.toml: a signed commit of what changed, a signed tag, the
# signed checksum file, then the push and the GitHub release with the zip.
#
# Run it yourself, in a terminal: the signing key asks for its passphrase (three times: the
# commit, the tag, the checksum file). Run build.cmd and package.ps1 first.
#
#   powershell -ExecutionPolicy Bypass -File release.ps1
#   powershell -ExecutionPolicy Bypass -File release.ps1 -Message "What changed" -PortWatchCode portwatch-verify-xxxx
#
# -PortWatchCode writes the code PortWatch gives you into .portwatch (once is enough).
# -DryRun shows what would be done and changes nothing.
param(
    [string]$Message,
    [string]$PortWatchCode,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

function Write-Utf8 {
    # A text file in UTF-8 without the byte order mark Windows PowerShell would put first.
    param([string]$Path, [string[]]$Lines)
    [System.IO.File]::WriteAllLines($Path, $Lines, (New-Object System.Text.UTF8Encoding $false))
}

function Invoke-Checked {
    # Runs a program and stops the script when it fails.
    param([string]$What, [scriptblock]$Command)
    Write-Host ""
    Write-Host "== $What" -ForegroundColor Cyan
    if ($DryRun) { Write-Host "   (dry run: skipped)"; return }
    & $Command
    if ($LASTEXITCODE -ne 0) { throw "$What failed (exit code $LASTEXITCODE). Nothing after this step was done." }
}

$version = (Select-String -Path 'Cargo.toml' -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$tag = "v$version"
$zip = "dist\LiveLeonidaWeather-$version.zip"
$sums = 'dist\SHA256SUMS.txt'
$signature = "$sums.sig"
$key = (git config user.signingkey)
if (-not $key) { throw "No signing key is set for this repository (git config user.signingkey)." }
$privateKey = $key -replace '\.pub$', ''
$signer = (git config user.email)

# ---- Checks before anything is changed ----
if (-not (Test-Path $zip)) { throw "$zip does not exist. Run build.cmd, then package.ps1." }
$expected = ((Get-Content $sums | Select-Object -First 1) -split '\s+')[0]
$actual = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
if ($expected -ne $actual) { throw "$sums does not match $zip. Run package.ps1 again." }
$newest = Get-ChildItem src, Cargo.toml, Cargo.lock, build.rs, README.md, README.fr.md, CHANGELOG.md, LICENSE, THIRD_PARTY.md -Recurse -File |
    Sort-Object LastWriteTime | Select-Object -Last 1
if ((Get-Item $zip).LastWriteTime -lt $newest.LastWriteTime) {
    throw "$zip is older than $($newest.Name). Run build.cmd, then package.ps1."
}
if (git tag --list $tag) { throw "The tag $tag exists already. Raise the version in Cargo.toml for a new release." }
if ((git config commit.gpgsign) -ne 'true') { throw "Commits are not signed in this repository (git config commit.gpgsign true)." }

Write-Host "Version $version, tag $tag"
Write-Host "Zip     $zip"
Write-Host "SHA-256 $actual"
Write-Host "Signed  with $key, as $signer"

# ---- PortWatch's verification file ----
if ($PortWatchCode) {
    if ($PortWatchCode -notmatch '^[A-Za-z0-9_-]{8,64}$') { throw "That does not look like a PortWatch code: $PortWatchCode" }
    if (-not $DryRun) { Set-Content -Path '.portwatch' -Value $PortWatchCode -Encoding ascii }
    Write-Host "PortWatch code written to .portwatch"
}

# ---- The signed commit ----
git add -A
$staged = git diff --cached --name-only
if ($staged) {
    if (-not $Message) {
        if (git rev-parse --verify --quiet HEAD) { throw "There are changes to commit: give -Message `"what changed`"." }
        $Message = "Live Leonida Weather $version"
    }
    $messageFile = Join-Path $env:TEMP "llw-commit-message.txt"
    # The trailer credits the assistant the code was written with.
    Write-Utf8 $messageFile @($Message, '', 'Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>')
    Write-Host ""
    Write-Host "$(@($staged).Count) file(s) to commit. The key asks for its passphrase now."
    Invoke-Checked "Signed commit" { git commit -S -F $messageFile }
    Remove-Item $messageFile -ErrorAction SilentlyContinue
} else {
    Write-Host "Nothing new to commit."
}
Invoke-Checked "Check the commit's signature" { git verify-commit HEAD }

# ---- The signed tag ----
Write-Host "The key asks for its passphrase again, for the tag."
Invoke-Checked "Signed tag $tag" { git tag -s $tag -m "Live Leonida Weather $version" }
Invoke-Checked "Check the tag's signature" { git verify-tag $tag }

# ---- The signed checksum file ----
if (-not $DryRun -and (Test-Path $signature)) { Remove-Item $signature }
Write-Host "And once more, for the checksum file."
Invoke-Checked "Sign $sums" { & (git config gpg.ssh.program) -Y sign -f $privateKey -n file $sums }
Invoke-Checked "Check that signature" {
    cmd /c "`"$(git config gpg.ssh.program)`" -Y verify -f allowed_signers -I $signer -n file -s $signature < $sums"
}

# ---- Out to GitHub ----
Invoke-Checked "Push the branch" { git push -u origin main }
Invoke-Checked "Push the tag" { git push origin $tag }

# The release notes: this version's part of CHANGELOG.md.
$notes = Join-Path $env:TEMP "llw-release-notes.md"
$lines = Get-Content 'CHANGELOG.md' -Encoding UTF8
$start = ($lines | Select-String -Pattern "^## $([regex]::Escape($version))\s*$" | Select-Object -First 1).LineNumber
if (-not $start) { throw "CHANGELOG.md has no '## $version' section." }
$rest = $lines[$start..($lines.Count - 1)]
$next = ($rest | Select-String -Pattern '^## ' | Select-Object -First 1).LineNumber
if ($next) { $rest = $rest[0..($next - 2)] }
$body = @($rest) + @('', "SHA-256 of ``LiveLeonidaWeather-$version.zip``: ``$actual``", '',
    'The README says how to check the zip and its signature: "Checking what you download".')
Write-Utf8 $notes $body
Invoke-Checked "GitHub release $tag" {
    gh release create $tag $zip $sums $signature --verify-tag --title "Live Leonida Weather $version" --notes-file $notes
}
Remove-Item $notes -ErrorAction SilentlyContinue

Write-Host ""
if ($DryRun) { Write-Host "Dry run: nothing was changed." -ForegroundColor Yellow }
else { Write-Host "Published: $(gh repo view --json url --jq '.url')/releases/tag/$tag" -ForegroundColor Green }
