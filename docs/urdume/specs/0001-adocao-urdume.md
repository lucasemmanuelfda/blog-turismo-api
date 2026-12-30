# Spec 0001 — Adoção do SDD (método Urdume adaptado)

## Problema

O trabalho no repo (melhoria diária, auditorias, correções) não tinha um
lugar único para registrar problema, escopo e critério de aceite antes
do código, nem um quadro visível do que falta. Evidência: decisões e
pendências viviam espalhadas em PRs e conversas; não existia `docs/`,
template de PR nem quadro no repo (verificado em 29/12/2026).

O pacote oficial do Urdume não estava público/auditável nessa data
(repositório e zip v6.1.0 retornando 404, sem checksum/licença), então
a adoção é só do método público — especificação antes do código — com
arquivos markdown escritos por nós. Nada foi baixado ou executado.

## Escopo

- `docs/urdume/README.md` — fluxo SDD neste repo, precedência e regras
  anti-burocracia.
- `docs/urdume/modelo-spec.md` — template enxuto + variante longa.
- `docs/urdume/quadro.md` — Kanban técnico neutro.
- `docs/urdume/specs/0001-adocao-urdume.md` — esta spec.
- `.github/pull_request_template.md` — spec embutida no PR.
- Skills `.agents/skills/urdume-spec/`, `urdume-segredos/` e
  `urdume-prova-ao-vivo/`.
- Seção curta "SDD (Urdume)" no `AGENTS.md`, sem tocar no Modo Ponytail.
- Linha `docs/` no `.dockerignore` (documentação fora da imagem).

## Fora de escopo

- Baixar, copiar ou executar qualquer parte do pacote oficial do Urdume.
- Mudar framework, URLs, automação ou apagar qualquer post.
- Qualquer código (Rust/worker) — só markdown + 1 linha de `.dockerignore`.
- Metas internas, estratégia ou valores: repo público, só técnico neutro.

## Critérios de aceite (verificáveis)

- [ ] PR contém apenas arquivos `.md` + a linha `docs/` no `.dockerignore`.
- [ ] CI todo verde e merge feito (mudança pequena e reversível).
- [ ] `AGENTS.md` mantém o Modo Ponytail intacto e ganha a seção SDD.
- [ ] Nenhum segredo, valor ou meta interna em nenhum arquivo novo.

## Prova ao vivo

Após o merge: home 200, sitemap 200 e painel
`https://blog-turismo-api.onrender.com/health/blog` ok — a mudança é só
documentação, então o site tem que seguir exatamente como estava.

## Risco / reversão

Risco mínimo: nenhum código muda. Reversão = revert do PR.

## Segredos

Nenhum. Só nomes de variáveis são citados nos documentos
(ex.: `DATABASE_URL`), nunca valores.
