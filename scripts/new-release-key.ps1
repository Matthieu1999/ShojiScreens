<#
.SYNOPSIS
Creates the key that signs ShojiScreens installers. Run it once.

.DESCRIPTION
The private key goes into a .pfx file protected by a password. Keep that file outside the
repository, with a copy somewhere safe: whoever has it can sign updates, and without it the
installed versions can no longer update themselves.

The public key goes into installer\release-key.pub. The app embeds it and installs an update
only if its installer is signed with this key.

.EXAMPLE
.\scripts\new-release-key.ps1 -Pfx D:\keys\shojiscreens-release.pfx
#>
param(
    # Where to write the private key. Outside the repository.
    [Parameter(Mandatory = $true)] [string]$Pfx,
    # Where to write the public key. The default is the one the app embeds.
    [string]$PublicKey,
    # Asked for when not given.
    [Security.SecureString]$Password,
    # Replaces an existing key. Installed versions then cannot update themselves to versions
    # signed with the new one: their users must download one update by hand.
    [switch]$Force
)
$ErrorActionPreference = 'Stop'

$repo = Split-Path $PSScriptRoot -Parent
# Not a parameter default: under powershell -File, PowerShell 5.1 leaves $PSScriptRoot empty there.
if (-not $PublicKey) { $PublicKey = Join-Path $repo 'installer\release-key.pub' }
$Pfx = [IO.Path]::GetFullPath($Pfx)
if ($Pfx.StartsWith($repo + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw "Keep the private key outside the repository, not in $Pfx."
}
if (((Test-Path $Pfx) -or (Test-Path $PublicKey)) -and -not $Force) {
    throw 'A release key already exists. Replacing it stops installed versions from updating themselves: add -Force to do it anyway.'
}
if (-not $Password) {
    $Password = Read-Host 'Password for the key file' -AsSecureString
    $again = Read-Host 'The same password again' -AsSecureString
    $plain = { param($s) (New-Object Net.NetworkCredential('', $s)).Password }
    if ((& $plain $Password) -ne (& $plain $again)) { throw 'The two passwords differ.' }
    if ((& $plain $Password).Length -lt 12) { throw 'Use a password of 12 characters or more.' }
}

# ECDSA on the P-256 curve with SHA-256: Windows checks it without any extra library.
$key = [Security.Cryptography.ECDsa]::Create([Security.Cryptography.ECCurve+NamedCurves]::nistP256)
$request = New-Object Security.Cryptography.X509Certificates.CertificateRequest(
    'CN=ShojiScreens Release', $key, [Security.Cryptography.HashAlgorithmName]::SHA256)
$certificate = $request.CreateSelfSigned([DateTimeOffset]::UtcNow.AddDays(-1), [DateTimeOffset]::UtcNow.AddYears(100))
$pfxBytes = $certificate.Export([Security.Cryptography.X509Certificates.X509ContentType]::Pfx, $Password)
New-Item -ItemType Directory -Force (Split-Path $Pfx -Parent) | Out-Null
[IO.File]::WriteAllBytes($Pfx, $pfxBytes)

# The public key: the X and Y of the curve point, in hexadecimal.
$point = $key.ExportParameters($false).Q
$hex = -join (($point.X + $point.Y) | ForEach-Object { $_.ToString('x2') })
[IO.File]::WriteAllText($PublicKey, "$hex`n")

"Private key: $Pfx"
"Public key:  $PublicKey"
'Keep a copy of the private key and its password somewhere safe, and never commit them.'
