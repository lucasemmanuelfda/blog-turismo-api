# Cloudflare Worker — Frontend SSR do Blog Turismo

Este Worker renderiza todo o HTML público, metadados SEO, feeds e painel administrativo direto na borda da Cloudflare.  
O layout usa CSS próprio inline, sem frameworks externos de CDN.

---

## 1. Rotas Atendidas

| Rota | Função | Indexação |
| :--- | :--- | :--- |
| `/` e `/page/<n>/` | Página inicial com destaque hero, cards paginados e JSON-LD `WebSite` + `Blog`. | `index, follow` |
| `/post/<slug>/` | Artigo completo com sumário, **Resumo rápido**, blocos contextuais de afiliados, kit Amazon e newsletter. | `index, follow` |
| `/buscar?q=...` | Busca textual na API com evento `site_search`. | `noindex, follow` |
| `/categorias` e `/categoria/<slug>/` | Listagem por categoria. | `index` com conteúdo / `noindex` se vazia |
| `/tag/<tag>/` | Listagem filtrada na API por tag e `compact=true`. | `index` com conteúdo / `noindex` se vazia |
| `/destino/<slug>/` | Hub auxiliar de destino com canonical para `/tag/<slug>/`. | `noindex, follow` |
| `/sobre`, `/transparencia`, `/privacidade` | Páginas institucionais e divulgação de afiliados. | `index, follow` |
| `/sitemap.xml`, `/robots.txt`, `/feed.xml`, `/rss.xml`, `/llms.txt` | Descoberta e indexação para buscadores e leitores. | XML / Markdown / Texto |
| `/painel-interno-9f3k7q2x` | Painel administrativo SSR protegido por token HttpOnly. | `noindex, nofollow` |

Rotas óbvias (`/admin`, `/painel`, `/dashboard`) retornam `404`.

---

## 2. SEO Técnico e Performance

- **Listagens compactas:** `/`, `/sitemap.xml`, `/llms.txt`, `/feed.xml`, `/rss.xml`, `/tag/<tag>/` e painel admin consultam `GET /posts?compact=true` sem carregar `content`.
- **Um único `<h1>` por página:** títulos `#` do Markdown são convertidos em `<h2>`.
- **JSON-LD estruturado:** `BlogPosting` com `author` `Organization` (`Blog Turismo`), `BreadcrumbList` e `FAQPage` somente quando existem perguntas reais no artigo.
- **Imagens e anti-CLS:** atributos `width`, `height`, `decoding="async"`, `srcset` para Wikimedia Commons e `loading="lazy"` fora do hero.
- **Google Search Console:** defina `GOOGLE_SITE_VERIFICATION` no ambiente (ou ajuste a constante de fallback em `worker/worker.js`) e opcionalmente `GOOGLE_VERIFICATION_FILE`.
- **Cache opcional em KV (`BLOG_CACHE`):** em domínios `*.workers.dev`, `caches.default` não armazena respostas. Ao vincular um namespace KV com nome `BLOG_CACHE`, o Worker ativa cache primário (1h) e fallback `KV-STALE` (7 dias).

---

## 3. Monetização e Consentimento (LGPD)

- **Registro central:** `worker/affiliates.js` separa os 25 programas ativos (`enabled: true`) dos 29 bloqueados (`enabled: false`) e mantém `HOTEL_BOOKING_ENABLED = false`.
- **`Sub ID` e atributos:** `buildAffiliateUrl` preserva links curtos `tpx.lv`, adiciona `sub_id=<slug>_<posicao>_<programa>` sem duplicar e marca todos os links com `rel="sponsored nofollow noopener"`.
- **Banner LGPD (`#lgpd-consent`):** aguarda `DOMContentLoaded`, lê `localStorage["tp-consent"]` e exibe o aviso para estados indefinidos ou inválidos.
- **Controle após decisão:** o botão **Gerenciar cookies** (`data-open-consent="1"`) aparece no rodapé e em `/privacidade` para reabrir o banner e trocar entre aceitar e recusar.
- **Bloqueio estrito antes do aceite:** GA4 (`googletagmanager.com`), Drive (`emrld.ltd`) e evento `affiliate_click` só executam quando `tp-consent === "granted"`.
- **CSP dinâmico:** gera hashes `SHA-256` dos scripts inline em execução e libera domínios regionais do GA4 (`https://*.google-analytics.com` e `https://*.analytics.google.com`) quando `GA4_MEASUREMENT_ID` está ativo.

---

## 4. Testes e Deploy

### Testes locais (Node >= 22)
```bash
node --check worker/affiliates.js && node --check worker/worker.js
node worker/test-worker.mjs
```

### Deploy via GitHub Actions (recomendado)
O workflow `.github/workflows/atualizar-blog.yml` testa o Worker e publica com os secrets configurados:
```bash
gh workflow run atualizar-blog.yml -f content=false -f mode=worker_only
```

### Deploy manual via Wrangler
```bash
npx wrangler deploy
```

---

## 5. Nomes dos Secrets / Variáveis do Worker

Configure apenas via Cloudflare Dashboard, Wrangler ou GitHub Secrets (nunca em código):

- `TRAVELPAYOUTS_MARKER` e `TRAVELPAYOUTS_DRIVE_SRC`
- `TP_LINK_<PROGRAMA>` (ex.: `TP_LINK_AVIASALES`, `TP_LINK_KLOOK`, `TP_LINK_AIRALO`, `TP_LINK_YESIM`, `TP_LINK_COMPENSAIR`)
- `GA4_MEASUREMENT_ID` (ou `ANALYTICS_PROVIDER` + `PLAUSIBLE_DOMAIN` / `CF_BEACON_TOKEN`)
- `INDEXNOW_KEY`
- `GOOGLE_SITE_VERIFICATION` e `GOOGLE_VERIFICATION_FILE`
- `CUSTOM_DOMAIN` (opcional) e `TRAVELPAYOUTS_WHITELABEL_URL` (desligado por padrão)
