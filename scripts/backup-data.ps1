param(
    [switch]$Full,
    [switch]$WithoutGlo30,
    [string]$OutDir = "backups"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not (Test-Path "data")) {
    throw "data/ not found in $root"
}

if (-not [System.IO.Path]::IsPathRooted($OutDir)) {
    $OutDir = Join-Path $root $OutDir
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$stamp = Get-Date -Format "yyyyMMdd-HHmm"
$archive = Join-Path $OutDir "hydrokz-data-$stamp.tar"

if ($Full) {
    & tar -cf $archive -C $root "data"
} elseif ($WithoutGlo30) {
    & tar -cf $archive --exclude "data/raw/glo30" -C $root "data/raw"
} else {
    & tar -cf $archive -C $root "data/raw"
}

if ($LASTEXITCODE -ne 0) {
    throw "tar failed"
}

$hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
$name = Split-Path -Leaf $archive
"$hash  $name" | Out-File -LiteralPath "$archive.sha256" -Encoding ascii

$size = [math]::Round((Get-Item -LiteralPath $archive).Length / 1GB, 2)
Write-Host ""
Write-Host "Backup:   $archive"
Write-Host "Size:     $size GB"
Write-Host "SHA256:   $hash"
Write-Host "Checksum: $archive.sha256"
Write-Host ""
Write-Host "Restore:  .\scripts\restore-data.ps1 `"$archive`""
