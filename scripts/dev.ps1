# Inicia a API em modo de desenvolvimento local
$ErrorActionPreference = "Stop"

Write-Host "Iniciando Blog Turismo API (Rust) em http://127.0.0.1:8000 (health: http://127.0.0.1:8000/health)..." -ForegroundColor Cyan
cargo run -- serve --host 127.0.0.1 --port 8000
