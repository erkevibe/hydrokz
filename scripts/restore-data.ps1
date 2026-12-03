param(
    [Parameter(Mandatory = $true)]
    [string]$Archive
)

$ErrorActionPreference = "Stop"
$archivePath = (Resolve-Path -LiteralPath $Archive).Path
$hashFile = "$archivePath.sha256"

if (Test-Path -LiteralPath $hashFile) {
    $expected = ((Get-Content -LiteralPath $hashFile -TotalCount 1) -split "\s+")[0]
    $actual = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash
    if ($expected -ne $actual) {
        throw "SHA-256 mismatch: expected $expected, got $actual"
    }
    Write-Host "Checksum OK"
}

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

& tar -xf $archivePath -C $root
if ($LASTEXITCODE -ne 0) {
    throw "tar failed"
}

Write-Host "Restored to $root"
Write-Host "Next: .\scripts\bootstrap.ps1 — fetch will skip existing files."
