/**
 * Cloudflare Worker — Site do Blog Turismo (Server-Side Rendering)
 *
 * Serve o blog com HTML indexável por crawlers (Google, Bing) e por agentes
 * (ChatGPT / Facebook / etc. via Open Graph + JSON-LD), sem depender de
 * JavaScript para ler o conteúdo.
 * Layout (CSS próprio inline, sem CDN): navbar, cards, dark mode por preferência do sistema.
 *
 * Painel admin em /painel-interno-9f3k7q2x (rota não divulgada; /admin e afins
 * respondem 404): login com a senha ADMIN_KEY (trocada por token curto na API),
 * gerar artigos, publicar, regenerar kit/imagens e excluir.
 *
 * Deploy: `wrangler deploy` (ou via GitHub Actions em .github/workflows/atualizar-blog.yml).
 */

import {
  HOTEL_BOOKING_ENABLED,
  injectContextualAffiliates,
  renderHotelBookingBlock,
  renderSummaryBookingBox,
  renderWhiteLabelSlot,
} from "./affiliates.js";

const API_BASE_URL = "https://blog-turismo-api.onrender.com";

// Sessão do painel admin: nome do cookie + prefixo de rota das ações.
// Rota intencionalmente obscura — o painel não é linkado no site público e as
// rotas comuns (/admin, /painel, /dashboard) respondem 404.
const ADMIN_COOKIE = "admin_token";
export const ADMIN_ROOT = "/painel-interno-9f3k7q2x";

const SITE_NAME = "Blog Turismo";
const DEFAULT_TITLE = "Blog Turismo — Roteiros, Dicas e Guias de Destinos";
const DEFAULT_DESC =
  "Roteiros práticos, dicas e guias de viagem pelo Brasil e pelo mundo atualizados todos os dias.";

// Páginas públicas podem ser cacheadas por 5 min (Cloudflare + navegador).
// Conteúdo muda 1x/dia; cache curto reduz o custo de repetição sem estagnar.
const PUB_CACHE = { "Cache-Control": "public, max-age=300, s-maxage=300, stale-while-revalidate=86400" };
const POST_CACHE = { "Cache-Control": "public, max-age=3600, s-maxage=3600, stale-while-revalidate=86400" };

// ---------- Utilitários ----------

// Headers de segurança aplicados em todas as respostas.
// Scripts de terceiros entram por lista explícita: cada um abaixo abre só o
// próprio domínio no CSP (script-src/connect-src), nada de 'unsafe-inline'.

const cspList = (extra) => ["'self'", ...extra.filter(Boolean)].join(" ");

// Cloudflare Web Analytics (sem cookies). Preencha o token do painel ou env para ativar.
const CF_BEACON_TOKEN = "";

// Travelpayouts Drive: monetiza links automaticamente. O loader é inline (hash calculado no CSP);
// carrega uma única vez por página após aceite LGPD ("tp-consent" === "granted") e antes do
// primeiro clique relevante do visitante (sem carregar para crawlers ou sem consentimento).
const DRIVE_SRC = "https://emrld.ltd/NTc0Nzcw.js?t=574770";
function makeDriveInline(src) {
  return `(function(){var ck="tp-consent",u=${JSON.stringify(src)};function l(){if(window.__driveLoaded||document.querySelector('script[data-tp-drive="1"]'))return;window.__driveLoaded=1;var s=document.createElement("script");s.async=true;s.dataset.cmpAb="2";s.dataset.tpDrive="1";s.src=u;document.head.appendChild(s)}try{if(localStorage.getItem(ck)==="granted"){l();return}}catch(e){}window.addEventListener("tp:consent-granted",l,{once:true})})();`;
}
export const DRIVE_INLINE = makeDriveInline(DRIVE_SRC);
export const DRIVE_HASH = "sha256-/KLQ4ADEhE4+cIfl5TaiZnnkj4Z/ktQIRW28vtMuaeY=";

// Alternância manual de tema claro/escuro. Script inline com hash no CSP.
// Sem JS, o CSS segue a preferência do sistema; com JS, data-theme vence.
export const THEME_INLINE = `(function(){var k="tp-tema",r=document.documentElement;try{var s=localStorage.getItem(k);if(s)r.dataset.theme=s}catch(e){}function u(){var b=document.getElementById("tema");if(!b)return;var d=r.dataset.theme==="dark"||(!r.dataset.theme&&window.matchMedia&&window.matchMedia("(prefers-color-scheme: dark)").matches);b.textContent=d?"Modo claro":"Modo escuro";b.onclick=function(){var n=d?"light":"dark";r.dataset.theme=n;try{localStorage.setItem(k,n)}catch(e){}u()}}if(document.readyState==="loading"){document.addEventListener("DOMContentLoaded",u)}else{u()}})();`;
export const THEME_HASH = "sha256-aejoEmEiApCSMeJkvrNkMjycpRAGfEps4xH4XThsfQM=";

function getDriveSrc(env) {
  const custom = String(env?.TRAVELPAYOUTS_DRIVE_SRC || "").trim();
  return custom.startsWith("https://") ? custom : DRIVE_SRC;
}

function getDriveInline(env) {
  const src = getDriveSrc(env);
  return src === DRIVE_SRC ? DRIVE_INLINE : makeDriveInline(src);
}

function safeOrigin(rawUrl) {
  if (!rawUrl) return "";
  try {
    return new URL(String(rawUrl).trim()).origin;
  } catch {
    return "";
  }
}

const cspCache = new Map();

async function sha256Token(scriptText) {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(scriptText));
  const bytes = new Uint8Array(digest);
  let bin = "";
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return `'sha256-${btoa(bin)}'`;
}

function resolveAnalyticsProvider(env = {}) {
  const explicit = String(env?.ANALYTICS_PROVIDER || "").trim().toLowerCase();
  if (explicit) return explicit;
  if (String(env?.GA4_MEASUREMENT_ID || "").trim()) return "ga4";
  if (String(env?.PLAUSIBLE_DOMAIN || "").trim()) return "plausible";
  return "cf";
}

function buildStaticCsp(env = {}, hashTokens = []) {
  const provider = resolveAnalyticsProvider(env);
  const cfToken = String(env?.CF_BEACON_TOKEN || CF_BEACON_TOKEN || "").trim();
  const plausibleDomain = String(env?.PLAUSIBLE_DOMAIN || "").trim();
  const gaId = String(env?.GA4_MEASUREMENT_ID || "").trim();
  const driveOrigin = safeOrigin(getDriveSrc(env));
  const wlOrigin = safeOrigin(env?.TRAVELPAYOUTS_WHITELABEL_URL);

  const scriptSrc = cspList([
    driveOrigin,
    provider === "cf" && cfToken && "https://static.cloudflareinsights.com",
    provider === "plausible" && plausibleDomain && "https://plausible.io",
    provider === "ga4" && gaId && "https://www.googletagmanager.com",
    ...hashTokens,
  ]);
  const connectSrc = cspList([
    driveOrigin,
    wlOrigin,
    provider === "cf" && cfToken && "https://cloudflareinsights.com",
    provider === "plausible" && plausibleDomain && "https://plausible.io",
    provider === "ga4" && gaId && "https://www.google-analytics.com https://*.google-analytics.com https://analytics.google.com https://*.analytics.google.com https://www.googletagmanager.com",
  ]);
  const frameSrc = wlOrigin ? wlOrigin : "'none'";
  return `default-src 'self'; img-src * data:; media-src *; style-src 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; frame-src ${frameSrc}; form-action 'self'; upgrade-insecure-requests; script-src ${scriptSrc}; connect-src ${connectSrc}`;
}

const CSP = buildStaticCsp({}, [
  DRIVE_INLINE && `'${DRIVE_HASH}'`,
  THEME_INLINE && `'${THEME_HASH}'`,
]);

const SECURITY_HEADERS = {
  "Content-Security-Policy": CSP,
  "X-Content-Type-Options": "nosniff",
  "X-Frame-Options": "DENY",
  "Referrer-Policy": "strict-origin-when-cross-origin",
  "Permissions-Policy": "camera=(), microphone=(), geolocation=()",
  "Strict-Transport-Security": "max-age=31536000; includeSubDomains; preload",
};

function secured(extra = {}) {
  return { ...SECURITY_HEADERS, ...extra };
}

async function buildSecurityHeaders(env = {}, extra = {}, inlineScripts = []) {
  const provider = resolveAnalyticsProvider(env);
  const key = [
    provider,
    String(env?.CF_BEACON_TOKEN || ""),
    String(env?.PLAUSIBLE_DOMAIN || ""),
    String(env?.GA4_MEASUREMENT_ID || ""),
    getDriveSrc(env),
    String(env?.TRAVELPAYOUTS_WHITELABEL_URL || ""),
    ...inlineScripts,
  ].join("|");
  let csp = cspCache.get(key);
  if (!csp) {
    const hashTokens = [];
    for (const s of inlineScripts) {
      if (s) hashTokens.push(await sha256Token(s));
    }
    csp = buildStaticCsp(env, hashTokens);
    if (cspCache.size > 64) cspCache.clear();
    cspCache.set(key, csp);
  }
  return { ...SECURITY_HEADERS, "Content-Security-Policy": csp, ...extra };
}

function esc(s) {
  return String(s == null ? "" : s)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

// Google só aceita lastmod em YYYY-MM-DD (ou datetime W3C com fuso).
// A API devolve "2026-09-08T00:36:38.597165" (sem fuso); normalizamos para a data.
function sitemapDate(s) {
  if (!s) return "";
  const m = String(s).match(/^(\d{4}-\d{2}-\d{2})/);
  return m ? m[1] : "";
}

// Origin fixa de referência para construir URLs absolutas de schema.org (canonical / og:url).
const SITE_ORIGIN = "https://blog-turismo-api.lucasemmanuel2005.workers.dev";

// Favicon SVG (logo: gradiente da marca + montanha e sol)
const FAVICON_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#0f7490"/><stop offset="1" stop-color="#7012c2"/></linearGradient></defs><rect width="64" height="64" rx="14" fill="url(#g)"/><circle cx="45" cy="19" r="6" fill="#fff" opacity=".95"/><path d="M9 46l15-22 8 11 7-9 16 20z" fill="#fff"/></svg>`;

// Verificação do Google Search Console.
// Método do arquivo: o Worker serve /google<hex>.html com "google-site-verification: <arquivo>".
// Também emite a meta tag <meta name="google-site-verification"> quando o token é definido aqui.
const GOOGLE_SITE_VERIFICATION = "5r8Ci2K7Dr-x1L1pogJ4qXrXxTQHxzURb2w9djRXs0o";

// Remove 'utm_*' e outros parâmetros de rastreio das imagens (Wikimedia injeta utm_source).
function cleanImageUrl(u) {
  if (!u) return "";
  try {
    const nu = new URL(u);
    return nu.origin + nu.pathname; // descarta query string
  } catch {
    return u;
  }
}

// Largura de thumbnail do Wikimedia. 960px é um tamanho pré-renderizado padrão dos
// arquivos da Commons (pedir 640/800 arbitrários devolve 400), ~40% menor que o 1280px.
const THUMB_W = 960;

// Rebaixa thumbs do Wikimedia de qualquer largura para width mantendo formato e host.
// Converte uploads crus para thumbnails oficiais para evitar erro 429 de hotlink.
function thumb(u, width = THUMB_W) {
  const s = String(u || "");
  if (/^https:\/\/(?:upload|thumb)\.wikimedia\.org\/wikipedia\/commons\/thumb\//.test(s)) {
    return s.replace(/\d+px-([^/]+)$/, `${width}px-$1`);
  }
  const m = s.match(/^https:\/\/(?:upload|thumb)\.wikimedia\.org\/wikipedia\/commons\/([0-9a-f]\/[0-9a-f]{2}\/([^/?#]+))/i);
  if (m) {
    return `https://thumb.wikimedia.org/wikipedia/commons/thumb/${m[1]}/${width}px-${m[2]}`;
  }
  return s;
}

function imgSrcsetAttr(u) {
  const clean = cleanImageUrl(u);
  if (!/^https:\/\/(?:upload|thumb)\.wikimedia\.org\/wikipedia\/commons\//i.test(clean)) {
    return "";
  }
  return ` srcset="${esc(thumb(clean, 480))} 480w, ${esc(thumb(clean, 960))} 960w, ${esc(thumb(clean, 1200))} 1200w" sizes="(max-width: 768px) 100vw, 760px"`;
}

function parseUtcDate(s) {
  if (!s) return null;
  const str = String(s).trim();
  const iso = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(?::\d{2}(?:\.\d+)?)?$/.test(str) ? str + "Z" : str;
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? null : d;
}

function formatDatePt(s) {
  const d = parseUtcDate(s);
  return d ? d.toLocaleDateString("pt-BR") : "";
}

function formatDateTimePt(s) {
  const d = parseUtcDate(s);
  return d ? d.toLocaleString("pt-BR") : "";
}

// ---------- Markdown → HTML (SSR, sem JS) ----------

function slugify(s) {
  return String(s)
    .toLowerCase()
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

const RAW_FILENAME_ALT_RE = /^(?:\d+px-|img[-_]?|dsc[-_]?)?.*\.(?:jpe?g|png|webp|gif|svg|tiff?)$/i;

function descriptiveAlt(alt, postTitle) {
  const clean = String(alt || "").trim();
  if (!clean || RAW_FILENAME_ALT_RE.test(clean)) {
    return postTitle ? `Foto ilustrativa de ${postTitle}` : "Foto ilustrativa do destino";
  }
  return clean;
}

function renderFigureHtml(alt, rawSrc, postTitle) {
  const cleanSrc = cleanImageUrl(rawSrc);
  const finalSrc = thumb(cleanSrc);
  const safeAlt = descriptiveAlt(alt, postTitle);
  const isWiki = /wikimedia\.org/i.test(cleanSrc);
  const captionText = safeAlt + (isWiki ? " · Crédito: Wikimedia Commons" : "");
  return `<figure class="img"><img src="${esc(finalSrc)}"${imgSrcsetAttr(cleanSrc)} alt="${esc(safeAlt)}" width="960" height="540" loading="lazy" decoding="async" /><figcaption class="small text-body-secondary mt-2">${esc(captionText)}</figcaption></figure>`;
}

function mdToHtml(md, toc, postTitle = "") {
  if (!md) return "";
  const lines = md.replace(/\r\n/g, "\n").split("\n");
  const out = [];
  const usedIds = new Set();
  const normTitle = slugify(postTitle);
  let i = 0;

  const inlineSafe = (s) =>
    esc(s)
      .replace(/!\[([^\]]*)\]\(([^)]+)\)/g, ($0, alt, src) => {
        const cleanSrc = cleanImageUrl(src);
        return `<img src="${esc(thumb(cleanSrc))}"${imgSrcsetAttr(cleanSrc)} alt="${esc(descriptiveAlt(alt, postTitle))}" width="960" height="540" loading="lazy" decoding="async" />`;
      })
      .replace(/\*\*(.+?)\*\*/g, "<strong>$1</strong>")
      .replace(/\*(.+?)\*/g, "<em>$1</em>")
      .replace(/\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g, (m, t, href) => `<a href="${esc(href)}" rel="nofollow noopener">${esc(t)}</a>`);

  while (i < lines.length) {
    const l = lines[i];
    const img = l.match(/^!\[([^\]]*)\]\(([^)]+)\)\s*$/);
    if (img) {
      out.push(renderFigureHtml(img[1], img[2], postTitle));
      i++;
      continue;
    }
    // Separador Markdown literal --- / *** / ___
    if (/^\s*(?:---+|\*\*\*+|___+)\s*$/.test(l)) {
      const prevOut = out.length ? out[out.length - 1] : "";
      const nextLine = lines.slice(i + 1).find((x) => x.trim() !== "") || "";
      if (prevOut && prevOut !== "<hr>" && !/^#{1,6}\s+/.test(nextLine)) {
        out.push("<hr>");
      }
      i++;
      continue;
    }
    const h = l.match(/^(#{1,6})\s+(.*)$/);
    if (h) {
      let lvl = h[1].length;
      if (lvl === 1) {
        if (normTitle && slugify(h[2]) === normTitle) {
          i++;
          continue;
        }
        lvl = 2; // Garante um único <h1> por página
      }
      const text = inlineSafe(h[2]);
      if (lvl === 2 && toc) {
        let id = slugify(h[2]);
        if (usedIds.has(id)) {
          let n = 2;
          while (usedIds.has(`${id}-${n}`)) n++;
          id = `${id}-${n}`;
        }
        usedIds.add(id);
        toc.push({ id, text: h[2].replace(/[*_]/g, "") });
        out.push(`<h2 id="${esc(id)}">${text}</h2>`);
      } else {
        out.push(`<h${lvl}>${text}</h${lvl}>`);
      }
      i++;
      continue;
    }
    // Lista não ordenada
    if (/^\s*[-*]\s+/.test(l)) {
      const items = [];
      while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) {
        items.push(`<li>${inlineSafe(lines[i].replace(/^\s*[-*]\s+/, ""))}</li>`);
        i++;
      }
      out.push(`<ul>${items.join("")}</ul>`);
      continue;
    }
    // Lista ordenada
    if (/^\s*\d+[.)]\s+/.test(l)) {
      const items = [];
      while (i < lines.length && /^\s*\d+[.)]\s+/.test(lines[i])) {
        items.push(`<li>${inlineSafe(lines[i].replace(/^\s*\d+[.)]\s+/, ""))}</li>`);
        i++;
      }
      out.push(`<ol>${items.join("")}</ol>`);
      continue;
    }
    // Tabela Markdown: reconstrói mesmo se houver imagem intercalada entre linhas
    if (
      l.trim().startsWith("|") &&
      l.trim().endsWith("|") &&
      i + 1 < lines.length &&
      /^\|?(\s*:?-+:?\s*\|)+\s*$/.test(lines[i + 1].trim())
    ) {
      const headerLine = lines[i];
      const headers = headerLine.split("|").slice(1, -1).map((c) => inlineSafe(c.trim()));
      i += 2;
      const rows = [];
      const deferredFigures = [];
      while (i < lines.length) {
        const cur = lines[i].trim();
        if (cur.startsWith("|") && cur.endsWith("|")) {
          const cells = lines[i].split("|").slice(1, -1).map((c) => inlineSafe(c.trim()));
          rows.push(cells);
          i++;
          continue;
        }
        const inlineImg = cur.match(/^!\[([^\]]*)\]\(([^)]+)\)$/);
        if (inlineImg) {
          const hasMoreRows = lines.slice(i + 1, i + 4).some((nl) => nl.trim().startsWith("|") && nl.trim().endsWith("|"));
          if (hasMoreRows) {
            deferredFigures.push(renderFigureHtml(inlineImg[1], inlineImg[2], postTitle));
            i++;
            continue;
          }
        }
        if (cur === "" && i + 1 < lines.length && lines[i + 1].trim().startsWith("|")) {
          i++;
          continue;
        }
        break;
      }
      const thead = `<thead><tr>${headers.map((h) => `<th>${h}</th>`).join("")}</tr></thead>`;
      const tbody = `<tbody>${rows.map((r) => `<tr>${r.map((c) => `<td>${c}</td>`).join("")}</tr>`).join("")}</tbody>`;
      out.push(`<div class="table-responsive my-4"><table class="table table-striped table-hover mb-0">${thead}${tbody}</table></div>`);
      if (deferredFigures.length) {
        out.push(...deferredFigures);
      }
      continue;
    }
    // Citação (blockquote)
    if (/^>\s?/.test(l)) {
      const quotes = [];
      while (i < lines.length && /^>\s?/.test(lines[i])) {
        quotes.push(inlineSafe(lines[i].replace(/^>\s?/, "")));
        i++;
      }
      out.push(`<blockquote><p>${quotes.join(" ")}</p></blockquote>`);
      continue;
    }
    if (l.trim() === "") {
      i++;
      continue;
    }
    // Parágrafo (aplica markdown inline: ** * [links] [img] )
    out.push(`<p>${inlineSafe(l)}</p>`);
    i++;
  }
  return out.join("\n");
}

