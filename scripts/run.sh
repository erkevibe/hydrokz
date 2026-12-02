#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

command -v cargo >/dev/null || { echo "cargo not found. Install Rust: https://rustup.rs"; exit 1; }
command -v docker >/dev/null || { echo "docker not found. Install Docker and start it."; exit 1; }

docker compose up -d db
echo "PostGIS is starting. Web will apply migrations automatically."
cargo run -p hydrokz-web
