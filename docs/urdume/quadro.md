# Quadro de trabalho

Kanban simples do repo: **A fazer → Fazendo → Feito**. Só conteúdo
técnico neutro (repo público). Card só fecha com prova ao vivo
(painel ok, home/sitemap 200, CI verde). Fluxo completo em
[README.md](README.md).

## A fazer

- [ ] Lotes de imagens antigas erradas nos posts: trocar por imagem
  correta com crédito, licença e texto alternativo em pt-BR.
- [ ] Preencher `structured_meta` a partir do conteúdo já publicado.
- [ ] Avaliar os PRs do Dependabot #15, #16, #50 e #51, um por vez
  (#16, sqlx, fecha a CVE-2023-49092 do `rsa`).

## Bloqueado 🔒

Itens aguardando token ou decisão do dono (detalhe fora do repo):

- [ ] Domínio próprio do site.
- [ ] Consentimento de cookies × scripts de afiliados.
- [ ] Rate limiting na API.
- [ ] Proteger a branch `main`.
- [ ] Backup/PITR do banco.

## Não fazer

- Ativar programa de afiliado de hotel enquanto estiver bloqueado na
  rede de afiliados.
- Inventar link, preço, avaliação ou qualquer dado não verificado.

## Feito

- [x] SSL obrigatório no banco (02/01/2027): logs sem erro 500/502/503
  desde 29/12/2026 após a troca de porta da `DATABASE_URL`; SSL
  enforcement ligado no Supabase via CLI e conferido (`SSL is being
  enforced`), painel ok e home/sitemap 200 depois. No código, host
  remoto sempre conecta com `PgSslMode::Require` (só localhost mantém
  o modo da URL), com teste unitário.

- [x] Alertas CodeQL restantes corrigidos no código (01/01/2027):
  #21 — endpoint de imagem IA exige HTTPS (HTTP só em loopback, para
  testes locais), o token nunca sai em claro; #20 — auditoria sem
  pré-alocar pelo tamanho vindo do banco. Teste unitário cobre o endpoint.

- [x] Geração nova nasce com os programas de afiliado padrão verificados
  (Aviasales com aeroporto-âncora, Airalo internacional; curadoria por
  post intacta) e IATA vindo do catálogo atual, não da linha antiga da
  fila. Self-audit diário ativa quem já publicou sem programa e corrige
  o IATA pelo destino do slug. Antes: 22/111 publicados sem programa.

- [x] Prevenção de reincidência de temas repetidos na geração: trava
  central em todas as rotas (HTTP e CLI) comparando tema e título gerado
  com posts publicados/agendados/rascunho e com a fila de temas; repetido
  é pulado (`skipped`, motivo no log/painel) e o próximo tema é tentado.
  Teste cobre o par de praias do Nordeste publicado em 30/12/2026.

- [x] Posts de temas repetidos arquivados com redirect 301 (spec
  [0002](specs/0002-posts-redundantes.md), PRs #45/#46): 114 redundantes
  + 1 placeholder despublicados, publicados 214 → 99, 114/114 redirects
  301 conferidos ao vivo, sitemap com 99 posts e nenhum slug removido,
  painel ok. Reversível (backup + mapa fora do repo).

- [x] #43 — escapa valores em script inline e unescape em uma passada
  (alertas CodeQL 16–19).
- [x] #42 — script de tracking da Impact instalado no head.
- [x] #41 — cache v16 refletindo a ativação de afiliados.
- [x] #40 — códigos IATA de 35 destinos corrigidos; whitelist do worker
  ampliada.
- [x] #39 — "Leia também" ranqueado por tag + retry em erro 500.
- [x] Adoção do SDD (método Urdume adaptado): esta pasta, template de
  PR e skills `urdume-*` — spec em
  [specs/0001-adocao-urdume.md](specs/0001-adocao-urdume.md).
