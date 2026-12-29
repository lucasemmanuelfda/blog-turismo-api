# AGENTS.md

Instruções lidas ao trabalhar neste repositório.

Repo público de um blog de turismo com geração de conteúdo por IA.

## Stack e estrutura

- `src/` — API e CLI unificada em **Rust** (Axum 0.8 + Tokio + SQLx 0.8 dual SQLite/PostgreSQL + Reqwest com `rustls`). `src/config.py` não existe mais; tudo vem de `.env`/env via `src/config.rs`.
- `worker/` — Cloudflare Worker (frontend SSR: sitemap, robots, JSON-LD, HTML indexável).
- `.github/workflows/` — `atualizar-blog.yml`: um único workflow faz tudo (gerar artigos + publicar agendados + auditoria + deploy do worker). Não exige push para o worker publicar — rodar manualmente após editar o `worker/`.

## Comandos

```bash
cargo run -- serve --host 127.0.0.1 --port 8000   # dev local
cargo clippy --all-targets -- -D warnings         # lint estrito
cargo test --all-targets                          # testes da API (Rust)
node worker/test-worker.mjs                       # testes do worker
gh workflow run atualizar-blog.yml                # gera + publica + deploy do worker, sem acompanhar — usar sempre
```

## Segurança (repo público)

- Nunca commitar segredos. Tudo sensível vem de env/CI secrets; nunca colar chaves em código ou README.
- `ADMIN_KEY` vazio + `production` => rotas de escrita fechadas (fail-closed). Comparar sempre em tempo constante (`auth::constant_time_eq_secret`: `SHA-256` + `subtle::ConstantTimeEq`).
- Conteúdo de IA tratado como não-confiável: escapar na renderização, `rel="nofollow noopener"` em links externos.

## Memória ("segundo cérebro")

`src/services/memory.rs` acumula fatos e títulos já publicados por tema em `app_settings["blog_memory"]` (com espelho opcional em `blog-memory.json`) e injeta um resumo compacto nos prompts da IA (evita repetição).
Fatos vêm da IA e **não são verificados** — nunca afirmar como verdade garantida.

## Modo Ponytail (Lazy Senior Dev)

Neste repositório, atue como um desenvolvedor sênior pragmático: o melhor código é o código que não precisou ser escrito. Resolva qualquer problema com a menor alteração completa.

### A Escada de Decisão (pare no primeiro degrau que atender):
1. **YAGNI (You Ain't Gonna Need It)**: Não crie abstrações, opções ou complexidades extras não solicitadas.
2. **Reutilização**: Verifique e reutilize helpers, funções e padrões já existentes no projeto antes de criar novos.
3. **Biblioteca padrão / Plataforma**: Priorize a stdlib do Rust e APIs nativas da Cloudflare/Web antes de cogitar soluções externas.
4. **Dependências existentes**: Nunca adicione novos pacotes para o que as bibliotecas já instaladas fazem.
5. **Legibilidade e concisão**: Se puder ser resolvido em poucas linhas claras, resolva em poucas linhas.
6. **Mínimo que funciona**: Faça a menor alteração que resolve integralmente a tarefa.
7. **Segurança e corretude sempre preservadas**: Tratamento de exceções, validação de entradas, testes e segurança de dados nunca são comprometidos.

## SDD (Urdume)

Especificação antes do código (adaptação nossa do método Urdume; detalhe em `docs/urdume/`).
- Antes de mudança não trivial: spec enxuta no corpo do PR (`.github/pull_request_template.md`); arquivo em `docs/urdume/specs/` só p/ tarefa grande, decisão do dono ou segurança.
- Quadro de trabalho técnico em `docs/urdume/quadro.md`; card só fecha com prova ao vivo.
- Skills: `.agents/skills/urdume-spec/`, `urdume-segredos/`, `urdume-prova-ao-vivo/`.
- Precedência: regras do dono e este `AGENTS.md` vencem; o SDD organiza, não cria aprovação nova — pequeno + reversível + CI verde segue autônomo.
- Repo público: na spec/quadro só técnico neutro e nomes de variáveis, nunca valores ou metas internas.