// ---------- Layout (CSS inline, sem dependência de CDN) ----------

function publicNav() {
  return `<nav class="navbar navbar-dark blognav sticky-top py-3" aria-label="Navegação principal" data-tp-skip="1">
  <div class="container d-flex flex-wrap align-items-center justify-content-between gap-2">
    <div class="d-flex align-items-center gap-3">
      <a class="navbar-brand fw-bold" href="/">Blog Turismo</a>
      <span class="navbar-text small opacity-75">Destinos, roteiros e dicas de viagem.</span>
    </div>
    <div class="d-flex flex-wrap align-items-center gap-2">
      <a class="nav-link small fw-semibold" href="/">Roteiros</a>
      <a class="nav-link small fw-semibold" href="/categorias">Categorias</a>
      <a class="nav-link small fw-semibold" href="/buscar">Buscar</a>
      <a class="nav-link small fw-semibold" href="/sobre">Sobre</a>
      <a class="nav-link small fw-semibold" href="/transparencia">Transparência</a>
      <button id="tema" class="btn btn-sm btn-outline-light" type="button" aria-label="Alternar tema claro-escuro">Modo escuro</button>
    </div>
  </div>
</nav>`;
}

function adminNav() {
  return `<nav class="navbar navbar-dark blognav sticky-top py-3" aria-label="Navegação do painel">
  <div class="container d-flex flex-wrap align-items-center justify-content-between gap-2">
    <a class="navbar-brand fw-bold" href="${ADMIN_ROOT}">Blog Turismo <span class="badge text-bg-warning align-middle">admin</span></a>
    <form class="d-flex mb-0" method="post" action="${ADMIN_ROOT}/logout">
      <button class="btn btn-sm btn-outline-light" type="submit" aria-label="Sair do painel administrativo">Sair</button>
    </form>
  </div>
</nav>`;
}

