// Harness de teste local do Worker (Node >= 24). Sem dependências.
// Roda com: node worker/test-worker.mjs  (na raiz do repo)
import worker, { TRAVEL_AFFILIATES, DRIVE_INLINE, DRIVE_HASH, THEME_INLINE, THEME_HASH, IMPACT_INLINE, IMPACT_HASH, IMPACT_ORIGIN } from "./worker.js";
import { AFFILIATE_PROGRAMS, HOTEL_BOOKING_ENABLED, VALID_IATA_CODES, buildAffiliateUrl } from "./affiliates.js";

const SITE = "https://exemplo.workers.dev";

function fakePost(now = new Date().toISOString()) {
  return {
    id: 1,
    title: "Roteiro de 3 Dias em Gramado",
    slug: "roteiro-de-3-dias-em-gramado",
    summary: "O que fazer e onde comer em Gramado.",
    content:
      "# Roteiro de 3 Dias em Gramado\n\n## Por que visitar\n\n---\n\n**Gramado** é linda.\n\n- Ver o Natal Luz\n- Provar fondue\n\n![1280px-gramado.jpg](https://thumb.wikimedia.org/wikipedia/commons/thumb/1/1a/Gramado.jpg/1280px-Gramado.jpg?utm_source=commons.wikimedia.org)\n\n### Dicas\n\nVeja [mais](https://exemplo.com/outro).\n\n1. Primeiro\n2. Segundo\n\n## Quando ir\n\nA melhor época é no inverno.\n\n| Dia | Atração |\n| :--- | :--- |\n| Dia 1 | Lago Negro |\n![Foto do Lago Negro](https://thumb.wikimedia.org/t1.jpg)\n| Dia 2 | Rua Coberta |\n\n## Perguntas Frequentes (FAQ)\n\n### Qual a melhor época para ir?\nA melhor época para visitar Gramado é no inverno entre maio e agosto.\n\n### Quantos dias ficar?\nRecomendamos pelo menos três dias completos para aproveitar o roteiro.\n",
    cover_image: "https://thumb.wikimedia.org/t2.jpg?utm_source=x",
    status: "published",
    published_at: now,
    updated_at: now,
    meta_title: "Roteiro 3 Dias Gramado SEO",
    meta_description: "Descrição SEO do roteiro.",
    tags: ["Gramado", "Serra Gaúcha"],
    category_id: 1,
    category: { id: 1, name: "Roteiros", slug: "roteiros" },
    keywords: ["gramado"],
    related_post: {
      id: 2,
      title: "Segunda Rota",
      slug: "segundo-rota",
      summary: "Continuação do roteiro principal.",
      cover_image: "https://thumb.wikimedia.org/t3.jpg",
    },
    kit_recommendations: [
      { name: "Jaqueta corta-vento", note: "pra encarar o vento da serra à noite", query: "jaqueta corta vento" },
      { name: "Mochila de trilha", note: "leve para caminhar nos cânions", query: "mochila de trilha" },
    ],
    created_at: now,
  };
}

const posts = [fakePost(), {
  ...fakePost(),
  id: 2,
  slug: "segundo-rota",
  title: "Segunda Rota",
  cover_image: "https://upload.wikimedia.org/wikipedia/commons/thumb/8/8a/Cidades_2.jpg/1280px-Cidades_2.jpg",
}, {
  ...fakePost(),
  id: 3,
  slug: "terceiro-rota",
  title: "Terceira Rota",
}, {
  ...fakePost(),
  id: 4,
  slug: "quarto-rota",
  title: "Quarta Rota",
}, {
  ...fakePost(),
  id: 5,
  slug: "quinto-rota",
  title: "Quinta Rota",
}, {
  ...fakePost(),
  id: 6,
  slug: "sexto-rota",
  title: "Sexta Rota",
}, {
  ...fakePost(),
  id: 7,
  slug: "setimo-rota",
  title: "Sétima Rota",
}];

let lastAdminAuth = null;
let lastLoginBody = null;
const fetchedApiUrls = [];
globalThis.fetch = async (input, init) => {
  const url = String(input);
  fetchedApiUrls.push(url);
  const opts = init || {};
  if (url.endsWith("/auth/login")) {
    lastAdminAuth = opts?.headers?.Authorization || null;
    lastLoginBody = JSON.parse(opts.body || "{}");
    return jsonResponse({ token: "9999999999.abc", admin: true, expires_in: 86400 });
  }
  if (url.endsWith("/auth/change-password")) {
    lastAdminAuth = opts?.headers?.Authorization || null;
    const body = JSON.parse(opts.body || "{}");
    return body.current_password === "atual" ? jsonResponse(null, 204) : jsonResponse({ detail: "Senha atual inválida" }, 401);
  }
  if (url.endsWith("/posts/1/publish")) {
    lastAdminAuth = opts?.headers?.Authorization || null;
    return jsonResponse(posts[0]);
  }
  if (url.includes("/posts/roteiro-de-3-dias-em-gramado")) {
    return jsonResponse(posts[0]);
  }
  if (url.includes("/posts/maceio-nacional")) {
    return jsonResponse({
      ...fakePost(),
      id: 101,
      slug: "maceio-nacional",
      title: "Roteiro em Maceió",
      content:
        "Introdução prática.\n\n## Como chegar em Maceió\n\nChegue pelo aeroporto Zumbi dos Palmares.\n\n## Transporte na cidade\n\nUse transfer ou carro.\n\n## Roteiro de passeios\n\nVisite Pajuçara e Maragogi.\n",
      travel_meta: {
        is_international: false,
        iata_code: "MCZ",
        verified_programs: ["aviasales", "klook", "gettransfer", "airalo", "compensair", "booking", "trip_com", "musement", "ekta"],
        verified_at: "2026-12-12",
        offer_links: {},
      },
    });
  }
  if (url.includes("/posts/lisboa-internacional")) {
    return jsonResponse({
      ...fakePost(),
      id: 102,
      slug: "lisboa-internacional",
      title: "Guia de Lisboa",
      content:
        "Introdução sobre Lisboa.\n\n## Dicas de internet e documentos\n\nPlaneje chip e documentos antes do embarque.\n",
      travel_meta: {
        is_international: true,
        iata_code: "LIS",
        verified_programs: ["airalo", "compensair"],
        verified_at: "2026-12-12",
        offer_links: {},
      },
    });
  }
  if (url.includes("/posts/trilha-chapada")) {
    return jsonResponse({
      ...fakePost(),
      id: 103,
      slug: "trilha-chapada",
      title: "Trilha na Chapada dos Veadeiros",
      tags: ["Chapada", "Trilha", "Ecoturismo"],
      structured_meta: {
        destination: "Alto Paraíso de Goiás",
        state: "GO",
        best_season: "Maio a setembro",
        duration: "4 dias / 3 noites",
        budget_estimate: "R$ 300/dia",
        budget_collected_at: "2026-12-12",
        bases: ["Alto Paraíso", "São Jorge"],
        needs_car: true,
        official_sources: ["https://www.gov.br/icmbio/"],
      },
      content: "## Roteiro\n\nCaminhada em trilhas de cerrado.",
    });
  }
  if (url.endsWith("/categories")) {
    return jsonResponse([{ id: 1, name: "Roteiros", slug: "roteiros" }, { id: 2, name: "Ecoturismo", slug: "ecoturismo" }]);
  }
  if (url.endsWith("/newsletter/subscribe")) {
    const body = JSON.parse(opts.body || "{}");
    return body.consent_lgpd ? jsonResponse({ status: "subscribed", email: body.email }, 201) : jsonResponse({ detail: "consent required" }, 400);
  }
  if (url.includes("/posts?status=published")) {
    const q = new URL(url);
    const limit = +(q.searchParams.get("limit") || 20);
    const offset = +(q.searchParams.get("offset") || 0);
    const search = (q.searchParams.get("q") || "").toLowerCase();
    const cat = (q.searchParams.get("category") || "").toLowerCase();
    let filtered = posts;
    if (cat) {
      filtered = filtered.filter((x) => (x.category?.slug || "").toLowerCase() === cat);
    }
    if (search) {
      filtered = filtered.filter((x) => (x.title + " " + x.summary).toLowerCase().includes(search));
    }
    return jsonResponse(filtered.slice(offset, offset + limit));
  }
  return jsonResponse({ error: "not found" }, 404);
};

