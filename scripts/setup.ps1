# Script de configuração inicial do ambiente Blog Turismo (Rust)
$ErrorActionPreference = "Stop"

Write-Host "=== CONFIGURACAO DO BLOG TURISMO (RUST) ===" -ForegroundColor Cyan

# 1. Verifica Cargo / Rust
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "cargo nao encontrado no PATH. Instale via https://rustup.rs/ (target stable-x86_64-pc-windows-gnu)."
}

# 2. Cria arquivo .env se nao existir
if (-not (Test-Path ".env")) {
    Write-Host "Criando .env a partir de .env.example..."
    Copy-Item ".env.example" ".env"
}

# 3. Compila dependencias e inicializa o banco com sementes
Write-Host "Compilando e inicializando banco e categorias padrao..."
cargo run -- seed

Write-Host "`n[OK] Setup concluido com sucesso! Para iniciar o servidor, execute: .\scripts\dev.ps1" -ForegroundColor Green
