# Smoke test for the local HydroKZ stack (M0).
# Usage: powershell -ExecutionPolicy Bypass -File scripts/smoke.ps1

$ErrorActionPreference = "Stop"
$base = if ($env:HYDROKZ_URL) { $env:HYDROKZ_URL } else { "http://127.0.0.1:8080" }

Write-Host "Checking $base/health ..."
$health = Invoke-RestMethod -Uri "$base/health" -TimeoutSec 5
if ($health.db -ne "up") { throw "database is not up: $($health | ConvertTo-Json -Compress)" }
Write-Host "  ok: db=$($health.db), version=$($health.version)"

Write-Host "Checking $base/ ..."
$index = Invoke-WebRequest -Uri "$base/" -UseBasicParsing -TimeoutSec 5
if ($index.StatusCode -ne 200 -or -not $index.Content.Contains("HydroKZ")) { throw "index page is broken" }
Write-Host "  ok: $($index.RawContentLength) bytes"

Write-Host "Checking $base/sse/results ..."
$response = Invoke-WebRequest -Uri "$base/sse/results" -UseBasicParsing -TimeoutSec 5
$contentType = [string]$response.Headers["Content-Type"]
if (-not $contentType.StartsWith("text/event-stream")) { throw "unexpected content type: $contentType" }
if (-not $response.Content.Contains("datastar-patch-elements")) { throw "no datastar events in the stream" }
Write-Host "  ok: datastar SSE stream"

Write-Host "All checks passed."
