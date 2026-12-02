<#
.SYNOPSIS
Publishes the version in Cargo.toml as a GitHub release: builds, signs, checks, uploads.

.DESCRIPTION
Run it from an up-to-date main, once the CI of main has passed. It builds the release and the
installer, signs the installer with the release key, and creates the release v<version> with
ShojiScreens-Setup-<version>.exe and its .sig: the app looks for exactly these.

.EXAMPLE
.\scripts\release.ps1 -Pfx D:\keys\shojiscreens-release.pfx -Notes notes.md
#>
param(
    [Parameter(Mandatory = $true)] [string]$Pfx,
    # The release notes, in Markdown.
    [Parameter(Mandatory = $true)] [string]$Notes,
    # Asked for when not given.
    [Security.SecureString]$Password,
    # Builds and signs, without the checks on main and without publishing.
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)

function Invoke-Step([string]$Name, [scriptblock]$Command) {
    # Tools write their progress to stderr: only their exit code tells a failure.
    $ErrorActionPreference = 'Continue'
    & $Command 2>&1 | ForEach-Object { "$_" }
    if ($LASTEXITCODE -ne 0) { throw "$Name failed." }
}

$version = ([regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([^"]+)"')).Groups[1].Value
$tag = "v$version"
if (-not (Test-Path $Notes)) { throw "No release notes at $Notes." }

if (-not $DryRun) {
    if ((git branch --show-current) -ne 'main') { throw 'Release from main.' }
    if (git status --porcelain) { throw 'Commit or stash your changes first.' }
    Invoke-Step 'git fetch' { git fetch --quiet origin }
    $head = git rev-parse HEAD
    if ($head -ne (git rev-parse origin/main)) { throw 'main is not the same as on GitHub: pull or push first.' }
    if (git ls-remote --tags origin $tag) { throw "$tag is already published." }
    $ci = gh run list --workflow ci.yml --commit $head --json conclusion --jq '.[0].conclusion'
    if ($ci -ne 'success') { throw "The CI of main has not passed for $head yet (status: '$ci')." }
}

Invoke-Step 'The release build' { cargo build --release --locked }
$iscc = @("$env:LOCALAPPDATA\Programs", ${env:ProgramFiles(x86)}, $env:ProgramFiles) |
    ForEach-Object { Join-Path $_ 'Inno Setup 6\ISCC.exe' } | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 is not installed.' }
Invoke-Step 'The installer' { & $iscc -Qp installer\shojiscreens.iss }
$installer = "target\installer\ShojiScreens-Setup-$version.exe"
& "$PSScriptRoot\sign-release.ps1" -Installer $installer -Pfx $Pfx -Password $Password

if ($DryRun) {
    "Dry run: $installer and its signature are ready; nothing was published."
    return
}
# The notes go through a file: PowerShell 5.1 drops the quotes inside an argument.
Invoke-Step 'The release' {
    gh release create $tag $installer "$installer.sig" --target main --title "ShojiScreens $version" --notes-file $Notes
}
"Published $tag."
