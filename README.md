# Blog Turismo API (Rust)

Este repositório mantém a API em Rust, o Worker SSR e a automação do **Blog Turismo**.  
O sistema gera, valida, publica e monetiza guias de viagem em português (`pt-BR`).

---

## 1. Arquitetura e Stack

| Camada | Tecnologia | Função |
| :--- | :--- | :--- |
| **API** | Rust, Axum 0.8, Tokio, SQLx 0.8, Reqwest (rustls) | Gera, valida, armazena e serve posts (`src/`). Empacotada em imagem Distroless (~25-40 MB). Hospedada no Render Free. |
| **Banco de dados** | PostgreSQL 17 (Supabase) em produção · SQLite local | Armazena posts, redirecionamentos, fila de temas e configurações (`app_settings`). |
| **Frontend SSR** | Cloudflare Worker em JavaScript vanilla (`worker/`) | Renderiza HTML indexável, SEO, JSON-LD, feeds, busca e afiliados. |
| **Automação** | GitHub Actions ([atualizar-blog.yml](.github/workflows/atualizar-blog.yml)) | Executa geração Multi-IA, auditoria, publicação e deploy nas janelas diárias. |

---

## 2. Estrutura do Repositório

| Caminho | Conteúdo |
| :--- | :--- |
| `src/main.rs`, `src/lib.rs`, `src/cli.rs` | Entrada binária e CLI unificada (`clap`) para servidor, manutenção e indexação Google. |
| `src/config.rs`, `src/timeutil.rs`, `src/error.rs`, `src/auth.rs` | Config via `.env`, timestamps UTC naive, erros FastAPI-compatíveis (`{"detail": ...}`) e auth `ADMIN_KEY` em tempo constante (`SHA-256` + `subtle::ConstantTimeEq`). |
| `src/db.rs`, `src/models.rs`, `src/schemas.rs`, `src/crud.rs` | Pool dual SQLite/PostgreSQL (`DbPool`), migração idempotente com RLS no Postgres, consultas `LEFT JOIN` sem N+1 e `PATCH` com semântica `Option<Option<T>>`. |
| `src/routes/` | Endpoints `/`, `/health`, `/health/ready`, `/health/blog`, `/categories`, `/posts/*` e `/generate/*`. |
| `src/services/` | Multi-IA (`ai.py` -> `ai.rs`), imagens Wikimedia (`images.rs`), pesquisa concorrente (`research.rs`), tendências RSS + Suggest (`trends.rs`), validador/autocorretor (`validator.rs`), canibalização híbrida (`cannibalization.rs`), destinos (`destinations.rs`), memória (`memory.rs`), slug (`slug.rs`) e Google Indexing (`google_indexing.rs`). |
| `worker/worker.js` | Servidor SSR na borda Cloudflare, SEO técnico, LGPD e afiliados. |
| `worker/affiliates.js` | Registro de programas Travelpayouts, feature flags, `Sub ID` e blocos contextuais. |
| `worker/test-worker.mjs` | Suíte de testes automatizados do Worker sem dependências externas. |
| `tests/` | Suíte de testes de integração Rust com SQLite em memória e servidores mock HTTP locais. |
| `.env.example` | Lista de variáveis de ambiente (sem valores secretos). |

---

## 3. Execução Local

### Linux / macOS
```bash
cp .env.example .env
cargo run -- seed
cargo run -- serve --host 127.0.0.1 --port 8000
```

### Windows (PowerShell)
```powershell
.\scripts\setup.ps1
.\scripts\dev.ps1
```

---

## 4. Testes Automatizados

Execute as duas suítes antes de enviar alterações:

```bash
# Clippy e testes da API (Rust)
cargo clippy --all-targets -- -D warnings
cargo test --all-targets

# Sintaxe e testes do Cloudflare Worker (Node.js)
node --check worker/affiliates.js && node --check worker/worker.js
node worker/test-worker.mjs
```

---

## 5. CLI Unificada (`cargo run -- <comando>`)

