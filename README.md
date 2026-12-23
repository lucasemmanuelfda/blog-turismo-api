# Blog Turismo API

Este repositório mantém a API, o Worker SSR e a automação do **Blog Turismo**.  
O sistema gera, valida, publica e monetiza guias de viagem em português (`pt-BR`).

---

## 1. Arquitetura e Stack

| Camada | Tecnologia | Função |
| :--- | :--- | :--- |
| **API** | Python 3.12+, FastAPI, SQLAlchemy 2, Pydantic v2 | Gera, valida, armazena e serve posts (`app/`). Hospedada no Render Free. |
| **Banco de dados** | PostgreSQL 17 (Supabase) em produção · SQLite local | Armazena posts, redirecionamentos, assinantes e configurações. |
| **Frontend SSR** | Cloudflare Worker em JavaScript vanilla (`worker/`) | Renderiza HTML indexável, SEO, JSON-LD, feeds, busca, painel e afiliados. |
| **Automação** | GitHub Actions ([atualizar-blog.yml](.github/workflows/atualizar-blog.yml)) | Executa geração Multi-IA, auditoria, publicação e deploy em 4 janelas diárias. |

---

## 2. Estrutura do Repositório

| Caminho | Conteúdo |
| :--- | :--- |
| `app/main.py` | Entrada da API FastAPI e inicialização de rotas e migrações. |
| `app/models.py`, `app/database.py`, `app/schemas.py`, `app/crud.py` | Modelos ORM (`Post`, `Category`, `NewsletterSubscriber`), migração idempotente, schemas e consultas sem N+1. |
| `app/routers/` | Endpoints de posts, geração, autenticação, newsletter LGPD e saúde (`/health/ready`). |
| `app/services/` | Multi-IA (`ai.py`), imagens Wikimedia (`images.py`), pesquisa (`research.py`), validador/autocorretor (`validator.py`), piloto (`pilot.py`) e memória (`memory.py`). |
| `app/cli.py` | CLI administrativa para manutenção, auditoria e piloto. |
| `worker/worker.js` | Servidor SSR na borda Cloudflare, SEO técnico, LGPD e painel admin. |
| `worker/affiliates.js` | Registro de programas Travelpayouts, feature flags, `Sub ID` e blocos contextuais. |
| `worker/test-worker.mjs` | Suíte de testes automatizados do Worker sem dependências externas. |
| `tests/` | Suíte `pytest` da API, validador, Fases 3 e 4. |
| `.env.example` | Lista de variáveis de ambiente (sem valores secretos). |

---

## 3. Execução Local

### Linux / macOS
```bash
python3 -m venv .venv
source .venv/bin/activate
pip install -r requirements.txt
cp .env.example .env
python -m app.cli seed
python -m uvicorn app.main:app --reload
```

### Windows (PowerShell)
```powershell
.\scripts\setup.ps1
.\scripts\dev.ps1
```

A documentação interativa OpenAPI abre em `http://127.0.0.1:8000/docs`.

---

## 4. Testes Automatizados

Execute as duas suítes antes de enviar alterações:

```bash
# Testes da API (Python)
PYTHONPATH=. .venv/bin/pytest tests -v

# Sintaxe e testes do Cloudflare Worker (Node.js)
node --check worker/affiliates.js && node --check worker/worker.js
node worker/test-worker.mjs
```

---

## 5. CLI Unificada (`python -m app.cli`)

| Comando | Ação |
| :--- | :--- |
| `test-connections` | Testa conexão com banco, Wikimedia Commons, IA e pesquisa. |
| `seed` | Cria tabelas, aplica migrações, cria senha inicial e categorias padrão. |
| `stats` | Mostra contagem de posts publicados, agendados e rascunhos. |
| `publish-due` | Publica posts agendados com data vencida. |
| `relink` | Recalcula artigos relacionados em consulta única. |
| `cleanup --days 30` | Remove rascunhos antigos e redirecionamentos órfãos. |
| `generate "Tema"` | Gera um novo rascunho com pesquisa e revisão Multi-IA. |
| `daily --count 1` | Gera o lote diário de posts. |
| `self-audit [--fix] [--check-media]` | Audita posts publicados e corrige problemas determinísticos com trava de segurança. |
| `apply-pilot [--dry-run] [--backup arquivo.json] [--supabase-remote REF]` | Aplica metadados verificados do piloto de forma idempotente com backup prévio. |
| `serve` | Inicia o servidor FastAPI local. |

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

O workflow [atualizar-blog.yml](.github/workflows/atualizar-blog.yml) usa bloqueio `concurrency: blog-ops` e roda 4 janelas em horário de Brasília (BRT):

| Horário (BRT / UTC) | Modo | Tarefas executadas |
| :--- | :--- | :--- |
| **00h** (`0 3 * * *`) | `full` | Acorda API, gera posts sequenciais, publica agendados, notifica IndexNow e Google Indexing, testa e publica o Worker. |
| **06h** (`0 9 * * *`) | `audit` | Executa `self-audit --fix` e `relink` em lote seguro. |
| **12h** (`0 15 * * *`) | `media` | Publica agendados e executa checagem HTTP de mídia e links. |
| **18h** (`0 21 * * *`) | `diagnostic` | Gera resumo no `$GITHUB_STEP_SUMMARY` e salva backup JSON como artefato. |

### Execução manual via `gh`
```bash
# Publica apenas o Cloudflare Worker (sem gerar posts)
gh workflow run atualizar-blog.yml -f content=false -f mode=worker_only

# Executa geração, publicação e deploy completos
gh workflow run atualizar-blog.yml -f content=true -f mode=full
```

---

## 8. CLIs de Nuvem Integradas

```bash
gh workflow list
npx wrangler secret list
render services
supabase projects list
```

---

## 9. Segurança (Repositório Público)

- Nunca armazene chaves, tokens, senhas ou strings de conexão em código, README ou histórico Git.
- Em `ENVIRONMENT=production`, rotas de escrita exigem `ADMIN_KEY` válido comparado com `secrets.compare_digest` (fail-closed).
- Todo conteúdo gerado por IA passa por escape de HTML e sanitização antes da entrega no navegador.
- Gerenciamento e publicação ocorrem exclusivamente via GitHub Actions / CLI autenticados com `ADMIN_KEY` (`Authorization: Bearer`).

---

## Licença

MIT
