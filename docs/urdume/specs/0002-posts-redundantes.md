# Spec 0002 — Posts redundantes: arquivar com redirect 301 + proteções

## Problema

Canibalização de temas: destinos/ângulos repetidos geram vários posts
competindo pela mesma busca. Evidência (29/12/2026, API pública + banco):
214 posts publicados; 19 clusters redundantes envolvendo 158 posts
(ex.: 29 posts de trilhas na Chapada dos Veadeiros, 26 de vinícolas na
Serra Gaúcha, 17 de Lençóis Maranhenses), com 117 excedentes no cenário
conservador (mantendo todos os ângulos distintos). Há ainda 1 placeholder
publicado (`sem-titulo`, já respondendo 410 e fora do sitemap).

Riscos do mecanismo atual ao arquivar um post publicado como `draft`:

1. `cleanup_stale_drafts` apaga draft antigo sem distinguir quem já foi
   publicado — um post arquivado seria apagado de vez.
2. Relacionados ("Leia também") aceitam candidato não publicado no
   backfill/`find_best_related_id` e o JOIN do relacionado não filtra
   status — post arquivado poderia ser linkado.
3. Se o slug antigo continuar em `posts` (mesmo draft), o redirect de
   `post_redirects` nunca é consultado e a URL antiga vira 404.
4. Cache KV do Worker (6h, SWR) manteria páginas/listagens antigas.

## Decisão do dono

Remover os posts redundantes do site (29/12/2026), de forma reversível:
arquivar (não apagar), com redirect 301 do slug removido para o post
canônico do mesmo ângulo. Posts indexados/divulgados/agendados são
protegidos e nunca removidos — por isso alguns clusters mantêm mais
posts que o mínimo de ângulos (ex.: Maragogi e Arraial do Cabo ficam
inteiros; Ubatuba mantém 2).

## Escopo

- Mapa de remoção revisado antes de qualquer escrita: por cluster,
  keeper(s) por ângulo distinto (critérios: programa de afiliado
  verificado, tamanho do conteúdo, `structured_meta`, capa válida,
  slug sem sufixo `-2`, título buscável) e destino 301 de cada removido
  (keeper do ângulo mais próximo). Resultado: 114 removidos dos
  clusters + `sem-titulo` despublicado sem redirect (410 mantido);
  publicados 214 → 99.
- Backup completo dos posts antes da escrita, com contagem e checksum
  conferidos (fora do repo).
- Este PR (código/docs, antes da escrita no banco):
  1. `cleanup_stale_drafts` exclui `published_at IS NOT NULL`.
  2. Relacionados só publicados: candidatos do backfill e do
     `find_best_related_id` filtram `status = 'published'`; JOIN do
     relacionado ganha `AND rp.status = 'published'`.
  3. `CACHE_VERSION` do Worker v18 → v19 (cache novo nasce limpo).
  4. Teste de integração cobrindo 1 e 2.
  5. Esta spec + card do quadro movido de "Bloqueado".
- Banco (depois do merge + deploy do Worker): transação única com
  travas e conferência de rowcounts — dry-run com rollback, canário de
  1 post com verificação 301 ao vivo, depois o lote. Por removido, na
  mesma transação: `status = 'draft'`, slug renomeado para
  `<slug>--removido-<id>` e insert em `post_redirects`
  (`old_slug` → keeper). `related_post_id` de terceiros reapontado para
  o keeper; se o keeper apontava para um removido, vira `NULL`.

## Fora de escopo

- Apagar posts (arquivar é reversível; apagar não).
- Mudar URLs dos keepers, domínio ou automação de publicação.
- Reescrever/fundir conteúdo dos keepers.
- Prevenção de reincidência na geração (detector pós-geração, memória
  do prompt, motivo em auto-`skipped` da fila): cards próprios no
  quadro, PRs separados.
- Ativar programa de afiliado bloqueado ou inventar link/preço/dado.

## Critérios de aceite (verificáveis)

- [x] Backup prévio com contagem/checksum e caminho de restauração.
- [x] Nenhum post protegido removido; nenhum keeper removido; destinos
      dos redirects publicados; sem `old_slug` duplicado.
- [x] Todo slug removido responde 301 para o keeper; keeper responde 200.
- [x] Publicados: 214 − 115 = 99 no painel `/health/blog`.
- [x] Sitemap 200 sem os slugs removidos; home 200; busca/listagem sem
      removidos; links internos amostrados sem apontar para slug
      removido (ou só via redirect).
- [x] CI verde, incluindo o teste novo de cleanup/relacionados.
- [x] Nenhum segredo/valor/meta interna em spec, PR ou log.

## Prova ao vivo

Após merge + deploy + transação: painel `/health/blog` ok com 99
publicados; amostra de ≥10 redirects de clusters diferentes com
`curl -I` mostrando 301 para o canônico e canônico 200; sitemap 200
sem slugs removidos; home 200. Sem prova, o card não fecha.

## Risco / reversão

- Remover post indexado sem redirect perde tráfego: mitigado com 301 +
  backup + lista de protegidos. Reversão de um post: restaurar
  `status`/`slug` do backup e apagar o redirect correspondente.
- Slug antigo mantido em `posts` quebraria o redirect (404): renomear
  na mesma transação do insert do redirect.
- Cleanup/relink apagando ou relinkando arquivados: proteções deste PR;
  não rodar cleanup/relink durante a operação.
- Reversão do código: revert do PR.

## Frentes de trabalho

| Frente | Responsável | Critério de aceite da frente |
|---|---|---|
| 1. Inventário/clusters e canônicos | subagente + coordenador | Mapa cluster→keeper→removidos com evidência |
| 2. Backup e plano de reversão | subagente | Backup com contagem/checksum conferidos |
| 3. Execução da remoção + redirects | subagente | 301 nos removidos, contagens batendo |
| 4. SEO/links internos/sitemap/cache | subagente | Sitemap limpo, sem link para slug removido |
| 5. Fila de temas + prevenção + spec | subagente | Números da fila, menor ajuste proposto |

## Ordem e dependências

Inventário e backup antes de qualquer escrita; decisão do dono antes
da execução; PR de proteções + deploy do Worker antes da transação no
banco (cache novo já nasce limpo); canário antes do lote.

## Segredos

Nenhum. Só nomes de variáveis quando citados (ex.: `DATABASE_URL`),
nunca valores.

## Resultado (29/12/2026)

Executado: PR #45 (proteções + cache v19) e PR #46 (painel não alarma
com draft arquivado), CI verde nos dois; dry-run com rollback, canário
de 1 post (301 conferido) e lote em transação única com travas.
Publicados 214 → 99 (114 redundantes arquivados com 301 + `sem-titulo`
despublicado, 410 mantido); 114/114 redirects 301 para o keeper
conferidos ao vivo; sitemap 200 com 99 `/post/` (antes 213) e nenhum
slug removido; home 200; busca/listagem sem removidos; painel
`/health/blog` ok com 99 publicados. Maragogi e Arraial do Cabo
ficaram inteiros (posts protegidos); Ubatuba manteve 2.