| Comando | Ação |
| :--- | :--- |
| `serve [--host 0.0.0.0] [--port 8000]` | Inicia o servidor HTTP Axum (padrão quando nenhum subcomando é passado). |
| `healthcheck [--port 8000]` | Testa `http://127.0.0.1:$PORT/health` (usado pelo `HEALTHCHECK` do container Distroless). |
| `test-connections` | Testa conexão com banco, Wikimedia Commons, IA e pesquisa. |
| `seed` | Cria tabelas, aplica migrações e cria as 5 categorias padrão. |
| `seed-topics` | Semeia a fila global de destinos sem duplicar. |
| `stats` | Mostra contagem de posts publicados, agendados e rascunhos. |
| `publish-due` | Publica posts agendados com data vencida. |
| `relink` | Recalcula artigos relacionados. |
| `cleanup --days 30` | Remove rascunhos antigos e redirecionamentos órfãos. |
| `generate "Tema" [--category Nome]` | Gera um novo rascunho com pesquisa e revisão Multi-IA. |
| `daily --count 1` | Gera o lote diário de posts. |
| `hourly [--publish]` | Gera e publica 1 post global único da fila de destinos. |
| `refresh-all-images` | Atualiza fotos e atribuições de todos os posts publicados. |
| `self-audit [--fix] [--check-media]` | Audita posts publicados/agendados e corrige problemas determinísticos com trava de segurança. |
| `index-google [--credentials path] [--url url] [--limit 195]` | Envia URLs do sitemap para a Google Cloud Indexing API via JWT RS256 nativo. |

---

## 6. Monetização e Privacidade (LGPD)

### Afiliados (Travelpayouts e Amazon)
- **Travelpayouts:** apenas os 25 programas liberados têm `enabled: true` em `worker/affiliates.js`. Os 29 programas não liberados ou bloqueados ficam com `enabled: false`.
- **Hospedagem:** o bloco comercial de hospedagem fica desativado (`HOTEL_BOOKING_ENABLED = false`).
- **Regra de cobertura:** botões comerciais aparecem apenas quando o programa consta em `travel_meta.verified_programs` e possui link configurado no ambiente. Sem cobertura confirmada, o bloco fica oculto.
- **Rastreamento e atributos:** todo link comercial usa `rel="sponsored nofollow noopener"` e `sub_id` no padrão `<slug>_<posicao>_<programa>`.
- **Amazon:** links usam a tag configurada com divulgação explícita (*"Como associado da Amazon, ganho com compras qualificadas"*).

### Consentimento LGPD e Analytics
- O banner `#lgpd-consent` aguarda `DOMContentLoaded` antes de abrir e salva a escolha em `localStorage["tp-consent"]`.
- **Antes do aceite ou após recusa:** nenhum script de GA4 (`googletagmanager.com`) ou Travelpayouts Drive (`emrld.ltd`) é carregado, e o evento `affiliate_click` fica bloqueado.
- **Reabertura de escolha:** o usuário pode alterar a preferência a qualquer momento pelo botão **Gerenciar cookies** no rodapé ou em `/privacidade`.
- **Content Security Policy (CSP):** o Worker calcula hashes `SHA-256` em tempo de execução para scripts inline e libera apenas os domínios necessários do provedor ativo.

---

## 7. Automação Diária (GitHub Actions)

O workflow [atualizar-blog.yml](.github/workflows/atualizar-blog.yml) usa bloqueio `concurrency: blog-ops` e roda em horário de Brasília (BRT):

| Horário (BRT / UTC) | Modo | Tarefas executadas |
| :--- | :--- | :--- |
| **00h, 06h, 12h, 18h** (`0 3,9,15,21 * * *`) | `hourly` | Acorda API, gera 1 post global único da fila e publica agendados. |
| **06h** (`5 9 * * *`) | `audit` | Executa `self-audit --fix` e `relink` em lote seguro. |
| **12h** (`5 15 * * *`) | `media` | Publica agendados e executa checagem HTTP de mídia e links. |
| **18h** (`5 21 * * *`) | `diagnostic` | Gera resumo no `$GITHUB_STEP_SUMMARY` e salva backup JSON como artefato. |
| **00h** (`10 3 * * *`) | `full` | IndexNow, Google Indexing, testa e publica o Worker. |

### Execução manual via `gh`
```bash
gh workflow run atualizar-blog.yml -f content=false -f mode=worker_only
gh workflow run atualizar-blog.yml -f content=true -f mode=full
```

---

## 8. Segurança (Repositório Público)

- Nunca armazene chaves, tokens, senhas ou strings de conexão em código, README ou histórico Git.
- Em `ENVIRONMENT=production`, rotas de escrita exigem `ADMIN_KEY` válido comparado com `SHA-256` + `subtle::ConstantTimeEq` (fail-closed).
- Todo conteúdo gerado por IA passa por escape de HTML e sanitização antes da entrega no navegador.
- Gerenciamento e publicação ocorrem exclusivamente via GitHub Actions / CLI autenticados com `ADMIN_KEY` (`Authorization: Bearer`).

---

## Licença

MIT