function jsonResponse(body, status = 200) {
  return {
    ok: status < 400,
    status,
    json: async () => body,
  };
}

let failures = 0;
function check(label, cond) {
  console.log((cond ? "PASS" : "FAIL") + " - " + label);
  if (!cond) failures++;
}

async function run() {
  // Home
  // HTTP puro redireciona pra HTTPS (301 GET, preserva path+query)
  const httpRes = await worker.fetch({ url: "http://exemplo.workers.dev/post/x/?utm=1" }, {}, {});
  check("http redireciona 301 https", httpRes.status === 301 && httpRes.headers.get("Location") === "https://exemplo.workers.dev/post/x/?utm=1");

  const homeRes = await worker.fetch({ url: SITE + "/" }, {}, {});
  const home = await homeRes.text();
  check("home status 200", homeRes.status === 200);
  check("home lang pt-BR", /<html lang="pt-BR">/.test(home));
  check("home canonical", home.includes('rel="canonical" href="' + SITE + '/"'));
  check("home JSON-LD Blog", home.includes('"@type":"Blog"'));
  check("home JSON-LD script tag", home.includes('type="application/ld+json"'));
  check("home link artigo", home.includes('/post/roteiro-de-3-dias-em-gramado/'));
  check("home skip link", home.includes('Pular para o conteúdo principal'));
  check("home imagem role presentation", /role="presentation"/.test(home));
  check("home hero destaque", home.includes('class="card hero'));
  check("home grade de cards", home.includes('class="row g-4 post-grid"'));
  check("home secao recentes", home.includes('Artigos recentes'));
  check("home marca sem IA", home.includes('>Blog Turismo</a>') && !home.includes("Blog Turismo IA"));
  check("home desc sem IA", !home.includes("gerados por IA") && !/intelig[êe]ncia artificial/.test(home));
  check("home link favicon", home.includes('rel="icon"'));
  check("home sem CDN", !home.includes("cdn.jsdelivr.net"));
  check("home sem bootstrap JS", !home.includes("bootstrap.bundle"));
  check("home hero fetchpriority", /fetchpriority="high"/.test(home));
  check("home preload LCP", home.includes('<link rel="preload" as="image" fetchpriority="high"'));
  check("home thumb 960", home.includes("/960px-Cidades_2.jpg"));
  check("home cache-control", (homeRes.headers.get("Cache-Control") || "").includes("max-age=300"));
  check("home drive inline", home.includes(DRIVE_INLINE));
  check("home impact inline no head", home.includes(`<script type="text/javascript">${IMPACT_INLINE}</script>`) && home.indexOf(IMPACT_INLINE) < home.indexOf("</head>"));
  check("home impact unico", (home.match(/utt\.impactcdn\.com/g) || []).length === 1);
  check("home sem drive script estatico no head", !home.includes('<script async data-cmp-ab="2" src='));
  check("home sem widget busca voos", !home.includes("tpemd.com"));
  const homeCsp = homeRes.headers.get("Content-Security-Policy") || "";
  check("csp baseline", homeCsp.includes("default-src 'self'"));
  check("csp sem cloudflare (token vazio)", !homeCsp.includes("cloudflareinsights"));
  check("csp permite drive", homeCsp.includes("script-src 'self' https://emrld.ltd"));
  check("csp drive hash", homeCsp.includes(`'${DRIVE_HASH}'`));
  check("csp connect drive", homeCsp.includes("connect-src 'self' https://emrld.ltd"));
  check("csp sem widget tpemd", !homeCsp.includes("https://tpemd.com"));
  check("csp tema hash", homeCsp.includes(`'${THEME_HASH}'`));
  const cspTokens = (directive) => (homeCsp.split(";").map((d) => d.trim()).find((d) => d.startsWith(directive + " ")) || "").split(/\s+/);
  check("csp permite impact script", cspTokens("script-src").some((t) => t === IMPACT_ORIGIN));
  check("csp connect impact", cspTokens("connect-src").some((t) => t === IMPACT_ORIGIN) && cspTokens("connect-src").some((t) => t === "https://*.impactcdn.com"));
  check("csp impact hash", homeCsp.includes(`'${IMPACT_HASH}'`));
  check("csp sem unsafe-inline script", !/script-src[^;]*'unsafe-inline'/.test(homeCsp));
  check("home botao tema", home.includes('<button id="tema"'));
  check("home script tema", home.includes('getElementById("tema")'));

  const dDigest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(DRIVE_INLINE));
  const dB64 = btoa(String.fromCharCode(...new Uint8Array(dDigest)));
  check("csp drive hash bate com inline", `sha256-${dB64}` === DRIVE_HASH);

  const tDigest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(THEME_INLINE));
  const tB64 = btoa(String.fromCharCode(...new Uint8Array(tDigest)));
  check("csp tema hash bate com inline", `sha256-${tB64}` === THEME_HASH);

  const iDigest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(IMPACT_INLINE));
  const iB64 = btoa(String.fromCharCode(...new Uint8Array(iDigest)));
  check("csp impact hash bate com inline", `sha256-${iB64}` === IMPACT_HASH);

  // Home mostra só 5 posts (hero + 4 cards) + botão p/ próxima página
  // (busca só 6 na API; sem contagem de restantes p/ não baixar 50 posts)
  check("home 5 posts (4 cards + hero)", (home.match(/<article class="col-md-6 col-lg-4"/g) || []).length === 4);
  check("home ver mais", home.includes("Ver mais posts"));
  check("home ver mais link next", home.includes('rel="next"') && home.includes(`${SITE}/page/2/`));
  check("home badge categoria destino", home.includes("Gramado · Roteiros") && !home.includes("Leia também: Segunda Rota"));
  check("home sem badge de tag", !home.includes('href="/tag/gramado/'));

  // Paginação /page/N/ (renderizada no servidor: crawlável, sem JS)
  const page2Res = await worker.fetch({ url: SITE + "/page/2/" }, {}, {});
  const page2 = await page2Res.text();
  check("page2 status 200", page2Res.status === 200);
  check("page2 canonical", page2.includes('rel="canonical" href="' + SITE + '/page/2/"'));
  check("page2 2 cards", (page2.match(/<article class="col-md-6 col-lg-4"/g) || []).length === 2);
  check("page2 prev", page2.includes('rel="prev"'));
  check("page2 sem hero", !page2.includes('class="card hero'));
  check("page2 sem ver mais", !page2.includes("Ver mais posts"));

  const llmsRes = await worker.fetch({ url: SITE + "/llms.txt" }, {}, {});
  const llms = await llmsRes.text();
  check("llms.txt 200", llmsRes.status === 200);
  check("llms.txt artigos", llms.includes("## Artigos") && llms.includes("/post/roteiro-de-3-dias-em-gramado/"));
  check("llms.txt institucional", llms.includes("/sobre") && llms.includes("/privacidade"));

  const icoRes = await worker.fetch({ url: SITE + "/favicon.svg" }, {}, {});
  const ico = await icoRes.text();
  check("favicon 200", icoRes.status === 200);
  check("favicon svg", ico.includes("<svg") && ico.includes("linearGradient"));
  check("favicon content type", icoRes.headers.get("Content-Type").includes("image/svg+xml"));

  // Post
  const postRes = await worker.fetch(
    { url: SITE + "/post/roteiro-de-3-dias-em-gramado/" },
    {},
    {}
  );
  const post = await postRes.text();
  check("post status 200", postRes.status === 200);
  check("post canonical", post.includes('rel="canonical" href="' + SITE + "/post/roteiro-de-3-dias-em-gramado/\""));
  check("post og:title", post.includes('<meta property="og:title" content="Roteiro de 3 Dias em Gramado">'));
  check("post title SEO", post.includes('<title>Roteiro 3 Dias Gramado SEO</title>'));
  check("post h2", /<h2 id="por-que-visitar">Por que visitar<\/h2>/.test(post));
  check("post strong", /<strong>Gramado<\/strong>/.test(post));
  check("post ul", /<ul><li>Ver o Natal Luz<\/li>/.test(post));
  check("post figure img", /<figure class="img"><img src="https:\/\/thumb\.wikimedia\.org\/wikipedia\/commons\/thumb\/1\/1a\/Gramado\.jpg\/960px-Gramado\.jpg"/.test(post));
  check("post img srcset e figcaption", post.includes("480w,") && post.includes("960w,") && post.includes("<figcaption") && post.includes("Wikimedia Commons"));
  check("post alt descritivo sem nome bruto", !post.includes('alt="1280px-gramado.jpg"') && post.includes('alt="Foto ilustrativa de Roteiro de 3 Dias em Gramado"'));
  check("post unico h1", (post.match(/<h1[\s>]/g) || []).length === 1);
  check("post sem separador literal", !post.includes("<p>---</p>"));
  check("post imagem cai query utm", !post.includes("utm_source"));
  check("post JSON-LD BlogPosting", post.includes('"@type":"BlogPosting"'));
  check("post JSON-LD FAQPage", post.includes('"@type":"FAQPage"') && post.includes("Qual a melhor época para ir?"));
  check("post JSON-LD author Organization", post.includes('"@type":"Organization"') && post.includes('"Blog Turismo"') && !post.includes("Lucas Emmanuel"));
  check("post JSON-LD breadcrumb tag", post.includes('/tag/gramado/'));
  check("post h1", post.includes('<h1 class="h2 mb-4">Roteiro de 3 Dias em Gramado</h1>'));
  check("post volta ao blog", /\<li class="breadcrumb-item"\><a href="\/">Início<\/a>\<\/li\>/.test(post));
  check("post breadcrumb atual", post.includes('aria-current="page">Roteiro de 3 Dias em Gramado</li>'));
  check("post tempo de leitura", /min de leitura/.test(post));
  check("post toc", post.includes('class="card toc'));
  check("post toc ancora h2", post.includes('<h2 id="por-que-visitar">'));
  check("post toc link", post.includes('href="#por-que-visitar"') && post.includes('>Por que visitar</a>'));
  check("post progress bar", post.includes('class="progress"'));
  check("post sem CDN", !post.includes("cdn.jsdelivr.net"));
  check("post cover fetchpriority", /<img class="cover-img w-100 post-cover"[^>]*fetchpriority="high"/.test(post));
  check("post preload", post.includes('<link rel="preload" as="image"'));
  check("post cache-control 1h", (postRes.headers.get("Cache-Control") || "").includes("max-age=3600"));
  check("post layout center stage", post.includes('class="row g-4 layout"'));
  check("post kit afiliado", post.includes('class="kit mt-5"'));
  check("post kit item sugerido", post.includes("Jaqueta corta-vento"));
  check("post kit item note", post.includes("encarar o vento da serra"));
  check("post kit tag amazon", post.includes("tag=blogturismo20-20"));
  check("post kit disclosure", post.includes("afiliado da Amazon"));
  check("post kit cta", post.includes("Ver na Amazon"));
  check("post kit sponsored", post.includes('rel="sponsored nofollow noopener"'));
  check("post sem busca voos container", !post.includes('id="tpwl-search"'));
  check("post sem aviasales", !post.includes("aviasales.com"));
  check("post sem seguros promo", !post.includes("segurospromo.com.br") && !post.includes("Cotar Seguro com Desconto"));
  check("post leia tambem", post.includes('aria-label="Leia também"') && post.includes("Segunda Rota") && post.includes("/post/segundo-rota/"));
  check("seo leia tambem 3 cards", (post.match(/Ler artigo completo<\/a>/g) || []).length === 3 && post.includes("/post/terceiro-rota/") && post.includes("/post/quarto-rota/") && !post.includes("/post/quinto-rota/"));
  check("seo pool relacionados limit36", fetchedApiUrls.some((x) => x.includes("limit=36")));
  check("post sem badge de tag", !post.includes('href="/tag/gramado/'));

  // bloco de afiliados: programas bloqueados nunca aparecem mesmo se TRAVEL_AFFILIATES.booking estiver preenchido
  TRAVEL_AFFILIATES.booking = "7890";
  const postAff = await (await worker.fetch({ url: SITE + "/post/roteiro-de-3-dias-em-gramado/" }, {}, {})).text();
  TRAVEL_AFFILIATES.booking = "";
  check("viagem booking bloqueado por flag", !postAff.includes("booking.com"));
  check("viagem sem dominios bloqueados", !/(booking\.com|agoda\.com|expedia\.com|hotellook\.com|hostelworld\.com|tripadvisor\.com|rentalcars\.com|discovercars\.com|vipcars\.com|cars-scanner\.com|ratehawk\.com|wayaway\.io|cheapoair\.com|onetravel\.com|12go\.asia|rome2rio\.com|omio\.com|busbud\.com|goopti\.com|trip\.com|musement\.com|ekta\.io|visitorscoverage\.com|jetpacglobal\.com)/.test(postAff));

  // marker de produção vem do env (secret do Cloudflare), mas aviasales e seguro não são injetados
  const postEnv = await (await worker.fetch({ url: SITE + "/post/roteiro-de-3-dias-em-gramado/" }, { TRAVELPAYOUTS_MARKER: "778478" }, {})).text();
  check("viagem env sem aviasales", !postEnv.includes("aviasales.com"));
  check("viagem env sem seguros promo", !postEnv.includes("segurospromo.com.br"));
  check("post tabela markdown integra", (post.match(/<table /g) || []).length === 1 && post.includes("<td>Lago Negro</td>") && post.includes("<td>Rua Coberta</td>"));
  check("post whatsapp share", post.includes("Compartilhar no WhatsApp") && post.includes("api.whatsapp.com/send"));
  check("post sem atributo style duplicado", !/style="[^"]*"\s+style="/.test(post));

  const rssRes = await worker.fetch({ url: SITE + "/feed.xml" }, {}, {});
  const rss = await rssRes.text();
  check("rss status 200", rssRes.status === 200);
  check("rss header xml", rss.includes('<rss version="2.0"'));
  check("rss channel title", rss.includes("<title>Blog Turismo</title>"));
  check("rss item roteiro", rss.includes("<title>Roteiro de 3 Dias em Gramado</title>"));

  const tagRes = await worker.fetch({ url: SITE + "/tag/gramado/" }, {}, {});
  const tag = await tagRes.text();
  check("tag status 200", tagRes.status === 200);
  check("tag titulo", tag.includes("Artigos: Gramado"));
  check("tag canonical", tag.includes('rel="canonical" href="' + SITE + "/tag/gramado/\""));

  const emptyTagRes = await worker.fetch({ url: SITE + "/tag/destino/" }, {}, {});
  const emptyTag = await emptyTagRes.text();
  check("tag vazia aviso", emptyTag.includes("Nenhum artigo publicado com essa tag ainda"));

  // 404
  const nfRes = await worker.fetch({ url: SITE + "/post/nao-existe/" }, {}, {});
  check("post inexistente 404", nfRes.status === 404);
  const unkRes = await worker.fetch({ url: SITE + "/rota-invalida-xyz" }, {}, {});
  check("rota desconhecida 404", unkRes.status === 404);
  const unkHtml = await unkRes.text();
  check("rota desconhecida html 404", unkHtml.includes("Página não encontrada (404)"));

  // robots.txt
  const robRes = await worker.fetch({ url: SITE + "/robots.txt" }, {}, {});
  const rob = await robRes.text();
  check("robots user-agent", rob.includes("User-agent: *"));
  check("robots sitemap", rob.includes("Sitemap: " + SITE + "/sitemap.xml"));
  check("robots cache 1 dia", (robRes.headers.get("Cache-Control") || "").includes("max-age=86400"));
  check("robots content-type", (robRes.headers.get("Content-Type") || "").includes("text/plain"));

  // llms.txt
  const llmRes = await worker.fetch({ url: SITE + "/llms.txt" }, {}, {});
  const llm = await llmRes.text();
  check("llms.txt status 200", llmRes.status === 200);
  check("llms.txt cache 5 min", (llmRes.headers.get("Cache-Control") || "").includes("max-age=300"));
  check("llms.txt content", llm.includes("# Blog Turismo"));

  // verificação do Google Search Console (URL prefix / arquivo HTML)
  const gFile = "googlea1b2c3d4e5f6a7b8.html";
  const gRes = await worker.fetch({ url: SITE + "/" + gFile }, { GOOGLE_VERIFICATION_FILE: gFile }, {});
  const gBody = await gRes.text();
  check("gsc 200", gRes.status === 200);
  check("gsc body", gBody.trim() === "google-site-verification: googlea1b2c3d4e5f6a7b8.html");
  const gNoKey = await worker.fetch({ url: SITE + "/googlehack123.html" }, {}, {});
  check("gsc nao autorizado 404", gNoKey.status === 404);

  // IndexNow: /<key>.txt serve a chave; sem env, a rota não existe
  const iKey = "a1b2c3d4e5f6a7b8c9d0";
  const iRes = await worker.fetch({ url: SITE + "/" + iKey + ".txt" }, { INDEXNOW_KEY: iKey }, {});
  check("indexnow key 200", iRes.status === 200);
  check("indexnow body", (await iRes.text()).trim() === iKey);
  const iNoKey = await worker.fetch({ url: SITE + "/" + iKey + ".txt" }, {}, {});
  check("indexnow sem env nao vaza chave", !(await iNoKey.text()).includes(iKey));

  // sitemap.xml
  const smRes = await worker.fetch({ url: SITE + "/sitemap.xml" }, {}, {});
  const sm = await smRes.text();
  check("sitemap xml header", sm.startsWith("<?xml"));
  check("sitemap home loc", sm.includes("<loc>" + SITE + "/</loc>"));
  check("sitemap home lastmod", /<loc>https:\/\/exemplo\.workers\.dev\/<\/loc>\s*<lastmod>\d{4}-\d{2}-\d{2}<\/lastmod>/.test(sm));
  check("sitemap post loc", sm.includes(`<loc>${SITE}/post/roteiro-de-3-dias-em-gramado/</loc>`));
  check("sitemap lastmod YYYY-MM-DD", /<lastmod>\d{4}-\d{2}-\d{2}<\/lastmod>/.test(sm));
  check("sitemap lastmod sem horario", !/T\d{2}/.test(sm));
  check("sitemap sobre", sm.includes("<loc>" + SITE + "/sobre</loc>"));
  check("sitemap privacidade", sm.includes("<loc>" + SITE + "/privacidade</loc>"));
  check("sitemap sem paginacao", !sm.includes("/page/")); // paginacao fora do sitemap (auditoria)
  check("sitemap categorias", sm.includes("<loc>" + SITE + "/categorias</loc>") && sm.includes("<loc>" + SITE + "/categoria/roteiros/</loc>"));
  check("sitemap tag gramado", sm.includes("<loc>" + SITE + "/tag/gramado/</loc>"));
  check("sitemap tag acentuada encoded", sm.includes("<loc>" + SITE + "/tag/serra-ga%C3%BAcha/</loc>"));
  check("sitemap sem changefreq", !sm.includes("<changefreq>"));
  check("sitemap cache 1 dia", (smRes.headers.get("Cache-Control") || "").includes("max-age=86400"));

  // Páginas institucionais
  const sobreRes = await worker.fetch({ url: SITE + "/sobre" }, {}, {});
  const sobre = await sobreRes.text();
  check("sobre 200", sobreRes.status === 200);
  check("sobre autor", sobre.includes("Lucas"));
  check("sobre sem IA", !/intelig[êe]ncia artificial|\bIA\b/.test(sobre));
  check("sobre canonical", sobre.includes('rel="canonical" href="' + SITE + "/sobre\""));

  const privRes = await worker.fetch({ url: SITE + "/privacidade" }, {}, {});
  const priv = await privRes.text();
  check("privacidade 200", privRes.status === 200);
  check("privacidade sem cookies proprios rastreamento", priv.includes("cookies próprios de rastreamento"));
  check("privacidade LGPD", priv.includes("LGPD"));
  check("privacidade afiliado", priv.includes("afiliado"));

  // Painel admin (rota obscura; a antiga /admin deve responder 404)
  const oldAdmin = await worker.fetch(new Request(SITE + "/admin"), {}, {});
  check("admin antigo 404", oldAdmin.status === 404);

  // Painel admin removido: rotas comuns e rota antiga retornam 404
  const adminOld404 = await worker.fetch(new Request(SITE + "/admin"), {}, {});
  check("admin antigo 404", adminOld404.status === 404);
  const adminRemoved404 = await worker.fetch(new Request(SITE + "/painel-interno-9f3k7q2x"), {}, {});
  check("admin removido 404", adminRemoved404.status === 404);

  // Falha da API na home deve retornar 503 (para acionar KV-STALE) e nao cachear pagina vazia
  const prevFetchHomeErr = globalThis.fetch;
  globalThis.fetch = async () => new Response("error", { status: 500 });
  const homeErrRes = await worker.fetch(new Request(SITE + "/"), {}, {});
  globalThis.fetch = prevFetchHomeErr;
  check("home erro api retorna 503 sem cache vazio", homeErrRes.status === 503);

  // Teste de resiliência de borda: Fallback stale-while-revalidate no cold start do Render
  const cacheStore = new Map();
  const mockCache = {
    async match(req) {
      const u = typeof req === "string" ? req : req.url;
      const hit = cacheStore.get(u);
      return hit ? hit.clone() : null;
    },
    async put(req, res) {
      const u = typeof req === "string" ? req : req.url;
      cacheStore.set(u, res.clone());
    },
  };
  globalThis.caches = { default: mockCache };

  const ctxMock = { waitUntil(p) { return p; } };
  // 1. Acesso normal grava em cache e snapshot
  const okRes = await worker.fetch(new Request(SITE + "/post/roteiro-de-3-dias-em-gramado/"), {}, ctxMock);
  check("edge cache primeira carga 200", okRes.status === 200);

  // 2. Simula expiração do cache primário, mantendo apenas o snapshot de segurança
  const snapKey = [...cacheStore.keys()].find(k => k.includes("__snap=1"));
  const snapVal = cacheStore.get(snapKey);
  cacheStore.clear();
  if (snapKey && snapVal) cacheStore.set(snapKey, snapVal);

  // 3. Simula falha/cold start da API externa (502 Gateway Timeout)
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async () => jsonResponse({ detail: "Render cold start" }, 502);

  const staleRes = await worker.fetch(new Request(SITE + "/post/roteiro-de-3-dias-em-gramado/"), {}, ctxMock);
  check("edge cold start fallback status 200", staleRes.status === 200);
  check("edge cold start header stale", staleRes.headers.get("X-Cache") === "STALE");

  // Restaura ambiente
  globalThis.fetch = originalFetch;
  delete globalThis.caches;

  // ===== Fase 2: Monetização, Transparência, CSP dinâmico, Analytics e White Label =====
  const transRes = await worker.fetch(new Request(SITE + "/transparencia"), {}, {});
  const transHtml = await transRes.text();
  check("fase2 transparencia 200", transRes.status === 200);
  check("fase2 transparencia frase amazon", transHtml.includes("Como associado da Amazon, ganho com compras qualificadas"));
  check("fase2 transparencia link privacidade", transHtml.includes('href="/privacidade"'));
  check("fase2 sitemap inclui transparencia", sm.includes("<loc>" + SITE + "/transparencia</loc>"));
  check("fase2 llms inclui transparencia", llms.includes("/transparencia"));
  check("fase2 footer inclui transparencia", home.includes('href="/transparencia"'));
  check("fase2 post frase amazon kit", post.includes("Como associado da Amazon, ganho com compras qualificadas"));

  // Cobertura sem offer links configurados não exibe botões genéricos
  const nacSemEnv = await (await worker.fetch(new Request(SITE + "/post/maceio-nacional/"), {}, {})).text();
  check("fase2 sem links nao inventa cta", !nacSemEnv.includes('class="aff-box'));

  // Nacional com env configurado: exibe apenas liberados/cobertos e omite internacionais/bloqueados
  const affEnv = {
    TRAVELPAYOUTS_MARKER: "574770",
    TP_LINK_AVIASALES: "https://www.aviasales.com/search/{IATA}",
    TP_LINK_KLOOK: "https://www.klook.com/pt-BR/city/test/",
    TP_LINK_GETTRANSFER: "https://gettransfer.com/pt",
    TP_LINK_AIRALO: "https://www.airalo.com/pt-br",
    TP_LINK_COMPENSAIR: "https://www.compensair.com/",
  };
  const nacRes = await worker.fetch(new Request(SITE + "/post/maceio-nacional/"), affEnv, {});
  const nacHtml = await nacRes.text();
  check("fase2 nacional voos pos como chegar", nacHtml.indexOf("Voos para MCZ") > nacHtml.indexOf("Como chegar em Maceió"));
  check("fase2 nacional sem cta antes h1", nacHtml.indexOf('<aside class="aff-box') > nacHtml.indexOf("<h1"));
  check("fase2 nacional sub_id padronizado", nacHtml.includes("sub_id=maceio-nacional_como_chegar_aviasales"));
  check("fase2 nacional marker preservado", nacHtml.includes("marker=574770"));
  check("fase2 nacional iata hidratado", nacHtml.includes("/search/MCZ"));
  check("fase2 nacional rel sponsored", nacHtml.includes('rel="sponsored nofollow noopener"'));
  check("fase2 nacional data-tp-skip", nacHtml.includes('data-tp-skip="1"'));
  check("fase2 nacional oculta esim e compensair", !nacHtml.includes("airalo.com") && !nacHtml.includes("compensair.com"));
  check("fase2 nacional oculta bloqueados", !/(booking\.com|trip\.com|musement\.com|ekta\.io)/.test(nacHtml));
  check("fase2 nacional divulgacao afiliado", nacHtml.includes("alguns links desta página são de afiliados"));
  check("fase2 nacional resumo no fim", nacHtml.includes("Resumo de reservas para este roteiro"));
  check("fase2 drive unico", (nacHtml.match(/emrld\.ltd\/NTc0Nzcw\.js\?t=574770/g) || []).length === 1);

  // Internacional libera Airalo e Compensair com nota obrigatoria
  const intlRes = await worker.fetch(new Request(SITE + "/post/lisboa-internacional/"), affEnv, {});
  const intlHtml = await intlRes.text();
  check("fase2 intl libera airalo", intlHtml.includes("airalo.com") && intlHtml.includes("sub_id=lisboa-internacional_internacional_airalo"));
  check("fase2 intl libera compensair", intlHtml.includes("compensair.com") && intlHtml.includes("não substituem seguro-saúde"));

  // Não exibe e-mail de contato nem placeholder mesmo com CONTACT_EMAIL no env
  const extractMain = (html) => (html.match(/<main[\s\S]*?<\/main>/i) || [html])[0];
  const emailRegex = /[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}/i;
  check("fase2 privacidade sem email nem placeholder", !priv.includes("publicado em breve") && !priv.includes("mailto:") && !emailRegex.test(extractMain(priv)));
  const privEmailHtml = await (await worker.fetch(new Request(SITE + "/privacidade"), { CONTACT_EMAIL: "contato@exemplo.com" }, {})).text();
  check("fase2 privacidade oculta email env", !privEmailHtml.includes("mailto:") && !emailRegex.test(extractMain(privEmailHtml)));
  check("fase2 transparencia oculta email env", !transHtml.includes("publicado em breve") && !transHtml.includes("mailto:") && !emailRegex.test(extractMain(transHtml)));

  // Analytics Plausible + GA4 (LGPD consentimento) + CSP dinâmico
  const plRes = await worker.fetch(new Request(SITE + "/"), { ANALYTICS_PROVIDER: "plausible", PLAUSIBLE_DOMAIN: "exemplo.workers.dev" }, {});
  const plHtml = await plRes.text();
  const plCsp = plRes.headers.get("Content-Security-Policy") || "";
  check("fase2 plausible script", plHtml.includes("https://plausible.io/js/script.js"));
  check("fase2 plausible csp", plCsp.includes("https://plausible.io"));

  const gaRes = await worker.fetch(new Request(SITE + "/"), { ANALYTICS_PROVIDER: "ga4", GA4_MEASUREMENT_ID: "G-TEST123" }, {});
  const gaHtml = await gaRes.text();
  const gaCsp = gaRes.headers.get("Content-Security-Policy") || "";
  check("fase2 ga4 banner lgpd", gaHtml.includes('id="lgpd-consent"'));
  check("fase2 ga4 nao carrega gtag sem aceite", !gaHtml.includes('<script async src="https://www.googletagmanager.com'));
  check("fase2 ga4 csp", gaCsp.includes("https://www.googletagmanager.com"));

  // Validar SHA-256 dinamico de todos scripts inline no post nacional
  const inlineMatches = [...nacHtml.matchAll(/<script>(?!.*type="application\/ld\+json")([\s\S]*?)<\/script>/g)];
  const nacCsp = nacRes.headers.get("Content-Security-Policy") || "";
  let allInlineHashed = inlineMatches.length >= 2;
  for (const m of inlineMatches) {
    const dg = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(m[1]));
    const tok = `sha256-${btoa(String.fromCharCode(...new Uint8Array(dg)))}`;
    if (!nacCsp.includes(`'${tok}'`)) allInlineHashed = false;
  }
  check("fase2 csp dinamico bate com todos scripts inline", allInlineHashed);

  // White Label opcional: desligado por padrao, pt-BR/BRL quando ativo sem duplicar Drive
  check("fase2 whitelabel desligado por padrao", !nacHtml.includes('class="wl-slot'));
  const wlHtml = await (await worker.fetch(new Request(SITE + "/post/maceio-nacional/"), {
    ...affEnv,
    TRAVELPAYOUTS_WHITELABEL_URL: "https://wl.tp.media/search",
  }, {})).text();
  check("fase2 whitelabel pt-BR e BRL", wlHtml.includes("locale=pt-BR") && wlHtml.includes("currency=BRL"));
  check("fase2 whitelabel fallback e nao duplica drive", wlHtml.includes("Abrir buscador") && (wlHtml.match(/emrld\.ltd\/NTc0Nzcw\.js\?t=574770/g) || []).length === 1);

  // ===== Fechamento da Revisão da Fase 2 =====
  const tpx1 = buildAffiliateUrl("https://aviasales.tpx.lv/DemoCode1", {
    slug: "maceio-nacional", position: "como_chegar", programId: "aviasales", marker: "574770",
  });
  const tpx2 = buildAffiliateUrl("https://klook.tpx.lv/DemoCode2", {
    slug: "maceio-nacional", position: "passeios", programId: "klook", marker: "574770",
  });
  const tpxNoDup = buildAffiliateUrl("https://klook.tpx.lv/DemoCode2?sub_id=custom_id", {
    slug: "maceio-nacional", position: "passeios", programId: "klook", marker: "574770",
  });
  check("rev2 tpx.lv preserva link + sub_id sem marker extra", tpx1 === "https://aviasales.tpx.lv/DemoCode1?sub_id=maceio-nacional_como_chegar_aviasales" && tpx2 === "https://klook.tpx.lv/DemoCode2?sub_id=maceio-nacional_passeios_klook");
  check("rev2 tpx.lv nao duplica sub_id", tpxNoDup === "https://klook.tpx.lv/DemoCode2?sub_id=custom_id");

  const disabledIds = Object.values(AFFILIATE_PROGRAMS).filter((p) => !p.enabled).map((p) => p.id);
  check("rev2 29 desativados sem duplicidade e booking off", disabledIds.length === 29 && new Set(disabledIds).size === 29 && HOTEL_BOOKING_ENABLED === false && ["booking", "agoda", "expedia", "hotellook", "hostelworld"].every((id) => AFFILIATE_PROGRAMS[id].enabled === false));

  check("rev2 drive lgpd e unico", DRIVE_INLINE.includes('tp-consent') && DRIVE_INLINE.includes('tp:consent-granted') && DRIVE_INLINE.includes('data-tp-drive="1"'));
  const autoGaHtml = await (await worker.fetch(new Request(SITE + "/"), { GA4_MEASUREMENT_ID: "G-AUTOTEST1" }, {})).text();
  check("rev2 ga4 auto-ativo quando GA4_MEASUREMENT_ID setado", autoGaHtml.includes('id="lgpd-consent"') && autoGaHtml.includes('G-AUTOTEST1') && autoGaHtml.includes('tp:consent-granted'));

  // ===== Fase 3: UI/UX Mobile-First, Confiança E-E-A-T, Descoberta e Newsletter =====
  check("fase3 toc mobile recolhivel e desktop sticky", post.includes('class="card toc toc-mobile') && post.includes('toc-sticky p-3 d-none d-lg-block'));
  check("fase3 resumo rapido oculto sem structured_meta", !post.includes('class="quick-summary'));
  check("fase3 pubmed oculto em post urbano", !post.includes('scientific-references'));

  const natHtml = await (await worker.fetch(new Request(SITE + "/post/trilha-chapada/"), {}, {})).text();
  check("fase3 resumo rapido renderizado com structured_meta", natHtml.includes('class="quick-summary') && natHtml.includes('Alto Paraíso de Goiás · GO') && natHtml.includes('R$ 300/dia'));
  check("fase3 fontes oficiais e pubmed em ecoturismo", natHtml.includes('Fontes oficiais de referência') && natHtml.includes('https://www.gov.br/icmbio/') && natHtml.includes('scientific-references'));
  check("fase3 editorial sem autor, share topo/fim, voltar ao topo e relacionados", post.includes('Informações editoriais') && !post.includes('Sobre o autor') && !post.includes('Lucas Emmanuel') && (post.match(/data-copy-url=/g) || []).length === 2 && post.includes('id="back-to-top"') && (post.match(/Ler artigo completo/g) || []).length >= 3);

  const searchHtml = await (await worker.fetch(new Request(SITE + "/buscar?q=Gramado"), {}, {})).text();
  check("fase3 busca SSR", searchHtml.includes('data-track-search="1"') && searchHtml.includes('Roteiro de 3 Dias em Gramado'));
  const catHtml = await (await worker.fetch(new Request(SITE + "/categoria/roteiros/"), {}, {})).text();
  check("fase3 categorias SSR", catHtml.includes('Roteiros') && catHtml.includes('/categorias'));
  const destRes = await worker.fetch(new Request(SITE + "/destino/gramado/"), {}, {});
  check("fase3 hub destino redireciona 301 para tag", destRes.status === 301 && destRes.headers.get("Location") === SITE + "/tag/gramado/");

  const nlRemoved = await worker.fetch(new Request(SITE + "/newsletter", {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: "email=viajante%40exemplo.com&consent_lgpd=1",
  }), {}, {});
  check("newsletter removida retorna 404", nlRemoved.status === 404);

  // Validar SHA-256 dinamico tambem no post de ecoturismo
  const natScripts = [...natHtml.matchAll(/<script>(?!.*type="application\/ld\+json")([\s\S]*?)<\/script>/g)];
  const natResObj = await worker.fetch(new Request(SITE + "/post/trilha-chapada/"), {}, {});
  const natCsp = natResObj.headers.get("Content-Security-Policy") || "";
  let natHashed = natScripts.length >= 2;
  for (const m of natScripts) {
    const dg = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(m[1]));
    const tok = `sha256-${btoa(String.fromCharCode(...new Uint8Array(dg)))}`;
    if (!natCsp.includes(`'${tok}'`)) natHashed = false;
  }
  check("fase3 csp dinamico bate em todos scripts", natHashed);

  // ===== Fase 4: SEO Técnico, compact=true, Anti-duplicação, Imagens e KV Cache =====
  check("fase4 iata ORD e MDW liberados", VALID_IATA_CODES.has("ORD") && VALID_IATA_CODES.has("MDW"));
  // Whitelist cobre todos os destinos da fila global (destinations.rs) com
  // IATA corrigido 28/12/2026; sem isso parseTravelMeta zerava o código.
  check(
    "iata whitelist cobre destinos corrigidos",
    ["MEL", "RAK", "AKL", "ZQN", "OOL", "CAI", "LXR", "ZNZ", "NBO", "MRU", "AMM", "DPS", "HAN", "SAI", "VIE", "BER", "PRG", "DUB", "DBV", "FAO", "SVQ", "YVR", "YUL", "GDN", "HKT"].every((c) => VALID_IATA_CODES.has(c))
  );

  const listUrls = fetchedApiUrls.filter((u) => u.includes("/posts?"));
  check("fase4 home/rss/llms compact=true e sitemap minimal=true", listUrls.length >= 4 && listUrls.every((u) => u.includes("compact=true") || u.includes("minimal=true")) && listUrls.some((u) => u.includes("minimal=true")));

  fetchedApiUrls.length = 0;
  await worker.fetch(new Request(SITE + "/tag/gramado/"), {}, {});
  check("fase4 tag page consulta api com tag e compact=true", fetchedApiUrls.some((u) => u.includes("compact=true") && u.includes("tag=gramado")));

  const gscEnvHtml = await (await worker.fetch(new Request(SITE + "/"), { GOOGLE_SITE_VERIFICATION: "ENV_GSC_TOKEN" }, {})).text();
  const gscEmptyHtml = await (await worker.fetch(new Request(SITE + "/"), { GOOGLE_SITE_VERIFICATION: "" }, {})).text();
  check("fase4 gsc configuravel via env", gscEnvHtml.includes('content="ENV_GSC_TOKEN"') && !gscEmptyHtml.includes('name="google-site-verification"'));

  check("fase4 twitter e article meta tags", post.includes('name="twitter:title"') && post.includes('name="twitter:description"') && post.includes('property="article:published_time"') && post.includes('property="article:modified_time"'));
  check("fase4 FAQPage so quando ha FAQ real", post.includes('"@type":"FAQPage"') && !nacHtml.includes('"@type":"FAQPage"'));

  const tagEmptyRes = await worker.fetch(new Request(SITE + "/tag/nao-existe/"), {}, {});
  const catEmptyRes = await worker.fetch(new Request(SITE + "/categoria/vazia/"), {}, {});
  const destHubRes = await worker.fetch(new Request(SITE + "/destino/gramado/"), {}, {});
  check("fase4 hubs vazios ou duplicados tem noindex", tagEmptyRes.headers.get("X-Robots-Tag") === "noindex, follow" && catEmptyRes.headers.get("X-Robots-Tag") === "noindex, follow" && destHubRes.status === 301 && destHubRes.headers.get("Location") === SITE + "/tag/gramado/");

  check("fase4 imagens relacionadas com width height decoding", post.includes('width="960" height="540" loading="lazy" decoding="async"'));

  // Cache KV opcional (BLOG_CACHE) + fallback KV-STALE
  const kvMap = new Map();
  const mockKv = {
    async get(k) { return kvMap.get(k) ?? null; },
    async put(k, v) { kvMap.set(k, v); },
  };
  const kvEnv = { BLOG_CACHE: mockKv };
  const kvPending = [];
  const kvCtx = { waitUntil(p) { kvPending.push(Promise.resolve(p)); return p; } };
  const kvMiss = await worker.fetch(new Request(SITE + "/post/roteiro-de-3-dias-em-gramado/"), kvEnv, kvCtx);
  await Promise.all(kvPending);
  const kvHit = await worker.fetch(new Request(SITE + "/post/roteiro-de-3-dias-em-gramado/"), kvEnv, kvCtx);
  check("fase4 kv cache miss depois hit", kvMiss.status === 200 && kvHit.status === 200 && kvHit.headers.get("X-Cache") === "KV-HIT");

  // Envelhece a entrada KV (passa das 6h frescas) e simula erro 502 da API -> KV-STALE
  for (const [k, v] of [...kvMap.entries()]) {
    if (k.startsWith("kv:v19:")) {
      const entry = JSON.parse(v);
      entry.ts = Date.now() - 7 * 60 * 60 * 1000;
      kvMap.set(k, JSON.stringify(entry));
    }
  }
  const origFetchKv = globalThis.fetch;
  globalThis.fetch = async () => jsonResponse({ detail: "Render down" }, 502);
  const kvStale = await worker.fetch(new Request(SITE + "/post/roteiro-de-3-dias-em-gramado/"), kvEnv, kvCtx);
  globalThis.fetch = origFetchKv;
  check("fase4 kv fallback stale 200", kvStale.status === 200 && kvStale.headers.get("X-Cache") === "KV-STALE");

  // SWR: entrada vencida servida na hora e renovada em background (waitUntil)
  await Promise.all(kvPending.splice(0));
  const kvAfterSwr = await worker.fetch(new Request(SITE + "/post/roteiro-de-3-dias-em-gramado/"), kvEnv, kvCtx);
  await Promise.all(kvPending.splice(0));
  check("perf kv swr serve stale e renova", kvAfterSwr.status === 200);

  // CSS fora do HTML: rota própria imutável, página só linka
  const cssRes = await worker.fetch(new Request(SITE + "/assets/site-v14.css"), {}, {});
  const cssBody = await cssRes.text();
  check("perf css externo imutavel", cssRes.status === 200 && (cssRes.headers.get("Cache-Control") || "").includes("immutable") && cssBody.includes(".consent-bar"));
  check("perf html sem style inline", home.includes('<link rel="stylesheet" href="/assets/site-v14.css">') && !home.includes("<style>"));

  // ===== BUG GA4 & Consentimento LGPD: CSP regional, Gerenciar cookies e Execução DOM real =====
  const gaPostRes = await worker.fetch(new Request(SITE + "/post/maceio-nacional/"), {
    ...affEnv,
    GA4_MEASUREMENT_ID: "G-TEST123",
  }, {});
  const gaPostHtml = await gaPostRes.text();
  const gaPostCsp = gaPostRes.headers.get("Content-Security-Policy") || "";
  check("ga4 csp connect-src regional", gaPostCsp.includes("https://*.google-analytics.com") && gaPostCsp.includes("https://*.analytics.google.com") && gaPostCsp.includes("https://www.googletagmanager.com"));
  check("ga4 gerenciar cookies no rodape e privacidade", gaHtml.includes('data-open-consent="1"') && gaHtml.includes("Gerenciar cookies") && priv.includes('data-open-consent="1"') && priv.includes("Gerenciar cookies"));

  const gaScripts = [...gaPostHtml.matchAll(/<script>(?!.*type="application\/ld\+json")([\s\S]*?)<\/script>/g)].map((m) => m[1]);
  let gaAllHashed = gaScripts.length >= 2;
  for (const sc of gaScripts) {
    const dg = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(sc));
    const tok = `sha256-${btoa(String.fromCharCode(...new Uint8Array(dg)))}`;
    if (!gaPostCsp.includes(`'${tok}'`)) gaAllHashed = false;
  }
  check("ga4 csp dinamico bate em todos scripts inline", gaAllHashed);

  // Simulador mínimo de browser: scripts rodam no <head> (readyState="loading", body ainda nulo) e depois dispara DOMContentLoaded
  function runConsentSim(initialConsent = null) {
    const storageMap = new Map();
    if (initialConsent !== null) storageMap.set("tp-consent", initialConsent);
    const localStorage = {
      getItem: (k) => (storageMap.has(k) ? storageMap.get(k) : null),
      setItem: (k, v) => storageMap.set(k, String(v)),
    };
    const appendedScripts = [];
    const docListeners = new Map();
    const winListeners = new Map();
    const banner = { hidden: true };
    const acceptBtn = { onclick: null, focused: false, focus() { this.focused = true; } };
    const declineBtn = { onclick: null };
    const openBtn = { closest: (sel) => (sel === "[data-open-consent]" ? openBtn : null) };
    const affLink = { dataset: { affProgram: "aviasales", affPos: "como_chegar" }, closest: (sel) => (sel === "[data-aff-program]" ? affLink : null) };
    const windowObj = {
      location: { href: SITE + "/post/maceio-nacional/" },
      addEventListener(ev, fn) { if (!winListeners.has(ev)) winListeners.set(ev, []); winListeners.get(ev).push(fn); },
      dispatchEvent(ev) { for (const fn of winListeners.get(ev.type || ev) || []) fn(ev); },
      matchMedia: () => ({ matches: false }),
    };
    const documentObj = {
      readyState: "loading",
      documentElement: { dataset: {} },
      head: { appendChild: (s) => appendedScripts.push(s) },
      createElement: () => ({ dataset: {} }),
      getElementById: (id) => {
        if (documentObj.readyState === "loading") return null; // simula <head> antes do <body>
        if (id === "lgpd-consent") return banner;
        if (id === "lgpd-accept") return acceptBtn;
        if (id === "lgpd-decline") return declineBtn;
        return null;
      },
      querySelector: (sel) => (sel === 'script[data-tp-drive="1"]' ? appendedScripts.find((s) => s.dataset?.tpDrive === "1") || null : null),
      querySelectorAll: () => [],
      addEventListener(ev, fn) { if (!docListeners.has(ev)) docListeners.set(ev, []); docListeners.get(ev).push(fn); },
    };

    for (const sc of gaScripts) {
      new Function("window", "document", "localStorage", "Event", sc)(windowObj, documentObj, localStorage, class MockEv { constructor(t) { this.type = t; } });
    }
    return {
      appendedScripts,
      banner,
      acceptBtn,
      declineBtn,
      openBtn,
      affLink,
      windowObj,
      storageMap,
      fireReady() {
        documentObj.readyState = "interactive";
        for (const fn of docListeners.get("DOMContentLoaded") || []) fn();
      },
      clickDoc(target) {
        for (const fn of docListeners.get("click") || []) fn({ target, preventDefault() {} });
      },
    };
  }

  // 1) Perfil limpo: antes do aceite banner aparece após DOMContentLoaded, nenhum script carrega e affiliate_click não dispara
  const simClean = runConsentSim(null);
  check("ga4 sim limpo nao carrega antes do aceite", simClean.appendedScripts.length === 0);
  simClean.fireReady();
  check("ga4 sim limpo abre banner apos DOMContentLoaded", simClean.banner.hidden === false);
  simClean.clickDoc(simClean.affLink);
  check("ga4 sim limpo nao dispara affiliate_click sem aceite", !simClean.windowObj.dataLayer);

  // 2) Aceite LGPD carrega GA4 (com send_page_view) e Drive 1 vez, e dispara affiliate_click
  simClean.acceptBtn.onclick();
  const gaAdded = simClean.appendedScripts.filter((s) => (s.src || "").includes("googletagmanager.com/gtag/js?id=G-TEST123"));
  const driveAdded = simClean.appendedScripts.filter((s) => (s.src || "").includes("emrld.ltd/NTc0Nzcw.js?t=574770"));
  const cfgEntry = (simClean.windowObj.dataLayer || []).find((args) => args[0] === "config");
  check("ga4 sim aceite carrega gtag e drive uma vez com page_view", simClean.banner.hidden === true && simClean.storageMap.get("tp-consent") === "granted" && gaAdded.length === 1 && driveAdded.length === 1 && cfgEntry && cfgEntry[1] === "G-TEST123" && cfgEntry[2]?.send_page_view === true);
  simClean.clickDoc(simClean.affLink);
  const affEv = (simClean.windowObj.dataLayer || []).find((args) => args[0] === "event" && args[1] === "affiliate_click");
  check("ga4 sim aceite dispara affiliate_click", Boolean(affEv && affEv[2]?.program === "aviasales" && affEv[2]?.post === "maceio-nacional"));

  // Reabrir via Gerenciar cookies e aceitar de novo não duplica scripts
  simClean.clickDoc(simClean.openBtn);
  check("ga4 sim gerenciar cookies reabre banner", simClean.banner.hidden === false);
  simClean.acceptBtn.onclick();
  check("ga4 sim segundo aceite nao duplica scripts", simClean.appendedScripts.length === 2);

  // 3) Recusa LGPD não carrega nenhum dos dois e permite reabrir depois para aceitar
  const simDecline = runConsentSim(null);
  simDecline.fireReady();
  simDecline.declineBtn.onclick();
  simDecline.clickDoc(simDecline.affLink);
  check("ga4 sim recusa bloqueia ga4, drive e affiliate_click", simDecline.banner.hidden === true && simDecline.storageMap.get("tp-consent") === "denied" && simDecline.appendedScripts.length === 0 && !simDecline.windowObj.dataLayer);
  simDecline.clickDoc(simDecline.openBtn);
  check("ga4 sim recusa permite reabrir pelo gerenciar cookies", simDecline.banner.hidden === false);

  // 4) Valor antigo/inválido em tp-consent não trava banner para sempre
  const simLegacy = runConsentSim("legacy_v1");
  simLegacy.fireReady();
  check("ga4 sim valor legado reabre banner", simLegacy.banner.hidden === false && simLegacy.appendedScripts.length === 0);

  // ===== Auditoria: erros de API, paginacao, decode, escape, disclosure =====
  const page1Res = await worker.fetch(new Request(SITE + "/page/1/"), {}, {});
  check("audit page/1 301 home", page1Res.status === 301 && page1Res.headers.get("Location") === SITE + "/");
  const page99Res = await worker.fetch(new Request(SITE + "/page/99/"), {}, {});
  check("audit pagina vazia 404", page99Res.status === 404);
  const buscaRes = await worker.fetch(new Request(SITE + "/buscar"), {}, {});
  check("audit buscar no-store", (buscaRes.headers.get("Cache-Control") || "").includes("no-store"));
  const badDecodeRes = await worker.fetch(new Request(SITE + "/tag/%E0%A4%A/"), {}, {});
  check("audit decode invalido 404 sem crash", badDecodeRes.status === 404);
  const wlAuditRes = await worker.fetch(new Request(SITE + "/post/roteiro-de-3-dias-em-gramado/"), { TRAVELPAYOUTS_WHITELABEL_URL: "https://exemplo.com/buscar" }, {});
  const wlAuditHtml = await wlAuditRes.text();
  check("audit disclosure com bloco afiliado", wlAuditHtml.includes("aff-disclosure"));

  const origFetchAudit = globalThis.fetch;
  globalThis.fetch = async (input) => {
    const u = String(input);
    if (u.includes("/posts/link-amp")) return jsonResponse({ ...fakePost(), slug: "link-amp", content: "Veja [site](https://exemplo.com/?a=1&b=2) agora." });
    return jsonResponse({ error: "boom" }, 500);
  };
  const ampHtml = await (await worker.fetch(new Request(SITE + "/post/link-amp/"), {}, {})).text();
  check("audit link markdown sem escape duplo", ampHtml.includes('href="https://exemplo.com/?a=1&amp;b=2"') && !ampHtml.includes("&amp;amp;"));
  for (const rota of ["/post/qualquer/", "/sitemap.xml", "/feed.xml", "/llms.txt", "/tag/gramado/", "/categorias", "/categoria/roteiros/", "/buscar?q=gramado"]) {
    const r = await worker.fetch(new Request(SITE + rota), {}, {});
    check("audit API 500 vira 503 no-store " + rota, r.status === 503 && (r.headers.get("Cache-Control") || "").includes("no-store"));
  }
  globalThis.fetch = async () => jsonResponse({ error: "not found" }, 404);
  const nfAuditRes = await worker.fetch(new Request(SITE + "/post/nao-existe/"), {}, {});
  check("audit API 404 continua 404", nfAuditRes.status === 404);
  globalThis.fetch = origFetchAudit;

  // ===== SEO: "Leia também" ranqueia por tag + boost Tier A e retenta 500 =====
  const origFetchSeo = globalThis.fetch;
  let seoPoolCalls = 0;
  globalThis.fetch = async (input) => {
    const u2 = String(input);
    if (u2.includes("/posts/guia-japao-seo")) {
      return jsonResponse({ ...fakePost(), id: 201, slug: "guia-japao-seo", title: "Guia Japão SEO", tags: ["Japão", "viagem"], related_post: null });
    }
    if (u2.includes("/posts?status=published")) {
      seoPoolCalls++;
      if (seoPoolCalls === 1) return jsonResponse({ detail: "Erro interno" }, 500); // 500 intermitente da API
      const cand = (id, slug, title, tags) => ({ ...fakePost(), id, slug, title, tags, related_post: null });
      return jsonResponse([
        cand(202, "recente-sem-relacao", "Recente Sem Relação", ["ubatuba"]),
        cand(203, "kyoto-japao-templos-tradicoes-e-a-melhor-epoca", "Kyoto Tier A", ["kyoto", "japão", "viagem"]),
        cand(204, "roteiro-de-3-dias-em-lisboa-bairros-mirantes-e-batevoltas", "Lisboa Tier A", ["lisboa", "roteiro"]),
        cand(205, "outro-sem-relacao", "Outro Sem Relação", ["manaus"]),
      ]);
    }
    return jsonResponse({ error: "not found" }, 404);
  };
  const seoHtml = await (await worker.fetch(new Request(SITE + "/post/guia-japao-seo/"), {}, {})).text();
  globalThis.fetch = origFetchSeo;
  const seoRel = seoHtml.slice(seoHtml.indexOf('aria-label="Leia também"'));
  check("seo retry 500 da API", seoPoolCalls >= 2);
  check("seo leia tambem tier-a primeiro", seoRel.indexOf("Kyoto Tier A") !== -1 && seoRel.indexOf("Kyoto Tier A") < seoRel.indexOf("Lisboa Tier A") && seoRel.indexOf("Lisboa Tier A") < seoRel.indexOf("Recente Sem Relação"));
  check("seo leia tambem corta em 3", !seoRel.includes("Outro Sem Relação"));

  // ===== Item 10: /post/sem-titulo/ = 410 Gone e fora do sitemap =====
  fetchedApiUrls.length = 0;
  const goneRes = await worker.fetch(new Request(SITE + "/post/sem-titulo/"), {}, {});
  check("sem-titulo 410 Gone", goneRes.status === 410);
  check("sem-titulo noindex", goneRes.headers.get("X-Robots-Tag") === "noindex, follow");
  const goneNoSlashRes = await worker.fetch(new Request(SITE + "/post/sem-titulo"), {}, {});
  check("sem-titulo sem barra final 410", goneNoSlashRes.status === 410);
  check("sem-titulo nao consulta a API", !fetchedApiUrls.some((u) => u.includes("/posts/sem-titulo")));

  // Mesmo se a API ainda listar o post publicado, o sitemap não pode incluí-lo.
  posts.push({ ...fakePost(), id: 999, slug: "sem-titulo", title: "Sem título" });
  try {
    const smGone = await (await worker.fetch(new Request(SITE + "/sitemap.xml"), {}, {})).text();
    check("sitemap sem sem-titulo", !smGone.includes("/post/sem-titulo/"));
    check("sitemap mantem posts validos apos filtro", smGone.includes("/post/roteiro-de-3-dias-em-gramado/"));
  } finally {
    posts.pop();
  }

  // ===== CodeQL 16-19: script inline nao fecha com valor malicioso; unescape 1 passada =====
  const origFetchXss = globalThis.fetch;
  globalThis.fetch = async (input, init) => {
    if (String(input).includes("/posts/xss-slug")) {
      return jsonResponse({ ...fakePost(), id: 301, slug: "xss-slug", title: "Titulo </script><script>alert(2)</script>", content: "Veja [site](https://exemplo.com/?a=&lt;b) agora." });
    }
    return origFetchXss(input, init);
  };
  const xssRes = await worker.fetch(new Request(SITE + "/post/xss-slug/"), { GA4_MEASUREMENT_ID: "G-X</script><script>alert(3)</script>", TRAVELPAYOUTS_DRIVE_SRC: "https://exemplo.com/d.js?a=</script>" }, {});
  const xssHtml = await xssRes.text();
  globalThis.fetch = origFetchXss;
  check("codeql pagina xss renderiza 200", xssRes.status === 200 && xssHtml.includes("pSlug"));
  check("codeql pSlug presente", xssHtml.includes('var pSlug="xss-slug"'));
  check("codeql titulo json-ld nao fecha script", !xssHtml.includes("alert(2)</script>"));
  check("codeql ga4 id nao fecha script", !xssHtml.includes("alert(3)</script>"));
  check("codeql drive src nao fecha script", !xssHtml.includes("a=</script>") && xssHtml.includes("a=\\u003c/script\\u003e"));
  check("codeql unescape sem duplo decode", xssHtml.includes('href="https://exemplo.com/?a=&amp;lt;b"') && !xssHtml.includes('href="https://exemplo.com/?a=&lt;b"'));

  process.exit(failures ? 1 : 0);
}

run();