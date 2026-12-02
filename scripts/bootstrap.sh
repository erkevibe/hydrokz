#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

command -v cargo >/dev/null || { echo "cargo not found. Install Rust: https://rustup.rs"; exit 1; }
command -v docker >/dev/null || { echo "docker not found. Install Docker and start it."; exit 1; }

[[ -f .env ]] || { cp .env.example .env; echo "Created .env from .env.example"; }

echo "Starting PostGIS..."
docker compose up -d db

ready=0
for ((i = 0; i < 60; i++)); do
    if docker compose exec -T db pg_isready -U hydrokz -d hydrokz >/dev/null 2>&1; then
        ready=1
        break
    fi
    sleep 2
done

if [[ "$ready" -ne 1 ]]; then
    echo "PostGIS did not become ready. Check: docker compose logs db"
    exit 1
fi

args=("$@")
if [[ ${#args[@]} -eq 0 ]]; then
    args=(--limit 500)
fi

echo "Running bootstrap (first run downloads ~1 GB)..."
cargo run -p hydrokz-worker -- bootstrap "${args[@]}"

echo
echo "Done. Start the app with: ./scripts/run.sh"
