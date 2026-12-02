param(
    [switch]$Refine
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "cargo not found. Install Rust: https://rustup.rs"
}
if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
    throw "docker not found. Install Docker Desktop and start it."
}

if (-not (Test-Path ".env")) {
    Copy-Item ".env.example" ".env"
    Write-Host "Created .env from .env.example"
}

Write-Host "Starting PostGIS..."
docker compose up -d db

$ready = $false
for ($i = 0; $i -lt 60; $i++) {
    docker compose exec -T db pg_isready -U hydrokz -d hydrokz 2>$null | Out-Null
    if ($LASTEXITCODE -eq 0) {
        $ready = $true
        break
    }
    Start-Sleep -Seconds 2
}
if (-not $ready) {
    throw "PostGIS did not become ready. Check: docker compose logs db"
}

$cargoArgs = @("run", "-p", "hydrokz-worker", "--", "bootstrap", "--limit", "500")
if ($Refine) {
    $cargoArgs += "--refine"
}

Write-Host "Running bootstrap (first run downloads ~1 GB)..."
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) {
    throw "bootstrap failed"
}

Write-Host ""
Write-Host "Done. Start the app with: .\scripts\run.ps1"
