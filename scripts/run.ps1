$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "cargo not found. Install Rust: https://rustup.rs"
}
if (-not (Get-Command docker -ErrorAction SilentlyContinue)) {
    throw "docker not found. Install Docker Desktop and start it."
}

docker compose up -d db
Write-Host "PostGIS is starting. Web will apply migrations automatically."
& cargo run -p hydrokz-web