function page(t) {
  const ogImage = t.image || (t.post && t.post.cover_image ? thumb(cleanImageUrl(t.post.cover_image)) : "");
  const preload = ogImage ? `<link rel="preload" as="image" fetchpriority="high" href="${esc(ogImage)}">` : "";
  const canonical = t.canonical || (t.admin ? t.origin + ADMIN_ROOT : t.origin + "/");
  const robots = t.robots || "index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1";
  const gscToken = String(t.gscToken !== undefined ? t.gscToken : GOOGLE_SITE_VERIFICATION).trim();
  const gscMeta = gscToken
    ? `<meta name="google-site-verification" content="${esc(gscToken)}">`
    : "";
  const articleMeta = (t.type === "article" && t.post)
    ? `${t.post.published_at ? `\n<meta property="article:published_time" content="${esc(t.post.published_at)}">` : ""}${(t.post.updated_at || t.post.published_at) ? `\n<meta property="article:modified_time" content="${esc(t.post.updated_at || t.post.published_at)}">` : ""}`
    : "";
  const nav = t.admin ? adminNav() : publicNav();
  return `<!doctype html>
<html lang="pt-BR">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="theme-color" content="#0f7490">
<meta name="robots" content="${robots}">
<link rel="icon" type="image/svg+xml" href="/favicon.svg">
<link rel="shortcut icon" href="/favicon.svg">
<link rel="alternate" type="application/rss+xml" title="Blog Turismo RSS" href="/feed.xml">
${gscMeta}
<title>${esc(t.title)}</title>
<meta name="description" content="${esc(t.desc)}">
<link rel="canonical" href="${esc(canonical)}">
${(t.post || t.type === "article") ? `<link rel="preconnect" href="https://upload.wikimedia.org" crossorigin>` : ""}
${preload}
<meta property="og:type" content="${t.type}">
<meta property="og:locale" content="pt_BR">
<meta property="og:site_name" content="Blog Turismo">
<meta property="og:title" content="${esc(t.ogTitle || t.title)}">
<meta property="og:description" content="${esc(t.desc)}">
<meta property="og:url" content="${esc(canonical)}">${articleMeta}
<meta name="twitter:title" content="${esc(t.ogTitle || t.title)}">
<meta name="twitter:description" content="${esc(t.desc)}">
${ogImage ? `<meta property="og:image" content="${esc(ogImage)}">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="675">
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:image" content="${esc(ogImage)}">` : `<meta name="twitter:card" content="summary_large_image">`}
${t.jsonld ? `<script type="application/ld+json">${t.jsonld}</script>` : ""}
<style>
:root {
  color-scheme: light;
  --brand-1:#0f766e;
  --brand-1-hover:#115e59;
  --brand-2:#d97706;
  --brand-gradient:linear-gradient(135deg,#0f766e 0%,#134e4a 100%);
  --bs-body-bg:#f8fafc;
  --bs-body-color:#1e293b;
  --bs-body-font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,"Helvetica Neue",Arial,sans-serif;
  --bs-body-font-size:1.05rem;
  --bs-body-line-height:1.75;
  --bs-link-color:#0f766e;
  --bs-link-hover-color:#115e59;
  --bs-link-decoration:none;
  --bs-border-radius:.85rem;
  --bs-border-radius-lg:1.25rem;
  --bs-card-bg:#ffffff;
  --bs-card-border-color:#e2e8f0;
  --bs-card-border-radius:1rem;
  --bs-secondary-color:#64748b;
  --bs-tertiary-bg:#f1f5f9;
  --shadow-soft:0 1px 3px rgba(15,23,42,.06),0 6px 16px -2px rgba(15,23,42,.05);
  --shadow-hover:0 4px 6px -1px rgba(15,23,42,.08),0 16px 28px -4px rgba(15,23,42,.1);
}
:root[data-theme="dark"] {
  color-scheme: dark;
  --brand-1:#14b8a6;
  --brand-1-hover:#2dd4bf;
  --brand-2:#f59e0b;
  --brand-gradient:linear-gradient(135deg,#0d9488 0%,#0f766e 100%);
  --bs-body-bg:#090d16;
  --bs-body-color:#f1f5f9;
  --bs-link-color:#2dd4bf;
  --bs-link-hover-color:#5eead4;
  --bs-card-bg:#0f172a;
  --bs-card-border-color:#1e293b;
  --bs-secondary-color:#94a3b8;
  --bs-tertiary-bg:#1e293b;
  --shadow-soft:0 1px 3px rgba(0,0,0,.35),0 8px 20px -2px rgba(0,0,0,.45);
  --shadow-hover:0 8px 20px -2px rgba(0,0,0,.5),0 20px 36px -4px rgba(0,0,0,.6);
}
@media (prefers-color-scheme: dark) {
  :root:not([data-theme="light"]) {
    color-scheme: dark;
    --brand-1:#14b8a6;
    --brand-1-hover:#2dd4bf;
    --brand-2:#f59e0b;
    --brand-gradient:linear-gradient(135deg,#0d9488 0%,#0f766e 100%);
    --bs-body-bg:#090d16;
    --bs-body-color:#f1f5f9;
    --bs-link-color:#2dd4bf;
    --bs-link-hover-color:#5eead4;
    --bs-card-bg:#0f172a;
    --bs-card-border-color:#1e293b;
    --bs-secondary-color:#94a3b8;
    --bs-tertiary-bg:#1e293b;
    --shadow-soft:0 1px 3px rgba(0,0,0,.35),0 8px 20px -2px rgba(0,0,0,.45);
    --shadow-hover:0 8px 20px -2px rgba(0,0,0,.5),0 20px 36px -4px rgba(0,0,0,.6);
  }
}
/* ---------- Base: substitui o bootstrap.min.css do CDN (só o que o site usa) ---------- */
:focus-visible { outline: 2px solid var(--brand-1); outline-offset: 3px; border-radius: 4px; }
*,*::before,*::after{box-sizing:border-box}
body{margin:0;background:var(--bs-body-bg);color:var(--bs-body-color);font-family:var(--bs-body-font-family);font-size:var(--bs-body-font-size);line-height:var(--bs-body-line-height);overflow-wrap:break-word;-webkit-font-smoothing:antialiased}
img{aspect-ratio:16/9;object-fit:cover}
a{color:var(--bs-link-color);transition:color .15s ease}
a:hover{color:var(--bs-link-hover-color)}
h1,h2,h3,h4,h5,h6{font-weight:700;line-height:1.26;letter-spacing:-.02em;margin:0 0 .5rem}
p{margin:0 0 1rem}
ul,ol{padding-left:1.5em;margin:0 0 1rem}
blockquote{margin:1.5rem 0;padding:1rem 1.35rem;border-left:4px solid var(--brand-1);background:var(--bs-tertiary-bg);border-radius:0 var(--bs-border-radius) var(--bs-border-radius) 0;font-style:italic;color:var(--bs-secondary-color)}
blockquote p:last-child{margin-bottom:0}
.container{width:100%;max-width:1160px;margin-inline:auto;padding-inline:1.25rem}
.row{display:grid;grid-template-columns:repeat(12,1fr);gap:1.5rem}
.row.g-0{gap:0}.row.g-2{gap:.5rem}.row.g-3{gap:1rem}.row.g-4{gap:1.5rem}
.col-12{grid-column:span 12}
.col-md-6{grid-column:span 12}
.col-md-4{grid-column:span 12}
.col-lg-3{grid-column:span 12}
.col-lg-4{grid-column:span 12}
.col-lg-8{grid-column:span 12}
.col-lg-9{grid-column:span 12}
.col-lg-12{grid-column:span 12}
@media (min-width:768px){
  .col-md-6{grid-column:span 6}
  .col-md-4{grid-column:span 4}
  .p-md-5{padding:2.75rem!important}
}
@media (min-width:992px){
  .col-lg-3{grid-column:span 3}
  .col-lg-4{grid-column:span 4}
  .col-lg-8{grid-column:span 8}
  .col-lg-9{grid-column:span 9}
  .col-lg-12{grid-column:span 12}
  .row.g-0 .col-lg-4{grid-column:span 4}
}
.navbar{display:flex;align-items:center;padding-block:.75rem}
.navbar-dark .navbar-brand,.navbar-dark .nav-link{color:#fff}
.navbar-brand{font-weight:800;font-size:1.18rem;letter-spacing:-.02em;text-decoration:none;display:inline-flex;align-items:center;gap:.45rem}
.navbar-brand::before{content:"✦";display:inline-flex;align-items:center;justify-content:center;width:1.65rem;height:1.65rem;border-radius:.45rem;background:rgba(255,255,255,.16);font-size:.9rem;line-height:1}
.nav-link{color:rgba(255,255,255,.88);text-decoration:none;padding:.3rem .55rem;border-radius:.45rem}
.nav-link:hover{color:#fff;background:rgba(255,255,255,.14)}
.navbar-text{color:rgba(255,255,255,.8)}
#tema::before{content:"☾ ";font-size:.95em}
:root[data-theme="dark"] #tema::before{content:"☀ "}
@media (prefers-color-scheme: dark){:root:not([data-theme="light"]) #tema::before{content:"☀ "}}
.btn{display:inline-flex;align-items:center;justify-content:center;gap:.4rem;padding:.52rem 1.05rem;border:1px solid transparent;border-radius:.65rem;background:transparent;cursor:pointer;font:inherit;font-weight:600;line-height:1.4;text-decoration:none;text-align:center;transition:all .16s ease}
.btn-primary{background:var(--brand-1);color:#fff}.btn-primary:hover{background:var(--brand-1-hover);color:#fff}
.btn-dark{background:#1e293b;color:#fff}.btn-dark:hover{background:var(--brand-1);color:#fff}
:root[data-theme="dark"] .btn-dark{background:var(--brand-1);color:#090d16}
:root[data-theme="dark"] .btn-dark:hover{background:var(--brand-1-hover);color:#090d16}
@media (prefers-color-scheme: dark){:root:not([data-theme="light"]) .btn-dark{background:var(--brand-1);color:#090d16}}
.btn-outline-primary{color:var(--brand-1);border-color:var(--brand-1)}.btn-outline-primary:hover{background:var(--brand-1);color:#fff}
.btn-outline-secondary{color:var(--bs-secondary-color);border-color:var(--bs-secondary-color)}.btn-outline-secondary:hover{background:var(--bs-secondary-color);color:#fff}
.btn-outline-danger{color:#dc3545;border-color:#dc3545}.btn-outline-danger:hover{background:#dc3545;color:#fff}
.btn-outline-light{color:#fff;border-color:rgba(255,255,255,.45);background:rgba(255,255,255,.08)}.btn-outline-light:hover{background:rgba(255,255,255,.2);color:#fff}
.btn-sm{padding:.34rem .72rem;font-size:.86em}
.badge{display:inline-flex;align-items:center;max-width:100%;overflow:hidden;text-overflow:ellipsis;padding:.42em .75em;font-size:.75em;font-weight:600;letter-spacing:.02em;line-height:1.1;white-space:nowrap;border-radius:.5em}
.rounded-pill{border-radius:50rem}
.text-bg-primary{background:var(--brand-1);color:#fff}
.text-bg-secondary{background:var(--bs-tertiary-bg);color:var(--bs-body-color);border:1px solid var(--bs-card-border-color)}
.text-bg-success{background:#198754;color:#fff}
.text-bg-warning,.text-bg-warning a{background:#ffc107;color:#1a222b}
.text-bg-danger{background:#dc3545;color:#fff}
.card{background:var(--bs-card-bg);border:1px solid var(--bs-card-border-color);border-radius:var(--bs-card-border-radius);display:flex;flex-direction:column}
.border-0{border:0!important}
.shadow-sm{box-shadow:var(--shadow-soft)}
.card-body{padding:1.35rem;flex:1 1 auto}
.card-title{margin-bottom:.55rem;font-weight:700;line-height:1.32}
.card-header{padding:1rem 1.35rem;border-bottom:1px solid var(--bs-card-border-color)}
.card-text{margin:0}
.breadcrumb{display:flex;flex-wrap:wrap;list-style:none;padding:0;margin:0 0 1.25rem;gap:.5rem;font-size:.9rem}
.breadcrumb-item a{color:var(--bs-secondary-color);text-decoration:none;font-weight:500}
.breadcrumb-item a:hover{color:var(--bs-link-color)}
.breadcrumb-item.active{color:var(--bs-body-color);font-weight:600}
.breadcrumb-item+.breadcrumb-item::before{content:"›";margin-right:.5rem;color:var(--bs-secondary-color)}
.form-label{display:block;margin:0 0 .5rem;font-weight:500}
.form-control{display:block;width:100%;padding:.55rem .8rem;border:1px solid var(--bs-card-border-color);border-radius:.6rem;background:var(--bs-card-bg);color:inherit;font:inherit}
.form-control:focus{outline:2px solid var(--brand-1);outline-offset:1px;border-color:transparent}
.alert{padding:1rem;border-radius:.8rem;border:1px solid transparent;margin:0 0 1rem}
.alert-danger{color:#842029;background:#f8d7da;border-color:#f5c2c7}
.alert-success{color:#0f5132;background:#d1e7dd;border-color:#badbcc}
.list-group{display:flex;flex-direction:column;list-style:none;padding:0;margin:0;background:var(--bs-card-bg);border:1px solid var(--bs-card-border-color);border-radius:var(--bs-card-border-radius);overflow:hidden}
.list-group-item{padding:.85rem 1.15rem;border-bottom:1px solid var(--bs-card-border-color)}
.list-group-item:last-child{border-bottom:0}
.ratio{position:relative;width:100%;overflow:hidden;background:var(--bs-tertiary-bg)}
.ratio-16x9::before{content:"";display:block;padding-top:56.25%}
.ratio>*{position:absolute;inset:0}
.list-unstyled{list-style:none;padding-left:0}
.d-grid{display:grid}
.table-responsive{overflow-x:auto;-webkit-overflow-scrolling:touch;border-radius:var(--bs-border-radius);border:1px solid var(--bs-card-border-color);margin-block:1.75rem;box-shadow:var(--shadow-soft)}
.table{width:100%;border-collapse:collapse;font-size:.95rem;text-align:left}
.table th,.table td{padding:.85rem 1.1rem;border-bottom:1px solid var(--bs-card-border-color)}
.table tbody tr:last-child td{border-bottom:0}
.table th{background:var(--bs-tertiary-bg);font-weight:700;font-size:.85rem;text-transform:uppercase;letter-spacing:.04em;color:var(--bs-secondary-color)}
.table-striped tbody tr:nth-of-type(odd){background-color:rgba(0,0,0,.018)}
:root[data-theme="dark"] .table-striped tbody tr:nth-of-type(odd){background-color:rgba(255,255,255,.02)}
.table-hover tbody tr:hover{background-color:rgba(13,110,135,.07)}
/* ---------- Utilidades ---------- */
.d-flex{display:flex}.d-inline-flex{display:inline-flex}.d-block{display:block}.flex-wrap{flex-wrap:wrap}.flex-column{flex-direction:column}.flex-grow-1{flex-grow:1}
.justify-content-between{justify-content:space-between}.justify-content-center{justify-content:center}
.align-items-center{align-items:center}.align-self-start{align-self:flex-start}
.gap-2{gap:.5rem}.gap-3{gap:1rem}
.p-3{padding:1rem}.p-4{padding:1.5rem}.p-5{padding:3rem}.py-3{padding-block:.9rem}.py-4{padding-block:2rem}.py-5{padding-block:3rem}.px-3{padding-inline:1rem}
.mb-0{margin-bottom:0}.mb-1{margin-bottom:.25rem}.mb-2{margin-bottom:.5rem}.mb-3{margin-bottom:1rem}.mb-4{margin-bottom:1.5rem}.mb-5{margin-bottom:3rem}.mt-2{margin-top:.5rem}.mt-3{margin-top:1rem}.mt-4{margin-top:1.5rem}.mt-5{margin-top:3rem}
.mx-auto{margin-inline:auto}.me-auto{margin-inline-end:auto}
.text-center{text-align:center}.text-start{text-align:left}.text-uppercase{text-transform:uppercase}.text-truncate{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.text-body-secondary{color:var(--bs-secondary-color)}
.link-body-emphasis{color:inherit;text-decoration:none}
.link-body-emphasis:hover{color:var(--bs-link-color)}
.link-secondary{color:var(--bs-secondary-color);text-decoration:none}
.link-secondary:hover{color:var(--bs-link-color)}
.text-decoration-none{text-decoration:none}
.fw-bold{font-weight:700}.fw-semibold{font-weight:600}.fs-4{font-size:1.5rem}
.h1{font-size:clamp(1.75rem,3vw,2.35rem)}.h2{font-size:clamp(1.5rem,2.5vw,2rem)}.h3{font-size:1.5rem}.h4{font-size:1.3rem}.h5{font-size:1.15rem}.h6{font-size:.95rem}
.small{font-size:.875em}.opacity-75{opacity:.82}
.h-100{height:100%}.w-100{width:100%}.min-vh-100{min-height:100vh}.overflow-hidden{overflow:hidden}.object-fit-cover{object-fit:cover}
.sticky-top{position:sticky;top:0;z-index:1020}.align-middle{vertical-align:middle}
.visually-hidden{position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0}
.visually-hidden-focusable:not(:focus):not(:focus-within){position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0}
.visually-hidden-focusable:focus{position:fixed;top:.75rem;left:.75rem;z-index:1100;padding:.5rem 1rem;background:var(--bs-card-bg);color:var(--bs-body-color);border-radius:.5rem;box-shadow:var(--shadow-hover);text-decoration:none;font-weight:600}
/* ---------- Customizações do site ---------- */
.blognav {
  background:rgba(15,23,42,.92);
  backdrop-filter:blur(16px);
  -webkit-backdrop-filter:blur(16px);
  border-bottom:1px solid rgba(255,255,255,.08);
  box-shadow:0 4px 20px rgba(0,0,0,.08);
}
:root[data-theme="dark"] .blognav {
  background:rgba(9,13,22,.92);
  border-bottom:1px solid rgba(255,255,255,.06);
}
html { scroll-padding-top: 84px; scroll-behavior: smooth; }
.progress { position:fixed; top:0; left:0; width:100%; height:4px; border-radius:0 2px 2px 0; transform:scaleX(0); transform-origin:0 50%;
  background:linear-gradient(90deg,var(--brand-1),var(--brand-2)); z-index:1050; pointer-events:none; }
.callout-tip { background:rgba(13,110,135,0.07); border-left:4px solid var(--brand-1); padding:1rem 1.25rem; border-radius:8px; margin:1.5rem 0; }
@supports (animation-timeline: scroll()) {
  .progress { animation:progress-grow linear; animation-timeline:scroll(root); }
}
@keyframes progress-grow { to { transform:scaleX(1); } }
.card.hero, .post-card, .card.toc { border:1px solid var(--bs-card-border-color)!important; }
.card.hero {
  background:linear-gradient(145deg,var(--bs-card-bg) 55%,var(--bs-tertiary-bg) 100%);
  box-shadow:var(--shadow-soft);
  transition:box-shadow .25s ease;
}
.card.hero:hover { box-shadow:var(--shadow-hover); }
.hero .cover-img { min-height:320px; transition:transform .45s cubic-bezier(.22,1,.36,1); }
.card.hero:hover .cover-img { transform:scale(1.03); }
.post-grid .ratio-16x9::before { padding-top:62.5%; }
.post-grid .cover-img { aspect-ratio:16/10; transition:transform .35s ease; }
.post-card { height:100%; overflow:hidden; transition:transform .22s ease, box-shadow .22s ease, border-color .22s ease; box-shadow:var(--shadow-soft); }
.post-card:hover { transform:translateY(-4px); box-shadow:var(--shadow-hover); }
.post-card:hover .cover-img { transform:scale(1.035); }
.post-grid .card-text { display:-webkit-box; -webkit-line-clamp:3; -webkit-box-orient:vertical; overflow:hidden; line-height:1.6; }
.card-meta-footer { margin-top:auto; padding-top:.85rem; border-top:1px solid var(--bs-card-border-color); display:flex; align-items:center; justify-content:space-between; gap:.5rem; }
.post-card .btn { transition:transform 0.15s ease, background-color 0.15s ease, color 0.15s ease; }
.post-card:hover .btn { transform:translateX(2px); }
.section-kicker { display:inline-flex; align-items:center; gap:.5rem; letter-spacing:.08em; font-weight:700; }
.section-kicker::before { content:""; width:8px; height:8px; border-radius:50%; background:var(--brand-1); display:inline-block; }
.content { font-size:1.06rem; line-height:1.82; max-width:72ch; }
.post-summary-box { background:var(--bs-tertiary-bg); border-left:4px solid var(--brand-1); padding:1.25rem 1.5rem; border-radius:.85rem; margin-bottom:2.25rem; font-size:1.06rem; line-height:1.7; }
.content > p:first-of-type { font-size:1.11rem; line-height:1.78; }
.related .post-card { transition:transform .2s ease, box-shadow .2s ease; }
.related .post-card:hover { transform:translateY(-3px); box-shadow:var(--shadow-hover); }
.cover-img { display:block; width:100%; aspect-ratio:16/9; object-fit:cover; background:var(--bs-tertiary-bg); }
.post-cover { max-height:480px; }
.sidebar-sticky { position:sticky; top:92px; }
.toc-sticky { background:var(--bs-tertiary-bg); }
.toc a { display:flex; align-items:center; min-height:44px; line-height:1.4; padding:7px .5rem; border-radius:.45rem; color:var(--bs-secondary-color); font-weight:500; transition:background .15s ease, color .15s ease; }
.toc a:hover { background:var(--bs-card-bg); color:var(--bs-link-color); }
.kit { padding:1.25rem; background:var(--bs-tertiary-bg); border:1px solid var(--bs-card-border-color); border-radius:var(--bs-card-border-radius); }
.whatsapp-share { background:rgba(37,211,102,.08); border:1px solid rgba(37,211,102,.32); border-radius:1rem; }
.btn-whatsapp { background:#15803d; border-color:#15803d; color:#fff; }
.btn-whatsapp:hover { background:#166534; border-color:#166534; color:#fff; }
.not-found-box { max-width:540px; background:var(--bs-tertiary-bg); border:1px solid var(--bs-card-border-color); border-radius:var(--bs-border-radius-lg); }
.footer { border-top:1px solid var(--bs-card-border-color); background:var(--bs-tertiary-bg); margin-top:3rem; }
.content h1, .content h2, .content h3 { line-height:1.3; margin:1.85em 0 .6em; letter-spacing:-.02em; }
.content h2 { padding-bottom:.35rem; border-bottom:1px solid var(--bs-card-border-color); }
.content p { margin:.95em 0; }
.content img { width:100%; aspect-ratio:16/9; object-fit:cover; border-radius:14px; display:block; background:var(--bs-tertiary-bg); box-shadow:var(--shadow-soft); }
.content figure.img { margin:1.85em 0; }
.content ul, .content ol { padding-left:1.35em; margin:.95em 0; }
.content li { margin-bottom:.35em; }
code { white-space:pre-wrap; background:rgba(13,110,135,.1); padding:.15em .4em; border-radius:6px; font-size:.9em; }
.sr-only { position:absolute; width:1px; height:1px; padding:0; margin:-1px; overflow:hidden; clip:rect(0,0,0,0); white-space:nowrap; border:0; }
@media (max-width: 767px) {
  .navbar-text { display:none; }
  .hero .cover-img { min-height:220px; }
  .p-4 { padding:1.25rem; }
  .py-4 { padding-block:1.25rem; }
  .kit { padding:1.15rem; }
}
@media (prefers-reduced-motion: reduce) {
  *, *::before, *::after {
    animation-duration: 0.01ms !important;
    animation-iteration-count: 1 !important;
    transition-duration: 0.01ms !important;
    scroll-behavior: auto !important;
  }
}
.aff-box { background:var(--bs-tertiary-bg); border:1px solid var(--bs-card-border-color); border-radius:var(--bs-card-border-radius); padding:1.15rem 1.25rem; }
.aff-disclosure { background:rgba(15,118,110,.06); border-left:3px solid var(--brand-1); padding:.65rem .9rem; border-radius:.5rem; }
.wl-slot { min-height:280px; padding:1.15rem 1.25rem; background:var(--bs-tertiary-bg); border:1px solid var(--bs-card-border-color); border-radius:var(--bs-card-border-radius); display:flex; flex-direction:column; justify-content:center; }
.quick-summary { background:var(--bs-tertiary-bg); border:1px solid var(--bs-card-border-color); border-radius:var(--bs-card-border-radius); padding:1.15rem 1.25rem; }
.quick-summary-grid { display:grid; grid-template-columns:repeat(auto-fit,minmax(160px,1fr)); gap:.75rem; }
.author-box { background:var(--bs-tertiary-bg); border:1px solid var(--bs-card-border-color); border-radius:var(--bs-card-border-radius); padding:1.15rem 1.25rem; }
.newsletter-box { background:var(--bs-tertiary-bg); border:1px solid var(--bs-card-border-color); border-radius:var(--bs-card-border-radius); padding:1.25rem; }
.toc a.toc-active { background:var(--bs-card-bg); color:var(--brand-1); font-weight:700; }
.d-lg-none { display:block; } .d-none { display:none; }
@media (min-width:992px){ .d-lg-none{display:none!important} .d-lg-block{display:block!important} }
.nav-link, .btn, .form-check-input { min-height:44px; }
.btn-sm { min-height:44px; }
.back-to-top { position:fixed; bottom:1.25rem; right:1.25rem; z-index:1040; box-shadow:var(--shadow-hover); }
.back-to-top[hidden] { display:none!important; }
.consent-bar { position:fixed; bottom:1rem; right:1rem; left:1rem; max-width:520px; margin-inline:auto; z-index:1060; background:var(--bs-card-bg); color:var(--bs-body-color); border:1px solid var(--bs-card-border-color); border-radius:var(--bs-card-border-radius); padding:1rem 1.15rem; box-shadow:var(--shadow-hover); }
.consent-bar[hidden] { display:none!important; }
.btn-link-footer { background:none; border:0; padding:0; font:inherit; cursor:pointer; min-height:44px; display:inline-flex; align-items:center; }
hr { border:0; border-top:1px solid var(--bs-card-border-color); margin:2rem 0; opacity:0.6; }
@media print {
  .navbar, footer, .btn, .progress, .toc, .visually-hidden-focusable, .consent-bar, .back-to-top { display:none !important; }
  body { background:#fff !important; color:#000 !important; }
  .card { box-shadow:none !important; border:none !important; }
}
</style>
${t.driveInline ? `<script>${t.driveInline}</script>` : ""}
${t.themeInline ? `<script>${t.themeInline}</script>` : ""}
${t.analyticsHead || ""}
${t.analyticsRuntime ? `<script>${t.analyticsRuntime}</script>` : ""}
</head>
<body class="d-flex flex-column min-vh-100">
<a class="visually-hidden-focusable" href="#principal">Pular para o conteúdo principal</a>
<div class="progress" aria-hidden="true"></div>
${nav}
<main id="principal" class="container py-4 flex-grow-1">
${t.body}
</main>
${t.admin ? "" : `<button id="back-to-top" type="button" class="btn btn-sm btn-primary back-to-top" aria-label="Voltar ao topo" hidden>↑ Topo</button>`}
${t.consentBar || ""}
<footer class="footer text-center text-body-secondary small py-4 px-3" data-tp-skip="1">
  <div class="container d-flex flex-wrap align-items-center justify-content-between gap-2">
    <div><a class="link-body-emphasis fw-bold" href="/">Blog Turismo</a> · Conteúdo informativo atualizado todos os dias</div>
    <div class="d-flex flex-wrap align-items-center justify-content-center gap-3"><a class="link-secondary" href="/">Roteiros</a><a class="link-secondary" href="/categorias">Categorias</a><a class="link-secondary" href="/buscar">Buscar</a><a class="link-secondary" href="/sobre">Sobre</a><a class="link-secondary" href="/transparencia">Transparência</a><a class="link-secondary" href="/privacidade">Privacidade</a><a class="link-secondary" href="/feed.xml">RSS</a>${t.admin ? "" : `<button type="button" class="btn-link-footer link-secondary" data-open-consent="1">Gerenciar cookies</button>`}</div>
  </div>
</footer>
</body>
</html>`;
}

function buildAnalyticsConfig(env = {}, slug = "") {
  const provider = resolveAnalyticsProvider(env);
  const cfToken = String(env?.CF_BEACON_TOKEN || CF_BEACON_TOKEN || "").trim();
  const plausibleDomain = String(env?.PLAUSIBLE_DOMAIN || "").trim();
  const gaId = String(env?.GA4_MEASUREMENT_ID || "").trim();
  const wlActive = Boolean(String(env?.TRAVELPAYOUTS_WHITELABEL_URL || "").trim());

  let headTags = "";
  if (provider === "cf" && cfToken) {
    headTags = `<script defer src="https://static.cloudflareinsights.com/beacon.min.js" data-cf-beacon="${esc(JSON.stringify({ token: cfToken }))}"></script>`;
  } else if (provider === "plausible" && plausibleDomain) {
    headTags = `<script defer data-domain="${esc(plausibleDomain)}" src="https://plausible.io/js/script.js"></script>`;
  }

  const gaEnabled = provider === "ga4" && Boolean(gaId);
  const consentLabel = gaEnabled
    ? "Usamos medição opcional (GA4) e script de links de parceiros para manter o blog gratuito. Aceita ativar cookies e análise?"
    : "Usamos script opcional de parceiros após o seu aceite (LGPD). Aceita ativar?";
  const bodyHtml = `<div id="lgpd-consent" class="consent-bar" role="dialog" aria-label="Preferências de privacidade" hidden>
  <p class="small mb-2">${consentLabel}</p>
  <div class="d-flex gap-2">
    <button type="button" class="btn btn-sm btn-primary" id="lgpd-accept">Aceitar</button>
    <button type="button" class="btn btn-sm btn-outline-secondary" id="lgpd-decline">Recusar</button>
  </div>
</div>`;

  const gaLoader = gaEnabled
    ? `var gid=${JSON.stringify(gaId)};function loadGa(){try{window["ga-disable-"+gid]=false}catch(e){}if(window.__gaLoaded)return;window.__gaLoaded=1;window.dataLayer=window.dataLayer||[];window.gtag=function(){window.dataLayer.push(arguments)};window.gtag("js",new Date());window.gtag("config",gid,{anonymize_ip:true,send_page_view:true});var s=document.createElement("script");s.async=true;s.src="https://www.googletagmanager.com/gtag/js?id="+encodeURIComponent(gid);document.head.appendChild(s)}`
    : `var gid="";function loadGa(){}`;

  const readyHelper = `function ready(fn){if(document.readyState==="loading"){document.addEventListener("DOMContentLoaded",fn,{once:true})}else{fn()}}`;

  const consentInit = `var ck="tp-consent";${gaLoader}function getConsent(){try{return localStorage.getItem(ck)}catch(e){return null}}function showConsent(){var b=document.getElementById("lgpd-consent");if(b){b.hidden=false;var a=document.getElementById("lgpd-accept");if(a&&a.focus)a.focus()}}var st0=getConsent();if(st0==="granted"){loadGa()}ready(function(){var b=document.getElementById("lgpd-consent"),a=document.getElementById("lgpd-accept"),d=document.getElementById("lgpd-decline");if(a)a.onclick=function(){try{localStorage.setItem(ck,"granted")}catch(e){}if(b)b.hidden=true;loadGa();try{window.dispatchEvent(new Event("tp:consent-granted"))}catch(e){}};if(d)d.onclick=function(){try{localStorage.setItem(ck,"denied")}catch(e){}if(gid){try{window["ga-disable-"+gid]=true}catch(e){}}if(b)b.hidden=true};var st=getConsent();if(st!=="granted"&&st!=="denied"&&b){b.hidden=false}document.addEventListener("click",function(e){var t=e.target&&e.target.closest?e.target.closest("[data-open-consent]"):null;if(t){e.preventDefault();showConsent()}})});`;

  const wlInit = wlActive
    ? `ready(function(){function mountWl(el){if(!el||el.dataset.wlLoaded)return;var src=el.dataset.wlSrc;if(!src)return;el.dataset.wlLoaded="1";var fr=document.createElement("iframe");fr.src=src;fr.loading="lazy";fr.width="100%";fr.height="280";fr.style.cssText="border:0;border-radius:12px;margin-top:8px";fr.title="Buscador de viagens";el.appendChild(fr)}var wls=document.querySelectorAll("[data-wl-src]");if(wls.length){if("IntersectionObserver" in window){var io=new IntersectionObserver(function(es){es.forEach(function(en){if(en.isIntersecting){mountWl(en.target);io.unobserve(en.target)}})},{rootMargin:"200px"});wls.forEach(function(el){io.observe(el)})}else{wls.forEach(mountWl)}}});`
    : "";

  const uxInit = `ready(function(){var topBtn=document.getElementById("back-to-top");if(topBtn){window.addEventListener("scroll",function(){topBtn.hidden=window.scrollY<360},{passive:true});topBtn.onclick=function(){window.scrollTo({top:0,behavior:"smooth"})}}document.addEventListener("click",function(e){var cb=e.target&&e.target.closest?e.target.closest("[data-copy-url]"):null;if(cb){var u=cb.dataset.copyUrl||window.location.href;if(navigator.clipboard&&navigator.clipboard.writeText){navigator.clipboard.writeText(u).then(function(){cb.textContent="Link copiado!"}).catch(function(){})}}});if("IntersectionObserver" in window){var hs=document.querySelectorAll(".content h2[id]");if(hs.length){var tocObs=new IntersectionObserver(function(es){es.forEach(function(en){if(en.isIntersecting){document.querySelectorAll(".toc a").forEach(function(lk){lk.classList.toggle("toc-active",lk.getAttribute("href")==="#"+en.target.id)})}})},{rootMargin:"-20% 0px -65% 0px"});hs.forEach(function(h){tocObs.observe(h)})}}});`;

  const trackInit = `var pSlug=${JSON.stringify(String(slug || ""))};function emit(ev,props){try{if(typeof window.plausible==="function")window.plausible(ev,{props:props});var ok=false;try{ok=localStorage.getItem("tp-consent")==="granted"}catch(e){}if(ok&&typeof window.gtag==="function")window.gtag("event",ev,props)}catch(e){}}document.addEventListener("click",function(e){var a=e.target&&e.target.closest?e.target.closest("[data-aff-program]"):null;if(a)emit("affiliate_click",{program:a.dataset.affProgram||"",position:a.dataset.affPos||"",post:pSlug})});document.addEventListener("submit",function(e){var f=e.target;if(!f||!f.matches)return;if(f.matches("[data-track-search]"))emit("site_search",{post:pSlug});if(f.matches("[data-track-newsletter]"))emit("newsletter_signup",{post:pSlug})});`;

  const runtimeScript = `(function(){${readyHelper}${trackInit}${consentInit}${wlInit}${uxInit}})();`;
  return { headTags, bodyHtml, runtimeScript };
}

async function renderHtmlResponse(t, env = {}, extraHeaders = {}, status = 200) {
  const driveInline = t.admin ? "" : getDriveInline(env);
  const themeInline = t.admin ? "" : THEME_INLINE;
  const analytics = t.admin ? { headTags: "", bodyHtml: "", runtimeScript: "" } : buildAnalyticsConfig(env, t.post?.slug || "");
  const inlineScripts = [driveInline, themeInline, analytics.runtimeScript].filter(Boolean);
  const gscToken = env?.GOOGLE_SITE_VERIFICATION !== undefined
    ? String(env.GOOGLE_SITE_VERIFICATION).trim()
    : GOOGLE_SITE_VERIFICATION;
  const html = page({
    ...t,
    gscToken,
    driveInline,
    themeInline,
    analyticsHead: analytics.headTags,
    analyticsRuntime: analytics.runtimeScript,
    consentBar: analytics.bodyHtml,
  });
  const headers = await buildSecurityHeaders(
    env,
    { "Content-Type": "text/html; charset=utf-8", ...extraHeaders },
    inlineScripts
  );
  return new Response(html, { status, headers });
}

// ---------- JSON-LD ----------

function blogJsonLd(origin = SITE_ORIGIN) {
  return JSON.stringify({
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": "WebSite",
        "@id": `${origin}/#website`,
        "url": `${origin}/`,
        "name": "Blog Turismo",
        "alternateName": ["BlogTurismo", "Blog Turismo Brasil"],
        "description": DEFAULT_DESC,
        "inLanguage": "pt-BR",
        "publisher": {
          "@type": "Organization",
          "name": "Blog Turismo",
          "url": `${origin}/`
        }
      },
      {
        "@type": "Blog",
        "@id": `${origin}/#blog`,
        "url": `${origin}/`,
        "name": "Blog Turismo",
        "description": DEFAULT_DESC,
        "inLanguage": "pt-BR",
        "isPartOf": { "@id": `${origin}/#website` }
      }
    ]
  });
}

function extractFaqJsonLd(content) {
  if (!content) return null;
  const faqMatch = content.match(/##\s+(?:Perguntas\s+Frequentes(?:\s*\(FAQ\))?|FAQ)[\s\S]*?(?=\n##\s+|\n---|$)/i);
  if (!faqMatch) return null;
  const section = faqMatch[0];
  const items = [];
  const regex = /(?:###|\*\*)\s*(?:\d+[\.\)]\s*)?([^\n?*#]+\?)\s*(?:\*\*)?\n+([\s\S]*?)(?=(?:\n+(?:###|\*\*)\s*(?:\d+[\.\)]\s*)?[^\n?*#]+\?|\n##\s+|$))/g;
  let m;
  while ((m = regex.exec(section)) !== null && items.length < 10) {
    const question = m[1].replace(/[*#_]/g, "").trim();
    const answer = m[2].replace(/[*#_\[\]]/g, "").replace(/\n+/g, " ").trim();
    if (question.length > 5 && answer.length > 5) {
      items.push({
        "@type": "Question",
        "name": question,
        "acceptedAnswer": {
          "@type": "Answer",
          "text": answer,
        },
      });
    }
  }
  if (!items.length) return null;
  return {
    "@type": "FAQPage",
    "mainEntity": items,
  };
}

function postJsonLd(a, origin = SITE_ORIGIN) {
  const breadcrumbItems = [
    {
      "@type": "ListItem",
      "position": 1,
      "name": "Início",
      "item": `${origin}/`,
    },
  ];

  if (Array.isArray(a.tags) && a.tags.length > 0) {
    const mainTag = String(a.tags[0]).trim();
    if (mainTag) {
      breadcrumbItems.push({
        "@type": "ListItem",
        "position": 2,
        "name": mainTag,
        "item": `${origin}/tag/${encodeURIComponent(mainTag.toLowerCase())}/`,
      });
      breadcrumbItems.push({
        "@type": "ListItem",
        "position": 3,
        "name": a.title,
        "item": `${origin}/post/${a.slug}/`,
      });
    } else {
      breadcrumbItems.push({
        "@type": "ListItem",
        "position": 2,
        "name": a.title,
        "item": `${origin}/post/${a.slug}/`,
      });
    }
  } else {
    breadcrumbItems.push({
      "@type": "ListItem",
      "position": 2,
      "name": a.title,
      "item": `${origin}/post/${a.slug}/`,
    });
  }

  const graph = [
    {
      "@type": "BreadcrumbList",
      "itemListElement": breadcrumbItems,
    },
    {
      "@type": "BlogPosting",
      "headline": a.title,
      "description": a.summary || a.meta_description,
      "image": a.cover_image ? cleanImageUrl(a.cover_image) : undefined,
      "datePublished": a.published_at,
      "dateModified": a.updated_at || a.published_at,
      "inLanguage": "pt-BR",
      "wordCount": a.content ? a.content.split(/\s+/).length : undefined,
      "keywords": (a.tags || []).map((tag) => String(tag).trim()).filter(Boolean).join(", ") || undefined,
      "mainEntityOfPage": { "@type": "WebPage", "@id": `${origin}/post/${a.slug}/` },
      "author": {
        "@type": "Organization",
        "name": "Blog Turismo",
        "url": `${origin}/`,
      },
      "publisher": {
        "@type": "Organization",
        "name": "Blog Turismo",
        "logo": { "@type": "ImageObject", "url": `${origin}/favicon.svg` }
      }
    }
  ];

  const faqLd = extractFaqJsonLd(a.content);
  if (faqLd) {
    graph.push(faqLd);
  }

  return JSON.stringify({
    "@context": "https://schema.org",
    "@graph": graph,
  });
}

// ---------- Acesso à API ----------

async function fetchWithRetry(url, options = {}, retries = 2) {
  for (let i = 0; i <= retries; i++) {
    try {
      const res = await fetch(url, options);
      if ([502, 503, 504].includes(res.status) && i < retries) {
        await new Promise((r) => setTimeout(r, 500 * (i + 1)));
        continue;
      }
      return res;
    } catch (err) {
      if (i < retries) {
        await new Promise((r) => setTimeout(r, 500 * (i + 1)));
        continue;
      }
      throw err;
    }
  }
}

async function fetchPosts(limit = 30, offset = 0, extraParams = {}) {
  const qs = new URLSearchParams({ status: "published", limit: String(limit), offset: String(offset) });
  for (const [k, v] of Object.entries(extraParams || {})) {
    if (v !== undefined && v !== null && String(v).trim() !== "") {
      qs.set(k, String(v).trim());
    }
  }
  const u = `${API_BASE_URL}/posts?${qs.toString()}`;
  const res = await fetchWithRetry(u, { headers: { Accept: "application/json" } });
  if (!res.ok) throw new Error("API " + res.status);
  return res.json();
}

async function fetchCategories() {
  try {
    const res = await fetchWithRetry(`${API_BASE_URL}/categories`, { headers: { Accept: "application/json" } });
    if (!res.ok) return [];
    const data = await res.json();
    return Array.isArray(data) ? data : [];
  } catch {
    return [];
  }
}

async function fetchAllPosts() {
  const all = [];
  let offset = 0;
  while (true) {
    const batch = await fetchPosts(200, offset, { compact: "true" });
    all.push(...batch);
    if (batch.length < 200) break;
    offset += batch.length;
  }
  return all;
}

async function fetchPost(slug) {
  const u = `${API_BASE_URL}/posts/${encodeURIComponent(slug)}`;
  const res = await fetchWithRetry(u, { headers: { Accept: "application/json" } });
  if (!res.ok) {
    if ([502, 503, 504].includes(res.status)) {
      throw new Error("API Cold Start: " + res.status);
    }
    return null;
  }
  const canonicalSlug = res.headers && typeof res.headers.get === "function" ? res.headers.get("X-Canonical-Slug") : null;
  const data = await res.json();
  if (canonicalSlug && canonicalSlug !== slug) {
    return { redirect: canonicalSlug };
  }
  if (data && data.slug && data.slug !== slug) {
    return { redirect: data.slug };
  }
  return data;
}

async function apiCall(path, { method = "GET", token, body } = {}) {
  const headers = { Accept: "application/json" };
  if (token) headers.Authorization = `Bearer ${token}`;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  return fetch(API_BASE_URL + path, {
    method,
    headers,
    ...(body !== undefined ? { body: JSON.stringify(body) } : {}),
  });
}

// ---------- Sessão admin (cookie HttpOnly à prova das rotas /admin) ----------

function readCookie(request, name) {
  const header = request.headers && typeof request.headers.get === "function"
    ? request.headers.get("Cookie")
    : "";
  for (const part of String(header || "").split(";")) {
    const i = part.indexOf("=");
    if (i === -1) continue;
    if (part.slice(0, i).trim() === name) {
      const value = part.slice(i + 1).trim();
      try {
        return decodeURIComponent(value);
      } catch {
        return value;
      }
    }
  }
  return null;
}

function tokenExpired(token) {
  const i = token.indexOf(".");
  if (i <= 0) return true;
  const exp = Number(token.slice(0, i));
  return !Number.isFinite(exp) || exp * 1000 < Date.now();
}

function adminRedirect(location, setCookie) {
  const headers = { Location: location };
  if (setCookie) headers["Set-Cookie"] = setCookie;
  return new Response(null, { status: 302, headers });
}

function adminSessionCookie(token, maxAge) {
  return `admin_token=${encodeURIComponent(token)}; Path=${ADMIN_ROOT}; HttpOnly; SameSite=Lax; Secure; Max-Age=${Math.max(0, Math.floor(maxAge))}`;
}

function clearAdminCookie() {
  return `admin_token=; Path=${ADMIN_ROOT}; HttpOnly; SameSite=Lax; Secure; Max-Age=0`;
}

async function adminPosts(status, token) {
  try {
    const res = await apiCall(`/posts?status=${status}&limit=50&compact=true`, { token });
    if (!res.ok) return [];
    const data = await res.json();
    return Array.isArray(data) ? data : [];
  } catch {
    return [];
  }
}

// ---------- Site público ----------

function slugTag(t) {
  return encodeURIComponent(String(t).toLowerCase().replace(/\s+/g, "-"));
}

function formatTagLabel(tag) {
  const s = String(tag || "").trim();
  if (!s) return "";
  return s.replace(/(^|\s)\S/g, (c) => c.toUpperCase());
}

function categoryDestinationBadge(post, badgeClass = "text-bg-secondary") {
  const cat = post && post.category && post.category.name ? String(post.category.name).trim() : "";
  const firstTag = Array.isArray(post?.tags) && post.tags.length ? formatTagLabel(post.tags[0]) : "";
  const parts = [];
  if (firstTag) parts.push(firstTag);
  if (cat && cat.toLowerCase() !== firstTag.toLowerCase()) parts.push(cat);
  const label = parts.length ? parts.join(" · ") : "Roteiros";
  return `<span class="badge rounded-pill ${badgeClass}">${esc(label)}</span>`;
}

function cardsHtml(posts) {
  return posts.map((p) => {
    const img = p.cover_image
      ? `<a class="d-block ratio ratio-16x9" href="/post/${esc(p.slug)}/" tabindex="-1" aria-hidden="true"><img class="cover-img object-fit-cover w-100" width="960" height="540" loading="lazy" decoding="async"${imgSrcsetAttr(p.cover_image)} src="${esc(thumb(cleanImageUrl(p.cover_image)))}" alt="" role="presentation" /></a>`
      : "";
    const rel = categoryDestinationBadge(p);
    const dateFmt = formatDatePt(p.published_at);
    const date = dateFmt ? `<time datetime="${esc(p.published_at)}">${dateFmt}</time>` : "";
    return `<article class="col-md-6 col-lg-4">
      <div class="card post-card h-100 border-0 shadow-sm">
        ${img}
        <div class="card-body d-flex flex-column">
          ${rel ? `<div class="mb-2">${rel}</div>` : ""}
          <h2 class="h5 card-title mb-2"><a class="text-decoration-none link-body-emphasis" href="/post/${esc(p.slug)}/">${esc(p.title)}</a></h2>
          <p class="card-text text-body-secondary flex-grow-1 small mb-3">${esc(p.summary || "")}</p>
          <div class="card-meta-footer small text-body-secondary">
            <span>${date}</span>
            <a class="btn btn-sm btn-outline-primary" href="/post/${esc(p.slug)}/">Ler artigo completo →</a>
          </div>
        </div>
      </div>
    </article>`;
  }).join("") || `<div class="col-12"><p class="text-body-secondary mb-0">Nenhum artigo publicado ainda.</p></div>`;
}

function heroHtml(p) {
  const dateFmt = formatDatePt(p.published_at);
  const date = dateFmt ? `<time datetime="${esc(p.published_at)}">${dateFmt}</time>` : "";
  return `<article class="card hero border-0 shadow-sm mb-5 overflow-hidden">
  <div class="row g-0">
    <div class="col-md-6 overflow-hidden">
      <a class="d-block h-100" href="/post/${esc(p.slug)}/" tabindex="-1" aria-hidden="true"><img class="cover-img object-fit-cover w-100 h-100" width="1200" height="675" loading="eager" fetchpriority="high" decoding="async"${imgSrcsetAttr(p.cover_image)} src="${esc(thumb(cleanImageUrl(p.cover_image)))}" alt="" role="presentation" /></a>
    </div>
    <div class="col-md-6 d-flex flex-column justify-content-center p-4 p-md-5">
      <div class="d-flex flex-wrap align-items-center gap-2 mb-3">
        ${categoryDestinationBadge(p, "text-bg-primary")}
        ${date ? `<span class="small text-body-secondary">· ${date}</span>` : ""}
      </div>
      <h2 class="card-title h1 mb-3"><a class="text-decoration-none link-body-emphasis" href="/post/${esc(p.slug)}/">${esc(p.title)}</a></h2>
      <p class="card-text text-body-secondary mb-4">${esc(p.summary || "")}</p>
      <a class="btn btn-dark align-self-start" href="/post/${esc(p.slug)}/">Ler artigo completo →</a>
    </div>
  </div>
</article>`;
}

const HOME_PAGE_SIZE = 5;

async function home(request, origin, pageNum = 1, env = {}) {
  const p = Math.max(1, pageNum | 0);
  const posts = (async () => {
    try {
      return await fetchPosts(50, (p - 1) * HOME_PAGE_SIZE, { compact: "true" });
    } catch (e) {
      // Fallback: ainda renderiza a página mas com aviso
      return [];
    }
  })();
  const all = await posts;
  const list = all.slice(0, HOME_PAGE_SIZE);
  // Contagem exata só quando o fetch não satura (limit 50); se saturar, mostra a
  // página sem número, pois o total é desconhecido. ponytail: single-request pagination.
  const exact = all.length < 50;
  const remaining = exact ? Math.max(0, all.length - HOME_PAGE_SIZE) : null;
  const nextHref = `${origin}/page/${p + 1}/`;
  const nav = [];
  if (p > 1) {
    nav.push(`<a class="btn btn-outline-primary" href="${origin}/page/${p - 1}/" rel="prev">Posts anteriores</a>`);
  }
  if ((exact && remaining > 0) || all.length === 50) {
    nav.push(`<a class="btn btn-primary" href="${esc(nextHref)}" rel="next">Ver mais posts${exact && remaining > 0 ? ` (${remaining} restantes)` : ""}</a>`);
  }
  let hero = "";
  let grid = list;
  let heroImage = "";
  if (p === 1 && list[0] && list[0].cover_image) {
    heroImage = thumb(cleanImageUrl(list[0].cover_image));
    hero = heroHtml(list[0]);
    grid = list.slice(1, HOME_PAGE_SIZE);
  }
  const body = `<h1 class="visually-hidden">Últimos artigos</h1>
${hero}
${list.length ? `<div class="d-flex align-items-center mb-3">
  <h2 class="h6 text-uppercase text-body-secondary section-kicker mb-0">Artigos recentes</h2>
</div>
<div class="row g-4 post-grid">${cardsHtml(grid)}</div>
${nav.length ? `<nav class="d-flex gap-2 justify-content-center mt-5" aria-label="Paginação">${nav.join("")}</nav>` : ""}` : `<p>Nenhum artigo publicado ainda.</p>`}`;
  return renderHtmlResponse(
    {
      type: "website",
      title: p === 1 ? DEFAULT_TITLE : `Pág. ${p} — ${DEFAULT_TITLE}`,
      desc: DEFAULT_DESC,
      canonical: p === 1 ? origin + "/" : `${origin}/page/${p}/`,
      origin,
      image: heroImage,
      body,
      jsonld: blogJsonLd(origin),
    },
    env,
    PUB_CACHE
  );
}

const AMAZON_TAG = "blogturismo20-20";

// Afiliados de viagem opcionais (deixe vazio para ocultar).
// Exportado para testes injetarem IDs temporários caso configurados.
export const TRAVEL_AFFILIATES = { travelpayouts: "", booking: "" };

function legalPage(origin, path, title, desc, body, env = {}) {
  return renderHtmlResponse(
    {
      type: "website",
      title,
      desc,
      canonical: origin + path,
      origin,
      body,
    },
    env,
    POST_CACHE
  );
}

function sobrePage(origin, env = {}) {
  const body = `<h1>Sobre o Blog Turismo</h1>
<p>O <strong>Blog Turismo</strong> publica todos os dias roteiros, dicas e guias de destinos para quem gosta de viajar — com foco em lugares do Brasil e do mundo que valem a viagem.</p>
<p>Os textos são produzidos com apoio de ferramentas automatizadas de escrita e organizados por <strong>Lucas</strong>, que mantém o projeto, cuida dos temas e revisa o que vai ao ar. Nosso objetivo é informar de forma direta e útil, sem enrolação.</p>
<p>Quando indicamos produtos ou serviços, deixamos claro: alguns links são de afiliado e podem gerar uma pequena comissão para o blog, sem custo extra para você. Saiba mais em <a href="/transparencia">Transparência e Afiliados</a>.</p>
<h2>Como o conteúdo é organizado</h2>
<p>Cada artigo traz um roteiro ou destino com dicas práticas de quando ir, o que fazer e o que levar. A frequência de publicação é diária.</p>`;
  return legalPage(origin, "/sobre", `Sobre — ${DEFAULT_TITLE}`, "Quem faz o Blog Turismo e como o conteúdo é produzido.", body, env);
}

function privacidadePage(origin, env = {}) {
  const body = `<h1>Política de Privacidade</h1>
<p>Esta política explica como o Blog Turismo trata informações dos visitantes, em linha com a Lei Geral de Proteção de Dados (LGPD).</p>
<h2>Cookies</h2>
<p>Este site não usa cookies próprios de rastreamento nem de publicidade por padrão, e não identifica visitantes. O único cookie próprio essencial é o de sessão do painel administrativo (restrito à equipe).</p>
<p>Para monetizar links de parceiros, carregamos um script da Travelpayouts uma única vez após consentimento LGPD do visitante. Ao clicar em um link de parceiro, o site de destino pode gravar cookies de atribuição conforme as políticas dele.</p>
<h2>Análises e consentimento (LGPD)</h2>
<p>Por padrão, podemos usar estatísticas agregadas e sem cookies (Cloudflare Web Analytics ou Plausible). Tanto o script da Travelpayouts quanto análises opcionais com cookies (como GA4) aguardam o aceite explícito no aviso de privacidade antes do carregamento.</p>
<p><button type="button" class="btn btn-sm btn-outline-primary" data-open-consent="1">Gerenciar cookies</button></p>
<h2>Links de afiliado</h2>
<p>Alguns links levam a lojas e serviços parceiros (como Amazon e parceiros Travelpayouts). Ao comprar ou reservar por eles, o blog pode receber uma comissão <strong>sem nenhum custo adicional para você</strong>. Como associado da Amazon, ganho com compras qualificadas.</p>
<h2>Seus direitos (LGPD)</h2>
<p>Como não coletamos dados pessoais identificáveis por padrão, normalmente não há dados a excluir.</p>
<p>Última atualização: ${new Date().toISOString().slice(0, 10)}.</p>`;
  return legalPage(origin, "/privacidade", `Privacidade — ${DEFAULT_TITLE}`, "Como o Blog Turismo trata cookies, análises e links de afiliado.", body, env);
}

function transparenciaPage(origin, env = {}) {
  const body = `<h1>Transparência e Divulgação de Afiliados</h1>
<p>O <strong>Blog Turismo</strong> é mantido de forma independente e gratuita para o leitor. Parte do conteúdo contém links de afiliados para parceiros de viagem e lojas confiáveis.</p>
<h2>Como funcionam os links</h2>
<p>Quando você clica em um link comercial identificado com <code>rel="sponsored nofollow noopener"</code> e conclui uma compra ou reserva no site do parceiro, o blog recebe uma comissão de indicação <strong>sem custo extra para você</strong>.</p>
<ul>
  <li><strong>Amazon:</strong> Como associado da Amazon, ganho com compras qualificadas.</li>
  <li><strong>Travelpayouts e parceiros de viagem:</strong> exibimos botões de reserva apenas para programas liberados na conta e com cobertura verificada para o destino do artigo.</li>
</ul>
<h2>Critério editorial</h2>
<p>Parceiros comerciais não alteram recomendações editoriais, roteiros ou avaliações. Preços, taxas e disponibilidade mostrados nos artigos possuem data de referência e podem mudar sem aviso no site de cada fornecedor.</p>
<p>Consulte também a nossa <a href="/privacidade">Política de Privacidade</a>.</p>`;
  return legalPage(origin, "/transparencia", `Transparência e Afiliados — ${DEFAULT_TITLE}`, "Como o Blog Turismo usa links de afiliados com transparência editorial.", body, env);
}

const KIT_ITEMS = [
  ["Sapatilha aquática de neoprene", "ideal para flutuação e trilhas com água", "sapato aquático neoprene"],
  ["Mochila de trilha", "leve e resistente para os passeios do dia", "mochila de trilha leve"],
  ["Capinha à prova d'água para celular", "fotos sem risco nas lagoas e cachoeiras", "capa celular à prova d'água"],
];

function amazonSearchLink(query) {
  return `https://www.amazon.com.br/s?k=${encodeURIComponent(query)}&tag=${AMAZON_TAG}`;
}

function kitHtml(post) {
  const aiKit = Array.isArray(post?.kit_recommendations) ? post.kit_recommendations : [];
  const kit = aiKit.length
    ? aiKit
    : KIT_ITEMS.map(([name, note, query]) => ({ name, note, query }));
  const items = kit
    .map((item, i) => {
      const url = amazonSearchLink(item.query || item.name);
      return `<div class="col-12 col-md-4 col-lg-12">
      <div class="card h-100 border-0 shadow-sm">
        <div class="card-body p-3">
          <span class="badge rounded-pill text-bg-primary mb-2" aria-hidden="true">${i + 1}</span>
          <h3 class="h6 mb-1"><a class="text-decoration-none link-body-emphasis" rel="sponsored nofollow noopener" data-tp-skip="1" data-aff-program="amazon" data-aff-pos="kit" href="${url}">${esc(item.name)}</a></h3>
          ${item.note ? `<p class="small text-body-secondary mb-2">${esc(item.note)}</p>` : ""}
          <a class="btn btn-sm btn-outline-primary w-100" rel="sponsored nofollow noopener" data-tp-skip="1" data-aff-program="amazon" data-aff-pos="kit" href="${url}">Ver na Amazon</a>
        </div>
      </div>
    </div>`;
    })
    .join("");
  return `<section class="kit mt-5" aria-label="Kit recomendado para essa viagem" data-tp-skip="1">
  <h2 class="h5 mb-1">Kit recomendado para essa viagem</h2>
  <p class="text-body-secondary small mb-3">Como associado da Amazon, ganho com compras qualificadas. Alguns links desta página são de afiliado da Amazon e geram comissão sem custo extra para você.</p>
  <div class="row g-2">${items}</div>
</section>`;
}

function parseStructuredMeta(post) {
  let raw = post && post.structured_meta;
  if (typeof raw === "string") {
    try { raw = raw.trim() ? JSON.parse(raw) : {}; } catch { raw = {}; }
  }
  return raw && typeof raw === "object" ? raw : {};
}

function quickSummaryHtml(post, firstAnchorId = "") {
  const sm = parseStructuredMeta(post);
  const items = [];
  if (sm.destination || sm.state) {
    items.push(["Destino", [sm.destination, sm.state].filter(Boolean).join(" · ")]);
  }
  if (sm.duration) items.push(["Duração", sm.duration]);
  if (sm.best_season) items.push(["Melhor época", sm.best_season]);
  if (Array.isArray(sm.bases) && sm.bases.length) items.push(["Bases", sm.bases.slice(0, 3).join(", ")]);
  if (sm.budget_estimate) {
    const dt = sm.budget_collected_at ? ` (coleta: ${sm.budget_collected_at})` : "";
    items.push(["Orçamento estimado", `${sm.budget_estimate}${dt} · valores podem variar`]);
  }
  if (typeof sm.needs_car === "boolean") {
    items.push(["Precisa de carro?", sm.needs_car ? "Recomendado" : "Opcional"]);
  }
  if (!items.length) return "";
  const grid = items
    .map(([k, v]) => `<div><div class="small text-body-secondary">${esc(k)}</div><div class="fw-semibold small">${esc(v)}</div></div>`)
    .join("");
  const cta = firstAnchorId
    ? `<a class="btn btn-sm btn-primary mt-3" href="#${esc(firstAnchorId)}">Ver roteiro passo a passo</a>`
    : "";
  return `<section class="quick-summary mb-4" aria-label="Resumo rápido da viagem" data-tp-skip="1">
  <h2 class="h6 text-uppercase text-body-secondary mb-3">Resumo rápido</h2>
  <div class="quick-summary-grid">${grid}</div>
  ${cta}
</section>`;
}

function authorBoxHtml(post) {
  const sm = parseStructuredMeta(post);
  const pubDate = formatDatePt(post.published_at);
  const updDate = formatDatePt(post.updated_at);
  const reviewer = String(sm.reviewer_name || "").trim();
  if (!pubDate && !updDate && !reviewer) return "";
  return `<section class="author-box mt-4" aria-label="Informações editoriais" data-tp-skip="1">
  <div class="small text-body-secondary d-flex flex-wrap gap-3">
    ${pubDate ? `<span>Publicado em ${esc(pubDate)}</span>` : ""}
    ${updDate ? `<span>Atualizado em ${esc(updDate)}</span>` : ""}
    ${reviewer ? `<span>Revisão: ${esc(reviewer)}</span>` : ""}
  </div>
</section>`;
}

function officialSourcesHtml(post) {
  const sm = parseStructuredMeta(post);
  const sources = Array.isArray(sm.official_sources) ? sm.official_sources.filter(Boolean) : [];
  if (!sources.length) return "";
  const list = sources
    .slice(0, 6)
    .map((s) => {
      const str = String(s).trim();
      if (/^https:\/\//i.test(str)) {
        return `<li><a href="${esc(str)}" target="_blank" rel="nofollow noopener">${esc(str)}</a></li>`;
      }
      return `<li>${esc(str)}</li>`;
    })
    .join("");
  return `<section class="mt-4 p-3 rounded-3" style="background:var(--bs-tertiary-bg);border:1px solid var(--bs-card-border-color);" aria-label="Fontes oficiais">
  <h2 class="h6 mb-2">Fontes oficiais de referência</h2>
  <ul class="small text-body-secondary mb-0">${list}</ul>
</section>`;
}

function scientificReferencesHtml(post) {
  const title = (post.title || "").toLowerCase();
  const tags = (post.tags || []).map((t) => String(t).toLowerCase());
  const text = `${title} ${tags.join(" ")}`;
  const isNature = /(trilha|montanha|altitude|ecoturismo|chapada|jalap|maranhenses|mergulho|noronha|floresta|amazonia|amazônia|pantanal|cachoeira|machu picchu|patag[oô]nia|c[aâ]nion)/.test(text);
  if (!isNature) return "";
  const refs = [];

  // 1. Alta Altitude e Montanha
  if (/(neblina|agulhas negras|altitude|montanhismo|andes|machu picchu)/.test(text)) {
    refs.push({
      title: "Wilderness Medical Society Clinical Practice Guidelines for the Prevention and Treatment of Acute Altitude Illness",
      journal: "Wilderness & Environmental Medicine",
      pmid: "31653558",
      url: "https://pubmed.ncbi.nlm.nih.gov/31653558/",
      note: "Diretrizes médicas sobre aclimatação progressiva, hidratação e prevenção do mal agudo de montanha."
    });
  }

  // 2. Trilhas, Clima Seco, Insolação e Esforço Físico
  if (/(chapada|jalap|seca|trilha|maranhenses)/.test(text)) {
    refs.push({
      title: "National Athletic Trainers' Association Position Statement: Fluid Replacement for the Physically Active & Exertional Heat Illnesses",
      journal: "Journal of Athletic Training",
      pmid: "28467140",
      url: "https://pubmed.ncbi.nlm.nih.gov/28467140/",
      note: "Consenso científico sobre reposição hídrica e prevenção de desidratação e estresse térmico em atividades físicas sob calor e baixa umidade."
    });
  }

  // 3. Mergulho e Ambientes Marinhos
  if (/(mergulho|noronha)/.test(text)) {
    refs.push({
      title: "Flying After Diving: Guidelines and Recommendations from Divers Alert Network (DAN)",
      journal: "Undersea & Hyperbaric Medicine",
      pmid: "15176541",
      url: "https://pubmed.ncbi.nlm.nih.gov/15176541/",
      note: "Recomendações internacionais sobre o intervalo mínimo de segurança entre mergulho e voos comerciais para evitar doença descompressiva."
    });
  }

  // 4. Ecoturismo Geral, Florestas e Destinos Silvestres
  refs.push({
    title: "CDC Yellow Book: Health Information for International Travel & Wilderness Travel Health",
    journal: "Centers for Disease Control and Prevention (CDC) / PubMed Bookshelf",
    pmid: "31393661",
    url: "https://pubmed.ncbi.nlm.nih.gov/31393661/",
    note: "Protocolos oficiais de vacinação, repelentes eficazes contra vetores silvestres e primeiros socorros em viagens."
  });

  const listItems = refs.map(r => `
    <li class="mb-3">
      <div class="fw-semibold text-body-emphasis">${esc(r.title)}</div>
      <div class="small text-body-secondary mb-1"><em>${esc(r.journal)}</em> · <a class="text-decoration-underline" href="${esc(r.url)}" target="_blank" rel="noopener noreferrer">PMID: ${esc(r.pmid)} (PubMed / NCBI)</a></div>
      <p class="small text-body-secondary mb-0">${esc(r.note)}</p>
    </li>
  `).join("");

  return `<section class="scientific-references mt-5 p-4 rounded-4" style="background:var(--bs-tertiary-bg);border:1px solid var(--bs-card-border-color);" aria-label="Fontes e Referências Científicas">
  <div class="d-flex align-items-center gap-2 mb-3">
    <span class="badge rounded-pill text-bg-primary">Evidência Científica</span>
    <h2 class="h5 mb-0">Fontes & Referências Consultadas (PubMed / CDC)</h2>
  </div>
  <p class="small text-body-secondary mb-3">Orientações de segurança e saúde em áreas naturais com base na literatura científica biomédica:</p>
  <ul class="list-unstyled mb-0">${listItems}</ul>
</section>`;
}

// Hospedagem comercial controlada por HOTEL_BOOKING_ENABLED em affiliates.js.
function travelHtml(post, env = {}) {
  return renderHotelBookingBlock(post, env);
}

function relatedHtml(post, extraPosts = []) {
  const seen = new Set([post?.slug]);
  const items = [];
  if (post && post.related_post && post.related_post.slug) {
    items.push(post.related_post);
    seen.add(post.related_post.slug);
  }
  for (const cand of extraPosts || []) {
    if (!cand || !cand.slug || seen.has(cand.slug)) continue;
    seen.add(cand.slug);
    items.push(cand);
    if (items.length >= 3) break;
  }
  if (!items.length) return "";
  const cards = items
    .map((r) => {
      const cover = r.cover_image
        ? `<img class="cover-img w-100" width="960" height="540" loading="lazy" decoding="async"${imgSrcsetAttr(r.cover_image)} src="${esc(thumb(cleanImageUrl(r.cover_image)))}" alt="" role="presentation" />`
        : "";
      return `<div class="col-md-4">
      <div class="card post-card h-100 border-0 shadow-sm overflow-hidden">
        ${cover}
        <div class="card-body d-flex flex-column">
          <h3 class="h6 mb-2"><a class="text-decoration-none link-body-emphasis" href="/post/${esc(r.slug)}/">${esc(r.title)}</a></h3>
          ${r.summary ? `<p class="card-text text-body-secondary small mb-3 flex-grow-1">${esc(r.summary)}</p>` : ""}
          <a class="btn btn-sm btn-outline-primary align-self-start" href="/post/${esc(r.slug)}/">Ler artigo completo</a>
        </div>
      </div>
    </div>`;
    })
    .join("");
  return `<section class="related mt-5" aria-label="Leia também">
  <h2 class="h4 mb-3">Leia também</h2>
  <div class="row g-3">${cards}</div>
</section>`;
}

function shareBarHtml(post, canonical, position = "bottom") {
  const shareText = encodeURIComponent(`${post.title} — Veja este roteiro: ${canonical}`);
  const waUrl = `https://api.whatsapp.com/send?text=${shareText}`;
  if (position === "top") {
    return `<div class="d-flex flex-wrap align-items-center gap-2 mb-4" data-tp-skip="1">
  <a class="btn btn-sm btn-whatsapp" target="_blank" rel="noopener noreferrer" href="${waUrl}">WhatsApp</a>
  <button type="button" class="btn btn-sm btn-outline-secondary" data-copy-url="${esc(canonical)}">Copiar link</button>
</div>`;
  }
  return `<div class="whatsapp-share mt-4 p-4 text-center" data-tp-skip="1">
  <p class="mb-2 fw-semibold">Gostou deste roteiro? Compartilhe com quem vai viajar com você!</p>
  <div class="d-flex flex-wrap justify-content-center gap-2">
    <a class="btn btn-whatsapp d-inline-flex align-items-center gap-2" target="_blank" rel="noopener noreferrer" href="${waUrl}">
      <svg width="20" height="20" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M.057 24l1.687-6.163c-1.041-1.804-1.588-3.849-1.587-5.946.003-6.556 5.338-11.891 11.893-11.891 3.181.001 6.167 1.24 8.413 3.488 2.245 2.248 3.481 5.236 3.48 8.414-.003 6.557-5.338 11.892-11.893 11.892-1.99-.001-3.951-.5-5.688-1.448l-6.305 1.654zm6.597-3.807c1.676.995 3.276 1.591 5.392 1.592 5.448 0 9.886-4.434 9.889-9.885.002-5.462-4.415-9.89-9.881-9.892-5.452 0-9.887 4.434-9.889 9.884-.001 2.225.651 3.891 1.746 5.634l-.999 3.648 3.742-.981z"/></svg>
      Compartilhar no WhatsApp
    </a>
    <button type="button" class="btn btn-outline-secondary" data-copy-url="${esc(canonical)}">Copiar link</button>
  </div>
</div>`;
}

function newsletterBoxHtml(slug = "", nlStatus = "") {
  const alert = nlStatus === "ok"
    ? `<div class="alert alert-success small mb-3" role="status">Inscrição confirmada! Obrigado por assinar.</div>`
    : nlStatus === "erro"
      ? `<div class="alert alert-danger small mb-3" role="alert">Informe um e-mail válido e marque o aceite LGPD.</div>`
      : "";
  return `<section class="newsletter-box mt-4" aria-label="Newsletter e checklist de viagem" data-tp-skip="1">
  <h2 class="h5 mb-2">Receba roteiros e checklist gratuito de viagem</h2>
  <ul class="small text-body-secondary mb-3">
    <li>Checklist prático antes do embarque (documentos, clima e bagagem).</li>
    <li>Novos guias de destinos sem spam.</li>
  </ul>
  ${alert}
  <form method="post" action="/newsletter" data-track-newsletter="1">
    <input type="hidden" name="source_slug" value="${esc(slug)}">
    <div class="d-flex flex-wrap gap-2 mb-2">
      <label class="visually-hidden" for="nl-email-${esc(slug || "home")}">Seu e-mail</label>
      <input id="nl-email-${esc(slug || "home")}" class="form-control" style="max-width:340px" type="email" name="email" placeholder="seuemail@exemplo.com" required>
      <button class="btn btn-primary" type="submit">Receber checklist</button>
    </div>
    <label class="d-flex align-items-center gap-2 small text-body-secondary">
      <input class="form-check-input" type="checkbox" name="consent_lgpd" value="1" required>
      <span>Aceito receber novidades do Blog Turismo conforme a <a href="/privacidade">Política de Privacidade (LGPD)</a>.</span>
    </label>
  </form>
</section>`;
}

async function postPage(request, origin, slug, env = {}) {
  const reqUrl = new URL(request.url);
  const resData = await fetchPost(slug);
  if (!resData) {
    return new Response("Artigo não encontrado", {
      status: 404,
      statusText: "Not Found",
      headers: secured({ "Content-Type": "text/plain; charset=utf-8" }),
    });
  }
  if (resData.redirect) {
    return new Response(null, {
      status: 301,
      headers: { Location: `${origin}/post/${encodeURIComponent(resData.redirect)}/` },
    });
  }
  const post = resData;
  let extraRelated = [];
  try {
    extraRelated = await fetchPosts(6, 0, { compact: "true" });
  } catch {
    extraRelated = [];
  }
  const title = post.meta_title || post.title || DEFAULT_TITLE;
  const desc = post.meta_description || post.summary || DEFAULT_DESC;
  const ogTitle = post.title;
  const canonical = `${origin}/post/${esc(post.slug)}/`;
  const dateFmt = formatDatePt(post.published_at);
  const date = dateFmt ? `<time datetime="${esc(post.published_at)}">${dateFmt}</time>` : "";
  const readTime = post.content
    ? Math.max(1, Math.round(post.content.split(/\s+/).length / 200))
    : null;
  const tags = categoryDestinationBadge(post);
  const toc = [];
  const rawContent = mdToHtml(post.content, toc, post.title || "");
  const content = injectContextualAffiliates(rawContent, post, env);
  const wlSlot = renderWhiteLabelSlot(post, env);
  const summaryBooking = renderSummaryBookingBox(post, env);
  const kit = kitHtml(post);
  const tocList = toc.map((t) => `<li><a href="#${esc(t.id)}" class="text-decoration-none">${esc(t.text)}</a></li>`).join("");
  const tocMobileHtml = toc.length >= 2
    ? `<details class="card toc toc-mobile d-lg-none mb-4 p-3" data-tp-skip="1"><summary class="fw-semibold">Sumário do roteiro</summary><ol class="list-unstyled small mb-0 mt-2 d-grid gap-1">${tocList}</ol></details>`
    : "";
  const tocHtml = toc.length >= 2
    ? `<nav class="card toc border-0 shadow-sm toc-sticky p-3 d-none d-lg-block" aria-label="Neste artigo" data-tp-skip="1"><p class="small text-uppercase text-body-secondary mb-2">Neste artigo</p><ol class="list-unstyled small mb-0 d-grid gap-2">${tocList}</ol></nav>`
    : "";
  const sidebarHtml = `<aside class="col-lg-4"><div class="sidebar-sticky d-flex flex-column gap-3">${tocHtml}${kit}</div></aside>`;
  const meta = `<div class="d-flex flex-wrap align-items-center gap-2 text-body-secondary small mb-3">${tags ? `<span class="d-flex gap-2">${tags}</span>` : ""}${date ? `<span>${date}</span>` : ""}${readTime ? `<span>· ${readTime} min de leitura</span>` : ""}</div>`;
  const midCrumb = post.category && post.category.slug
    ? `<li class="breadcrumb-item"><a href="/categoria/${esc(post.category.slug)}/">${esc(post.category.name)}</a></li>`
    : (Array.isArray(post.tags) && post.tags[0]
      ? `<li class="breadcrumb-item"><a href="/destino/${esc(slugTag(post.tags[0]))}/">${esc(formatTagLabel(post.tags[0]))}</a></li>`
      : "");

  const cover = post.cover_image ? thumb(cleanImageUrl(post.cover_image)) : "";
  const body = `<nav aria-label="breadcrumb"><ol class="breadcrumb">
  <li class="breadcrumb-item"><a href="/">Início</a></li>
  ${midCrumb}
  <li class="breadcrumb-item active" aria-current="page">${esc(post.title)}</li>
</ol></nav>
<article class="post post-single">
  <div class="card border-0 shadow-sm overflow-hidden">
    ${cover ? `<img class="cover-img w-100 post-cover" width="1200" height="675" loading="eager" fetchpriority="high" decoding="async"${imgSrcsetAttr(post.cover_image)} src="${esc(cover)}" alt="${esc(post.title)}" />` : ""}
    <div class="card-body p-4 p-md-5">
      ${meta}
      <h1 class="h2 mb-4">${esc(post.title)}</h1>
      ${shareBarHtml(post, canonical, "top")}
      ${post.summary ? `<div class="post-summary-box text-body-secondary"><strong>Resumo:</strong> ${esc(post.summary)}</div>` : ""}
      ${quickSummaryHtml(post, toc[0]?.id || "")}
      ${tocMobileHtml}
      <div class="row g-4 layout">
        <div class="col-lg-8 content">${content}${wlSlot}${summaryBooking}${officialSourcesHtml(post)}${authorBoxHtml(post)}</div>
        ${sidebarHtml}
      </div>
      ${relatedHtml(post, extraRelated)}
      ${scientificReferencesHtml(post)}
      ${travelHtml(post, env)}
      ${shareBarHtml(post, canonical, "bottom")}
      ${newsletterBoxHtml(post.slug, reqUrl.searchParams.get("nl") || "")}
    </div>
  </div>
</article>`;
  return renderHtmlResponse(
    {
      type: "article",
      title,
      desc,
      ogTitle,
      canonical,
      origin,
      image: cover,
      post,
      body,
      jsonld: postJsonLd(post, origin),
    },
    env,
    POST_CACHE
  );
}

async function searchPage(request, origin, env = {}) {
  const reqUrl = new URL(request.url);
  const q = String(reqUrl.searchParams.get("q") || "").trim();
  let results = [];
  if (q) {
    try {
      results = await fetchPosts(30, 0, { compact: "true", q });
    } catch {
      results = [];
    }
  }
  const body = `<nav aria-label="breadcrumb"><ol class="breadcrumb">
  <li class="breadcrumb-item"><a href="/">Início</a></li>
  <li class="breadcrumb-item active" aria-current="page">Buscar</li>
</ol></nav>
<h1 class="h2 mb-3">Buscar roteiros e destinos</h1>
<form class="d-flex flex-wrap gap-2 mb-4" method="get" action="/buscar" data-track-search="1">
  <label class="visually-hidden" for="busca-q">Buscar destino ou tema</label>
  <input id="busca-q" class="form-control" style="max-width:420px" type="search" name="q" value="${esc(q)}" placeholder="Ex.: Gramado, Maceió, trilha, eSIM..." minlength="2">
  <button class="btn btn-primary" type="submit">Buscar</button>
</form>
${q ? `<p class="small text-body-secondary mb-3">${results.length} resultado(s) para <strong>${esc(q)}</strong></p><div class="row g-4 post-grid">${results.length ? cardsHtml(results) : `<div class="col-12"><p class="text-body-secondary mb-0">Nenhum roteiro encontrado para esta busca.</p></div>`}</div>` : `<p class="text-body-secondary">Digite o nome de uma cidade, estado ou estilo de viagem para filtrar o acervo.</p>`}`;
  return renderHtmlResponse(
    {
      type: "website",
      title: q ? `Busca: ${q} — ${DEFAULT_TITLE}` : `Buscar — ${DEFAULT_TITLE}`,
      desc: "Busque roteiros e guias práticos por destino ou tema.",
      canonical: `${origin}/buscar`,
      origin,
      robots: "noindex, follow",
      body,
      jsonld: blogJsonLd(origin),
    },
    env,
    PUB_CACHE
  );
}

async function categoriesPage(request, origin, catSlug = "", env = {}) {
  const categories = await fetchCategories();
  let posts = [];
  if (catSlug) {
    try {
      posts = await fetchPosts(30, 0, { compact: "true", category: catSlug });
    } catch {
      posts = [];
    }
  }
  const activeCat = categories.find((c) => c.slug === catSlug);
  const titleText = activeCat ? activeCat.name : "Categorias de viagem";
  const catPills = categories
    .map((c) => `<a class="btn btn-sm ${c.slug === catSlug ? "btn-primary" : "btn-outline-primary"}" href="/categoria/${esc(c.slug)}/">${esc(c.name)}</a>`)
    .join("");
  const body = `<nav aria-label="breadcrumb"><ol class="breadcrumb">
  <li class="breadcrumb-item"><a href="/">Início</a></li>
  ${activeCat ? `<li class="breadcrumb-item"><a href="/categorias">Categorias</a></li><li class="breadcrumb-item active" aria-current="page">${esc(activeCat.name)}</li>` : `<li class="breadcrumb-item active" aria-current="page">Categorias</li>`}
</ol></nav>
<h1 class="h2 mb-3">${esc(titleText)}</h1>
<div class="d-flex flex-wrap gap-2 mb-4">${catPills || `<span class="text-body-secondary small">Categorias em atualização.</span>`}</div>
${catSlug ? `<div class="row g-4 post-grid">${posts.length ? cardsHtml(posts) : `<div class="col-12"><p class="text-body-secondary mb-0">Nenhum artigo publicado nesta categoria.</p></div>`}</div>` : ""}`;
  const hasContent = catSlug ? posts.length > 0 : categories.length > 0;
  return renderHtmlResponse(
    {
      type: "website",
      title: `${titleText} — ${DEFAULT_TITLE}`,
      desc: `Explore roteiros organizados em ${titleText}.`,
      canonical: catSlug ? `${origin}/categoria/${esc(catSlug)}/` : `${origin}/categorias`,
      origin,
      robots: hasContent ? "index, follow" : "noindex, follow",
      body,
      jsonld: blogJsonLd(origin),
    },
    env,
    hasContent ? PUB_CACHE : { ...PUB_CACHE, "X-Robots-Tag": "noindex, follow" }
  );
}

async function destinationHubPage(request, origin, destSlug, env = {}) {
  const pretty = destSlug.replace(/-/g, " ");
  let posts = [];
  try {
    posts = await fetchPosts(50, 0, { compact: "true", tag: pretty });
    if (!posts.length) {
      posts = await fetchPosts(50, 0, { compact: "true" });
    }
  } catch {
    posts = [];
  }
  const norm = destSlug.toLowerCase();
  const filtered = posts.filter((p) => {
    const inTags = (p.tags || []).some((t) => slugTag(String(t)) === norm || String(t).toLowerCase() === norm.replace(/-/g, " "));
    const inSlug = String(p.slug || "").toLowerCase().includes(norm);
    return inTags || inSlug;
  });
  const prettyTitle = pretty.charAt(0).toUpperCase() + pretty.slice(1);
  const body = `<nav aria-label="breadcrumb"><ol class="breadcrumb">
  <li class="breadcrumb-item"><a href="/">Início</a></li>
  <li class="breadcrumb-item active" aria-current="page">Destino: ${esc(prettyTitle)}</li>
</ol></nav>
<div class="d-flex flex-wrap align-items-center gap-2 mb-4">
  <span class="badge rounded-pill text-bg-primary">Hub de destino</span>
  <h1 class="h2 mb-0">Guia e roteiros: ${esc(prettyTitle)}</h1>
</div>
<div class="row g-4 post-grid">${filtered.length ? cardsHtml(filtered) : `<div class="col-12"><p class="text-body-secondary mb-0">Nenhum roteiro publicado para este destino ainda.</p></div>`}</div>`;
  return renderHtmlResponse(
    {
      type: "website",
      title: `Destino: ${prettyTitle} — ${DEFAULT_TITLE}`,
      desc: `Roteiros e guias práticos sobre ${prettyTitle}.`,
      canonical: filtered.length ? `${origin}/tag/${esc(slugTag(pretty))}/` : `${origin}/destino/${esc(slugTag(pretty))}/`,
      origin,
      robots: "noindex, follow",
      body,
      jsonld: blogJsonLd(origin),
    },
    env,
    { ...PUB_CACHE, "X-Robots-Tag": "noindex, follow" }
  );
}

async function newsletterAction(request, origin) {
  const fd = await request.formData();
  const email = String(fd.get("email") || "").trim();
  const consent = Boolean(fd.get("consent_lgpd"));
  const sourceSlug = String(fd.get("source_slug") || "").trim();
  const backPath = sourceSlug ? `/post/${encodeURIComponent(sourceSlug)}/` : "/";
  if (!consent || !email.includes("@")) {
    return new Response(null, { status: 302, headers: { Location: `${origin}${backPath}?nl=erro` } });
  }
  try {
    const res = await apiCall("/newsletter/subscribe", {
      method: "POST",
      body: { email, consent_lgpd: true, source_slug: sourceSlug },
    });
    const statusParam = res.ok ? "ok" : "erro";
    return new Response(null, { status: 302, headers: { Location: `${origin}${backPath}?nl=${statusParam}` } });
  } catch {
    return new Response(null, { status: 302, headers: { Location: `${origin}${backPath}?nl=erro` } });
  }
}

async function tagPage(request, origin, tag, env = {}) {
  const pretty = tag.replace(/-/g, " ");
  const lower = pretty.toLowerCase();
  const rawLower = tag.toLowerCase();
  let posts = [];
  try {
    posts = await fetchPosts(50, 0, { compact: "true", tag: pretty });
  } catch (e) {
    // Fallback: página renderizada mesmo sem API
  }
  const filtered = posts.filter((p) =>
    (p.tags || []).some((t) => {
      const tl = String(t).toLowerCase();
      return tl === lower || tl === rawLower || slugTag(tl) === rawLower;
    })
  );
  const prettyTitle = pretty.charAt(0).toUpperCase() + pretty.slice(1);
  const desc = `Artigos sobre ${prettyTitle}.`;
  const body = `<nav aria-label="breadcrumb"><ol class="breadcrumb">
  <li class="breadcrumb-item"><a href="/">Início</a></li>
  <li class="breadcrumb-item active" aria-current="page">Artigos: ${esc(prettyTitle)}</li>
</ol></nav>
<div class="d-flex flex-wrap align-items-center gap-2 mb-4">
  <span class="badge rounded-pill text-bg-primary">Destino</span>
  <h1 class="h2 mb-0">Artigos: ${esc(prettyTitle)}</h1>
</div>
<div class="row g-4 post-grid">${filtered.length ? cardsHtml(filtered) : `<div class="col-12"><p class="text-body-secondary mb-0">Nenhum artigo publicado com essa tag ainda.</p></div>`}</div>`;
  return renderHtmlResponse(
    {
      type: "website",
      title: `Artigos sobre ${prettyTitle} — ${DEFAULT_TITLE}`,
      desc,
      canonical: `${origin}/tag/${esc(slugTag(pretty))}/`,
      origin,
      body,
      robots: filtered.length ? "index, follow" : "noindex, follow",
      jsonld: blogJsonLd(origin),
    },
    env,
    filtered.length ? PUB_CACHE : { ...PUB_CACHE, "X-Robots-Tag": "noindex, follow" }
  );
}

// ---------- Painel admin (SSR, formulários sem JS) ----------

function adminLoginPage(url, env = {}) {
  const erro = url.searchParams.get("erro");
  const body = `<div class="mx-auto" style="max-width:400px">
${erro ? `<div class="alert alert-danger" role="alert">${esc(erro)}</div>` : ""}
<div class="card border-0 shadow-sm">
  <div class="card-body p-4 p-md-5">
    <h1 class="h4 mb-1">Painel do blog</h1>
    <p class="text-body-secondary small mb-4">Entre com seu usuário e senha.</p>
    <form method="post" action="${ADMIN_ROOT}/login">
      <div class="mb-3">
        <label class="form-label" for="admin-username">Usuário</label>
        <input class="form-control" type="text" id="admin-username" name="username" value="admin" autocomplete="username" required>
      </div>
      <div class="mb-3">
        <label class="form-label" for="admin-password">Senha</label>
        <input class="form-control" type="password" id="admin-password" name="password" autocomplete="current-password" required>
      </div>
      <button class="btn btn-primary w-100" type="submit" aria-label="Entrar no painel administrativo">Entrar</button>
    </form>
  </div>
</div>
</div>`;
  return renderHtmlResponse(
    {
      type: "website",
      title: `Painel — ${DEFAULT_TITLE}`,
      desc: "Painel administrativo do blog",
      body,
      admin: true,
      robots: "noindex, nofollow",
      origin: url.origin,
    },
    env
  );
}

function postAdminRow(post) {
  const isPublished = post.status === "published";
  const isPublishable = post.status === "draft" || post.status === "scheduled";
  const publicUrl = isPublished ? `/post/${esc(post.slug)}/` : null;
  const igBadge = isPublished && post.ig_post_id
    ? `<span class="badge text-bg-success" title="ID: ${esc(post.ig_post_id)}">IG</span>`
    : "";
  const scheduledAt = post.scheduled_at
    ? `<div class="small text-body-secondary">Agendado para ${esc(formatDateTimePt(post.scheduled_at))}</div>`
    : "";
  return `<div class="list-group-item d-flex flex-wrap align-items-center gap-2">
  <div class="flex-grow-1">
    <div class="fw-semibold text-truncate">${esc(post.title)} <span class="text-body-secondary small">#${post.id}</span> ${igBadge}</div>
    <div class="small text-body-secondary text-truncate">${esc((post.summary || post.meta_description || "").slice(0, 110))}</div>
    ${scheduledAt}
  </div>
  ${publicUrl ? `<a class="btn btn-sm btn-outline-secondary" href="${publicUrl}" target="_blank" rel="noopener">Ver</a>` : ""}
  ${isPublishable ? `<form method="post" action="${ADMIN_ROOT}/publish"><input type="hidden" name="id" value="${post.id}"><button class="btn btn-sm btn-primary" type="submit">Publicar agora</button></form>` : ""}
  ${isPublished && !post.ig_post_id ? `<form method="post" action="${ADMIN_ROOT}/publish-instagram"><input type="hidden" name="id" value="${post.id}"><button class="btn btn-sm btn-outline-primary" type="submit">Postar no IG</button></form>` : ""}
  <form method="post" action="${ADMIN_ROOT}/refresh-images"><input type="hidden" name="id" value="${post.id}"><button class="btn btn-sm btn-outline-primary" type="submit">Imagens</button></form>
  <form method="post" action="${ADMIN_ROOT}/kit"><input type="hidden" name="id" value="${post.id}"><button class="btn btn-sm btn-outline-primary" type="submit">Kit</button></form>
  <form method="post" action="${ADMIN_ROOT}/delete"><input type="hidden" name="id" value="${post.id}"><button class="btn btn-sm btn-outline-danger" type="submit">Excluir</button></form>
</div>`;
}

function statusSection(title, badgeClass, posts) {
  const rows = posts.length
    ? posts.map(postAdminRow).join("")
    : `<div class="list-group-item text-body-secondary">Nenhum post.</div>`;
  return `<div class="card border-0 shadow-sm mb-4">
  <div class="card-header bg-transparent d-flex align-items-center gap-2">
    <h2 class="h5 mb-0">${title}</h2>
    <span class="badge ${badgeClass}">${posts.length}</span>
  </div>
  <div class="list-group list-group-flush">${rows}</div>
</div>`;
}

async function adminDashboard(request, url, env = {}) {
  const token = readCookie(request, ADMIN_COOKIE);
  if (!token) return adminLoginPage(url, env);
  if (tokenExpired(token)) {
    const loginUrl = new URL(url);
    loginUrl.searchParams.set("erro", "Sessão expirada — entre novamente");
    return adminLoginPage(loginUrl, env);
  }
  const msg = url.searchParams.get("msg");
  const erro = url.searchParams.get("erro");
  const flash = msg
    ? `<div class="alert alert-success" role="alert">${esc(msg)}</div>`
    : erro
      ? `<div class="alert alert-danger" role="alert">${esc(erro)}</div>`
      : "";

  const [published, scheduled, drafts] = await Promise.all([
    adminPosts("published", token),
    adminPosts("scheduled", token),
    adminPosts("draft", token),
  ]);

  const body = `<div class="d-flex justify-content-between align-items-center mb-4">
  <h1 class="h3 mb-0">Painel</h1>
  <span class="text-body-secondary small">Sessão ativa</span>
</div>
${flash}
<details class="card border-0 shadow-sm mb-4">
  <summary class="card-body fw-semibold" style="cursor:pointer">Trocar senha</summary>
  <form method="post" action="${ADMIN_ROOT}/senha">
    <div class="card-body pt-0">
      <div class="row g-2">
        <div class="col-md-4"><input class="form-control" type="password" name="current_password" placeholder="Senha atual" autocomplete="current-password" required></div>
        <div class="col-md-4"><input class="form-control" type="password" name="new_password" placeholder="Nova senha" autocomplete="new-password" minlength="4" required></div>
        <div class="col-md-4"><input class="form-control" type="password" name="confirm_password" placeholder="Confirmar nova senha" autocomplete="new-password" minlength="4" required></div>
      </div>
      <button class="btn btn-outline-primary mt-2" type="submit" aria-label="Salvar nova senha de administrador">Salvar nova senha</button>
    </div>
  </form>
</details>
<form class="card border-0 shadow-sm mb-4" method="post" action="${ADMIN_ROOT}/generate">
  <div class="card-body">
    <h2 class="h5 mb-3">Gerar artigo</h2>
    <div class="row g-2">
      <div class="col"><input class="form-control" type="text" name="topic" placeholder="Tema (ex.: Roteiro de 2 dias em Paraty)" required minlength="3" maxlength="200"></div>
      <div class="col-auto"><button class="btn btn-primary" type="submit" aria-label="Gerar novo rascunho de artigo">Gerar rascunho</button></div>
    </div>
  </div>
</form>
${statusSection("Publicados", "text-bg-success", published)}
${statusSection("Agendados", "text-bg-warning", scheduled)}
${statusSection("Rascunhos", "text-bg-secondary", drafts)}`;

  return renderHtmlResponse(
    {
      type: "website",
      title: `Painel — ${DEFAULT_TITLE}`,
      desc: "Painel administrativo do blog",
      body,
      admin: true,
      robots: "noindex, nofollow",
      origin: url.origin,
    },
    env
  );
}

async function adminLoginAction(request) {
  const fd = await request.formData();
  const username = String(fd.get("username") || "admin").trim();
  const password = String(fd.get("password") || "");
  let data;
  try {
    const res = await apiCall("/auth/login", { method: "POST", body: { username, password } });
    if (!res.ok) {
      return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent(res.status === 401 ? "Usuário ou senha incorretos" : "Falha ao entrar (" + res.status + ")"));
    }
    data = await res.json();
  } catch {
    return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("API indisponível — tente novamente"));
  }
  return adminRedirect(
    ADMIN_ROOT,
    adminSessionCookie(data.token, data.expires_in || 86400)
  );
}

async function adminChangePasswordAction(request) {
  const token = readCookie(request, ADMIN_COOKIE);
  if (!token) return adminRedirect(ADMIN_ROOT);
  const fd = await request.formData();
  const current = String(fd.get("current_password") || "");
  const next = String(fd.get("new_password") || "");
  const confirm = String(fd.get("confirm_password") || "");
  if (next.length < 4) {
    return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("Nova senha muito curta (mínimo 4)"));
  }
  if (next !== confirm) {
    return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("As senhas não conferem"));
  }
  try {
    const res = await apiCall("/auth/change-password", {
      method: "POST",
      token,
      body: { current_password: current, new_password: next },
    });
    if (res.status === 401) {
      return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("Senha atual inválida"));
    }
    if (!res.ok) {
      return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("Falha ao trocar a senha (" + res.status + ")"));
    }
    return adminRedirect(ADMIN_ROOT + "?msg=" + encodeURIComponent("Senha alterada com sucesso"));
  } catch {
    return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("API indisponível"));
  }
}

function adminLogoutAction() {
  return adminRedirect(ADMIN_ROOT, clearAdminCookie());
}

async function adminGenerateAction(request) {
  const token = readCookie(request, ADMIN_COOKIE);
  if (!token) return adminRedirect(ADMIN_ROOT);
  const fd = await request.formData();
  const topic = String(fd.get("topic") || "").trim();
  if (topic.length < 3) {
    return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("Tema muito curto"));
  }
  try {
    const res = await apiCall("/generate/post", { method: "POST", token, body: { topic } });
    if (res.status === 401) {
      return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("Sessão expirada — entre novamente"));
    }
    if (!res.ok) {
      return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("Falha ao gerar (" + res.status + ")"));
    }
    const data = await res.json();
    const name = (data.post && data.post.title) || topic;
    return adminRedirect(ADMIN_ROOT + "?msg=" + encodeURIComponent((data.message || "Artigo gerado") + " — " + name));
  } catch {
    return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("API indisponível"));
  }
}

async function adminPostAction(request, action) {
  const token = readCookie(request, ADMIN_COOKIE);
  if (!token) return adminRedirect(ADMIN_ROOT);
  const fd = await request.formData();
  const id = parseInt(String(fd.get("id") || ""), 10);
  if (!Number.isInteger(id) || id <= 0) {
    return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("ID inválido"));
  }
  const label =
    action === "publish" ? "Post publicado" :
    action === "publish-instagram" ? "Publicado no Instagram" :
    action === "delete" ? "Post excluído" :
    action === "kit" ? "Kit de afiliado regenerado" :
    "Imagens atualizadas";
  try {
    const method = action === "delete" ? "DELETE" : "POST";
    const res = await apiCall(`/posts/${id}/${action}`, { method, token });
    if (res.status === 401) {
      return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("Sessão expirada — entre novamente"));
    }
    if (!res.ok) {
      const msg = action === "delete" ? "Não foi possível excluir" : "Não foi possível executar a ação";
      return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent(`${msg} (${res.status})`));
    }
    return adminRedirect(ADMIN_ROOT + "?msg=" + encodeURIComponent(label));
  } catch {
    return adminRedirect(ADMIN_ROOT + "?erro=" + encodeURIComponent("API indisponível"));
  }
}

// ---------- Main / Fetch Handler ----------

function handleSlugUrl(origin, path) {
  const slug = path.startsWith("/post/") ? path.slice(6) : path.replace(/^\//, "");
  if (!slug) return null;
  return decodeURIComponent(slug.split("/")[0]);
}

async function handleRoute(request, env, ctx, url, path, origin, method) {
  // Rotas antigas/óbvias de painel não existem: 404 para não revelar o painel.
  if (path === "/admin" || path === "/admin/" || path === "/painel" ||
      path === "/painel/" || path === "/dashboard" || path === "/dashboard/") {
    return new Response("Não encontrado", {
      status: 404,
      headers: secured({ "Content-Type": "text/plain; charset=utf-8" }),
    });
  }

    // Painel admin (login + ações por formulário)
    if (path === ADMIN_ROOT || path === ADMIN_ROOT + "/" || path.startsWith(ADMIN_ROOT + "/")) {
      if (method === "POST") {
        const reqOrigin = request.headers && typeof request.headers.get === "function" ? request.headers.get("Origin") : null;
        const reqReferer = request.headers && typeof request.headers.get === "function" ? request.headers.get("Referer") : null;
        let sourceOrigin = reqOrigin || null;
        if (!sourceOrigin && reqReferer) {
          try { sourceOrigin = new URL(reqReferer).origin; } catch {}
        }
        if (sourceOrigin && sourceOrigin !== url.origin) {
          return new Response("Origem não autorizada", {
            status: 403,
            headers: secured({ "Content-Type": "text/plain; charset=utf-8" }),
          });
        }
        if (path === ADMIN_ROOT + "/login") return adminLoginAction(request);
        if (path === ADMIN_ROOT + "/logout") return adminLogoutAction();
        if (path === ADMIN_ROOT + "/senha") return adminChangePasswordAction(request);
        if (path === ADMIN_ROOT + "/generate") return adminGenerateAction(request);
        const action = path.slice((ADMIN_ROOT + "/").length);
        if (["publish", "publish-instagram", "delete", "refresh-images", "kit"].includes(action)) {
          return adminPostAction(request, action);
        }
        return adminRedirect(ADMIN_ROOT);
      }
      // O painel nunca deve ser indexado: além do <meta robots> nas páginas,
      // marca X-Robots-Tag em qualquer resposta do /admin.
      const res = await adminDashboard(request, url, env);
      const headers = new Headers(res.headers);
      headers.set("X-Robots-Tag", "noindex, nofollow");
      return new Response(res.body, {
        status: res.status,
        statusText: res.statusText,
        headers,
      });
    }

    // Verificação do Google Search Console via arquivo HTML (apenas arquivo autorizado pelo proprietário)
    const gscFile = (env?.GOOGLE_VERIFICATION_FILE || "").trim();
    if (gscFile && path === `/${gscFile}`) {
      return new Response(`google-site-verification: ${gscFile}\n`, {
        headers: secured({ "Content-Type": "text/plain; charset=utf-8" }),
      });
    }

    // Verificação do IndexNow: o protocolo exige servir /<key>.txt com o texto
    // da chave. A chave vem do env (secret do worker); sem ela, a rota não existe.
    const iKey = (env?.INDEXNOW_KEY || "").trim();
    if (iKey && path === `/${iKey}.txt`) {
      return new Response(iKey, {
        headers: secured({ "Content-Type": "text/plain; charset=utf-8" }),
      });
    }

    // Favicon
    if (path === "/favicon.svg" || path === "/favicon.ico") {
      return new Response(FAVICON_SVG, {
        headers: secured({
          "Content-Type": "image/svg+xml; charset=utf-8",
          "Cache-Control": "public, max-age=86400",
        }),
      });
    }

    // Robots.txt
    if (path === "/robots.txt") {
      const body = `User-agent: *
Allow: /
Sitemap: ${origin}/sitemap.xml
`;
      return new Response(body, {
        headers: secured({
          "Content-Type": "text/plain; charset=utf-8",
          "Cache-Control": "public, max-age=86400, s-maxage=86400",
        }),
      });
    }

    // Páginas institucionais
    if (path === "/sobre" || path === "/sobre/") return sobrePage(origin, env);
    if (path === "/privacidade" || path === "/privacidade/") return privacidadePage(origin, env);
    if (path === "/transparencia" || path === "/transparencia/") return transparenciaPage(origin, env);

    // llms.txt — índice simples para agentes/crawlers (Lighthouse "agentic browsing")
    if (path === "/llms.txt") {
      let links = "- [Início](" + origin + "/)";
      try {
        const posts = await fetchPosts(30, 0, { compact: "true" });
        for (const p of posts) {
          links += `\n- [${p.title}](${origin}/post/${p.slug}/)`;
        }
      } catch (e) {
        // lista parcial se API indisponível
      }
      const body = `# Blog Turismo\n\n> ${DEFAULT_DESC}\n\n## Sobre\n\n- [Sobre](${origin}/sobre)\n- [Transparência](${origin}/transparencia)\n- [Privacidade](${origin}/privacidade)\n\n## Artigos\n\n${links}\n`;
      return new Response(body, { headers: secured({ "Content-Type": "text/markdown; charset=utf-8", ...PUB_CACHE }) });
    }

    // Sitemap.xml — gerado dinamicamente a partir dos posts publicados
    if (path === "/sitemap.xml") {
      let posts = [];
      let links = "";
      try {
        posts = await fetchAllPosts();
        for (const p of posts) {
          const mod = sitemapDate(p.updated_at || p.published_at);
          const modTag = mod ? `<lastmod>${mod}</lastmod>` : "";
          links += `<url><loc>${origin}/post/${esc(p.slug)}/</loc>${modTag}</url>`;
        }
      } catch (e) {
        // sitemap com só páginas estáticas se API indisponível
      }
      const totalPages = Math.max(1, Math.ceil(posts.length / HOME_PAGE_SIZE));
      let paginationLinks = "";
      const homeDate = sitemapDate(posts[0] && (posts[0].updated_at || posts[0].published_at));
      const homeModTag = homeDate ? `<lastmod>${homeDate}</lastmod>` : "";
      for (let i = 2; i <= totalPages; i++) {
        paginationLinks += `<url><loc>${origin}/page/${i}/</loc>${homeModTag}</url>`;
      }
      const tagSet = new Set();
      for (const p of posts) {
        for (const t of (p.tags || [])) {
          const s = String(t).trim();
          if (s) tagSet.add(s);
        }
      }
      let tagLinks = "";
      for (const t of tagSet) {
        tagLinks += `<url><loc>${origin}/tag/${esc(slugTag(t))}/</loc></url>`;
      }
      const body = `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url><loc>${origin}/</loc>${homeModTag}</url>
  <url><loc>${origin}/sobre</loc></url>
  <url><loc>${origin}/transparencia</loc></url>
  <url><loc>${origin}/privacidade</loc></url>
${paginationLinks}${links}${tagLinks}</urlset>`;
      return new Response(body, { headers: secured({ "Content-Type": "application/xml; charset=utf-8", "Cache-Control": "public, max-age=86400, s-maxage=86400" }) });
    }

    // Feed RSS 2.0: /feed.xml e /rss.xml
    if (path === "/feed.xml" || path === "/rss.xml") {
      let posts = [];
      try {
        const all = await fetchPosts(50, 0, { compact: "true" });
        const now = new Date();
        posts = all.filter(p => {
          const pd = parseUtcDate(p.published_at);
          return p.status === "published" && pd && pd <= now;
        }).slice(0, 30);
      } catch (e) {
        posts = [];
      }
      const items = posts.map(p => {
        const coverUrl = p.cover_image ? cleanImageUrl(p.cover_image) : "";
        const enclosure = coverUrl ? `\n      <enclosure url="${esc(coverUrl)}" length="0" type="image/jpeg" />` : "";
        const pd = parseUtcDate(p.published_at);
        return `    <item>
      <title>${esc(p.title)}</title>
      <link>${origin}/post/${esc(p.slug)}/</link>
      <guid isPermaLink="true">${origin}/post/${esc(p.slug)}/</guid>
      <description>${esc(p.summary || p.meta_description || "")}</description>${enclosure}
      <pubDate>${pd ? pd.toUTCString() : new Date().toUTCString()}</pubDate>
    </item>`;
      }).join("\n");
      const rss = `<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:atom="http://www.w3.org/2005/Atom">
  <channel>
    <title>Blog Turismo</title>
    <link>${origin}/</link>
    <description>${DEFAULT_DESC}</description>
    <language>pt-BR</language>
    <atom:link href="${origin}${path}" rel="self" type="application/rss+xml" />
${items}
  </channel>
</rss>`;
      return new Response(rss, { headers: secured({ "Content-Type": "application/xml; charset=utf-8", ...PUB_CACHE }) });
    }

    // Descoberta: busca, categorias, hubs de destino e newsletter (LGPD)
    if (path === "/buscar" || path === "/buscar/") return searchPage(request, origin, env);
    if (path === "/categorias" || path === "/categorias/") return categoriesPage(request, origin, "", env);
    if (path.startsWith("/categoria/")) {
      const catSlug = decodeURIComponent(path.slice("/categoria/".length).replace(/\/+$/, ""));
      if (catSlug) return categoriesPage(request, origin, catSlug, env);
    }
    if (path.startsWith("/destino/")) {
      const destSlug = decodeURIComponent(path.slice("/destino/".length).replace(/\/+$/, ""));
      if (destSlug) return destinationHubPage(request, origin, destSlug, env);
    }
    if (path === "/newsletter" && method === "POST") {
      return newsletterAction(request, origin);
    }

    // Página de tag: /tag/<tag>/
    if (path.startsWith("/tag/")) {
      const tag = decodeURIComponent(path.slice("/tag/".length).replace(/\/+$/, ""));
      if (tag) return tagPage(request, origin, tag, env);
    }

    // Slug real: /post/<slug>/
    if (path.startsWith("/post/")) {
      const slug = handleSlugUrl(origin, path);
      if (slug) return postPage(request, origin, slug, env);
    }

    // Paginação da home: /page/<n>/
    if (path.startsWith("/page/")) {
      const n = path.match(/^\/page\/(\d+)\/$/) || path.match(/^\/page\/(\d+)$/);
      if (n) return home(request, origin, parseInt(n[1], 10), env);
      return new Response("Página não encontrada", {
        status: 404,
        headers: secured({ "Content-Type": "text/plain; charset=utf-8" }),
      });
    }

    // Home (default)
    if (path === "/" || path === "") {
      return home(request, origin, 1, env);
    }

    // 404 para rotas inexistentes
    return renderHtmlResponse(
      {
        type: "website",
        title: `Página não encontrada — ${DEFAULT_TITLE}`,
        desc: "A página que você procura não foi encontrada.",
        origin,
        body: `<nav aria-label="breadcrumb" class="mb-4"><ol class="breadcrumb"><li class="breadcrumb-item"><a href="/">Início</a></li><li class="breadcrumb-item active" aria-current="page">404</li></ol></nav>
<div class="text-center py-5">
  <h1 class="h2 mb-3">Página não encontrada (404)</h1>
  <p class="text-body-secondary mb-4">O artigo ou página que você procurou não existe ou mudou de endereço.</p>
  <div class="p-4 not-found-box text-start mx-auto mb-4">
    <h2 class="h6 fw-bold mb-3">Destinos populares que você pode gostar:</h2>
    <ul class="list-unstyled mb-0 d-grid gap-2">
      <li><a class="text-decoration-none" href="/tag/gramado/">🌲 Roteiros em Gramado e Serra Gaúcha</a></li>
      <li><a class="text-decoration-none" href="/tag/rio-de-janeiro/">🏖️ Melhores praias e dicas do Rio de Janeiro</a></li>
      <li><a class="text-decoration-none" href="/tag/fernando-de-noronha/">🐢 Guia prático de Fernando de Noronha</a></li>
    </ul>
  </div>
  <a class="btn btn-primary" href="/">Voltar para o início</a>
</div>`,
        robots: "noindex, follow",
      },
      env,
      {},
      404
    );
}

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url);
    const path = url.pathname;
    const origin = (env && env.CUSTOM_DOMAIN) ? `https://${env.CUSTOM_DOMAIN}` : url.origin;
    const method = (request.method || "GET").toUpperCase();

    // Cache Edge e KV opcional (necessário em *.workers.dev onde caches.default é no-op)
    const CACHE_VERSION = "v11";
    const isAdmin = path === ADMIN_ROOT || path.startsWith(ADMIN_ROOT + "/");
    const hasNoCacheParam = url.pathname === "/buscar" || url.searchParams.has("nl");
    const isCacheable = method === "GET" && !isAdmin && !path.startsWith("/admin") && !hasNoCacheParam;
    const edgeCache = (typeof caches !== "undefined" && caches && caches.default) ? caches.default : null;
    const kvCache = (isCacheable && env?.BLOG_CACHE && typeof env.BLOG_CACHE.get === "function" && typeof env.BLOG_CACHE.put === "function")
      ? env.BLOG_CACHE
      : null;
    const kvPrimaryKey = `kv:${CACHE_VERSION}:${path}${url.search}`;
    const kvStaleKey = `kv-stale:${CACHE_VERSION}:${path}${url.search}`;
    let cacheKey = null;
    let fallbackKey = null;

    if (isCacheable && edgeCache) {
      try {
        const cacheUrl = new URL(url.toString());
        cacheUrl.searchParams.set("__cv", CACHE_VERSION);
        cacheKey = new Request(cacheUrl.toString(), request);
        fallbackKey = new Request(cacheUrl.toString() + "&__snap=1", request);
        const cached = await edgeCache.match(cacheKey);
        if (cached) {
          return cached;
        }
      } catch (_) {}
    }

    if (kvCache) {
      try {
        const rawKv = await kvCache.get(kvPrimaryKey);
        if (rawKv) {
          const parsedKv = JSON.parse(rawKv);
          const kvHeaders = new Headers(parsedKv.headers || {});
          kvHeaders.set("X-Cache", "KV-HIT");
          return new Response(parsedKv.body || "", { status: 200, headers: kvHeaders });
        }
      } catch (_) {}
    }

    const readKvStale = async () => {
      if (!kvCache) return null;
      try {
        const rawStale = await kvCache.get(kvStaleKey);
        if (!rawStale) return null;
        const parsed = JSON.parse(rawStale);
        const h = new Headers(parsed.headers || {});
        h.set("X-Cache", "KV-STALE");
        return new Response(parsed.body || "", { status: 200, headers: h });
      } catch (_) {
        return null;
      }
    };

    let res;
    try {
      res = await handleRoute(request, env, ctx, url, path, origin, method);
    } catch (err) {
      if (isCacheable && edgeCache && fallbackKey) {
        try {
          const stale = await edgeCache.match(fallbackKey);
          if (stale) {
            const staleHeaders = new Headers(stale.headers);
            staleHeaders.set("X-Cache", "STALE");
            return new Response(stale.body, { status: 200, headers: staleHeaders });
          }
        } catch (_) {}
      }
      const kvStale = await readKvStale();
      if (kvStale) return kvStale;
      throw err;
    }

    if (isCacheable && res && [502, 503, 504].includes(res.status)) {
      if (edgeCache && fallbackKey) {
        try {
          const stale = await edgeCache.match(fallbackKey);
          if (stale) {
            const staleHeaders = new Headers(stale.headers);
            staleHeaders.set("X-Cache", "STALE");
            return new Response(stale.body, { status: 200, headers: staleHeaders });
          }
        } catch (_) {}
      }
      const kvStale = await readKvStale();
      if (kvStale) return kvStale;
    }

    if (isCacheable && res && res.status === 200) {
      if (edgeCache && cacheKey) {
        try {
          ctx?.waitUntil?.(edgeCache.put(cacheKey, res.clone()));
          if (fallbackKey) {
            const snapHeaders = new Headers(res.headers);
            snapHeaders.set("Cache-Control", "public, max-age=604800, s-maxage=604800");
            const snapRes = new Response(res.clone().body, { status: 200, headers: snapHeaders });
            ctx?.waitUntil?.(edgeCache.put(fallbackKey, snapRes));
          }
        } catch (_) {}
      }
      if (kvCache) {
        try {
          const cloneTextPromise = res.clone().text().then(async (bodyText) => {
            const hdrObj = Object.fromEntries(res.headers.entries());
            const payload = JSON.stringify({ body: bodyText, headers: hdrObj });
            await kvCache.put(kvPrimaryKey, payload, { expirationTtl: 3600 });
            await kvCache.put(kvStaleKey, payload, { expirationTtl: 604800 });
          });
          if (ctx?.waitUntil) ctx.waitUntil(cloneTextPromise);
          else await cloneTextPromise;
        } catch (_) {}
      }
    }
    return res;
  },

  async scheduled(event, env, ctx) {
    // Mantém a API do Render free acordada (dorme ~15min de inatividade).
    // cron: */10 * * * *
    try {
      await fetch("https://blog-turismo-api.onrender.com/health", { cf: { cacheTtl: 0 } });
    } catch (e) {
      // falha isolada: o próximo run de 10min reverifica sozinho
    }
  },
};