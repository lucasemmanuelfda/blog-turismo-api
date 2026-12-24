# Executa a suite completa de testes (API Rust + Clippy + Cloudflare Worker)
$ErrorActionPreference = "Stop"

Write-Host "=== EXECUTANDO CLIPPY (RUST) ===" -ForegroundColor Cyan
cargo clippy --all-targets -- -D warnings

Write-Host "`n=== EXECUTANDO TESTES DA API (RUST) ===" -ForegroundColor Cyan
cargo test --all-targets

Write-Host "`n=== EXECUTANDO TESTES DO WORKER (NODE.JS) ===" -ForegroundColor Cyan
node --check worker/affiliates.js
node --check worker/worker.js
node worker/test-worker.mjs

Write-Host "`n[OK] Todos os testes passaram com sucesso!" -ForegroundColor Green
