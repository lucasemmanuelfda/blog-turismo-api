/**
 * Registro central de programas de afiliados e renderização SSR sem bloqueios de CLS.
 * Mantém feature flags explícitas para os 25 programas liberados e bloqueio rígido
 * para programas não liberados na conta Travelpayouts (conferido em 12/12/2026).
 */

export const HOTEL_BOOKING_ENABLED = false;

export const BLOCKED_AFFILIATE_DOMAINS = [
  "booking.com",
  "agoda.com",
  "expedia.com",
  "hotellook.com",
  "hostelworld.com",
  "tripadvisor.com",
  "rentalcars.com",
  "discovercars.com",
  "vipcars.com",
  "cars-scanner.com",
  "ratehawk.com",
  "wayaway.io",
  "cheapoair.com",
  "onetravel.com",
  "12go.asia",
  "rome2rio.com",
  "omio.com",
  "busbud.com",
  "goopti.com",
  // Desativados / ainda não liberados no painel (12/12/2026)
  "trip.com",
  "qatarairways.com",
  "airserbia.com",
  "airarabia.com",
  "musement.com",
  "tripster.ru",
  "tripster.com",
  "ticketnetwork.com",
  "ektainsurance.com",
  "ekta.io",
  "ektatraveling.com",
  "visitorscoverage.com",
  "jetpacglobal.com",
];

// Whitelist curada de códigos IATA comerciais válidos (Brasil + principais internacionais)
export const VALID_IATA_CODES = new Set([
  "GRU", "CGH", "VCP", "GIG", "SDU", "BSB", "CNF", "SSA", "REC", "FOR",
  "MCZ", "NAT", "JPA", "AJU", "SLZ", "THE", "BEL", "MAO", "CWB", "POA",
  "FLN", "VIX", "GYN", "CGB", "CGR", "IGU", "BPS", "IOS", "FEN", "NVT",
  "JOI", "LDB", "MGF", "XAP", "PMW", "PVH", "RBR", "BVB", "MCP", "STM",
  "JDO", "PNZ", "PHB",
  "LIS", "OPO", "MAD", "BCN", "CDG", "LHR", "FCO", "MXP", "AMS", "FRA",
  "MUC", "ZRH", "ATH", "IST", "DXB", "DOH", "MIA", "MCO", "JFK", "EWR",
  "LAX", "SFO", "LAS", "ORD", "MDW", "YYZ", "MEX", "CUN", "EZE", "AEP", "BRC", "MVD",
  "SCL", "LIM", "CUZ", "BOG", "CTG", "PTY", "PUJ", "NRT", "HND", "KIX",
  "ICN", "BKK", "SIN", "SYD", "CPT", "JNB",
  // Destinos da fila global (destinations.rs) com aeroporto próprio/gateway
  // correto — sem estes códigos o parseTravelMeta zerava o iata_code e o
  // botão Aviasales nunca hidratava {IATA} (correção 28/12/2026).
  "FAO", "SVQ", "FLR", "VCE", "EDI", "PRG", "VIE", "BER", "JTR", "ASR",
  "DUB", "DBV", "GDN", "MDZ", "CJC", "PUQ", "MDE", "UYU", "UIO", "YVR",
  "YUL", "CNX", "KBV", "HKT", "DPS", "HAN", "SAI", "AMM", "RAK", "CAI",
  "LXR", "ZNZ", "MRU", "NBO", "MEL", "AKL", "ZQN", "OOL",
]);

export const AFFILIATE_PROGRAMS = {
  // ===== 25 Programas liberados (enabled: true) =====
  aviasales: { id: "aviasales", name: "Aviasales", slot: "flights", envKey: "TP_LINK_AVIASALES", cta: "Buscar voos no Aviasales", enabled: true, internationalOnly: false },
  kiwi: { id: "kiwi", name: "Kiwi.com", slot: "flights", envKey: "TP_LINK_KIWI", cta: "Comparar rotas na Kiwi.com", enabled: true, internationalOnly: false },

  klook: { id: "klook", name: "Klook", slot: "tours", envKey: "TP_LINK_KLOOK", cta: "Ver ingressos na Klook", enabled: true, internationalOnly: false },
  kkday: { id: "kkday", name: "KKday", slot: "tours", envKey: "TP_LINK_KKDAY", cta: "Ver passeios na KKday", enabled: true, internationalOnly: false },
  tiqets: { id: "tiqets", name: "Tiqets", slot: "tours", envKey: "TP_LINK_TIQETS", cta: "Ver atrações na Tiqets", enabled: true, internationalOnly: false },
  wegotrip: { id: "wegotrip", name: "WeGoTrip", slot: "tours", envKey: "TP_LINK_WEGOTRIP", cta: "Ver audioguias no WeGoTrip", enabled: true, internationalOnly: false },
  gocity: { id: "gocity", name: "Go City", slot: "tours", envKey: "TP_LINK_GOCITY", cta: "Ver passes na Go City", enabled: true, internationalOnly: false },

  localrent: { id: "localrent", name: "Localrent.com", slot: "car", envKey: "TP_LINK_LOCALRENT", cta: "Alugar carro na Localrent.com", enabled: true, internationalOnly: false },
  getrentacar: { id: "getrentacar", name: "GetRentacar.com", slot: "car", envKey: "TP_LINK_GETRENTACAR", cta: "Alugar carro na GetRentacar.com", enabled: true, internationalOnly: false },
  economybookings: { id: "economybookings", name: "Economybookings", slot: "car", envKey: "TP_LINK_ECONOMYBOOKINGS", cta: "Alugar carro na Economybookings", enabled: true, internationalOnly: false },
  autoeurope: { id: "autoeurope", name: "AutoEurope", slot: "car", envKey: "TP_LINK_AUTOEUROPE", cta: "Alugar carro na AutoEurope", enabled: true, internationalOnly: false },
  qeeq: { id: "qeeq", name: "QEEQ", slot: "car", envKey: "TP_LINK_QEEQ", cta: "Ver carros na QEEQ", enabled: true, internationalOnly: false },
  bikesbooking: { id: "bikesbooking", name: "BikesBooking", slot: "car", envKey: "TP_LINK_BIKESBOOKING", cta: "Alugar bike ou moto na BikesBooking", enabled: true, internationalOnly: false },

  gettransfer: { id: "gettransfer", name: "GetTransfer.com", slot: "transfer", envKey: "TP_LINK_GETTRANSFER", cta: "Cotar transfer no GetTransfer.com", enabled: true, internationalOnly: false },
  welcomepickups: { id: "welcomepickups", name: "Welcome Pickups", slot: "transfer", envKey: "TP_LINK_WELCOMEPICKUPS", cta: "Reservar transfer na Welcome Pickups", enabled: true, internationalOnly: false },
  kiwitaxi: { id: "kiwitaxi", name: "Kiwitaxi", slot: "transfer", envKey: "TP_LINK_KIWITAXI", cta: "Reservar transfer na Kiwitaxi", enabled: true, internationalOnly: false },
  intui: { id: "intui", name: "intui.travel", slot: "transfer", envKey: "TP_LINK_INTUI", cta: "Ver transfers no intui.travel", enabled: true, internationalOnly: false },

  compensair: { id: "compensair", name: "Compensair", slot: "compensation", envKey: "TP_LINK_COMPENSAIR", cta: "Checar compensação na Compensair", enabled: true, internationalOnly: true },
  airhelp: { id: "airhelp", name: "AirHelp", slot: "compensation", envKey: "TP_LINK_AIRHELP", cta: "Checar direitos na AirHelp", enabled: true, internationalOnly: true },

  airalo: { id: "airalo", name: "Airalo", slot: "esim", envKey: "TP_LINK_AIRALO", cta: "Ver eSIM na Airalo", enabled: true, internationalOnly: true },
  yesim: { id: "yesim", name: "Yesim", slot: "esim", envKey: "TP_LINK_YESIM", cta: "Ver eSIM na Yesim", enabled: true, internationalOnly: true },
  saily: { id: "saily", name: "Saily", slot: "esim", envKey: "TP_LINK_SAILY", cta: "Ver eSIM na Saily", enabled: true, internationalOnly: true },
  gigsky: { id: "gigsky", name: "GigSky", slot: "esim", envKey: "TP_LINK_GIGSKY", cta: "Ver eSIM na GigSky", enabled: true, internationalOnly: true },
  drimsim: { id: "drimsim", name: "Drimsim", slot: "esim", envKey: "TP_LINK_DRIMSIM", cta: "Ver eSIM na Drimsim", enabled: true, internationalOnly: true },

  radicalstorage: { id: "radicalstorage", name: "Radical Storage", slot: "luggage", envKey: "TP_LINK_RADICALSTORAGE", cta: "Guardar malas na Radical Storage", enabled: true, internationalOnly: false },

  // ===== Programas bloqueados ou não liberados (enabled: false explícito) =====
  booking: { id: "booking", name: "Booking.com", slot: "hotel", envKey: "", cta: "", enabled: false, internationalOnly: false },
  agoda: { id: "agoda", name: "Agoda", slot: "hotel", envKey: "", cta: "", enabled: false, internationalOnly: false },
  expedia: { id: "expedia", name: "Expedia", slot: "hotel", envKey: "", cta: "", enabled: false, internationalOnly: false },
  hotellook: { id: "hotellook", name: "Hotellook", slot: "hotel", envKey: "", cta: "", enabled: false, internationalOnly: false },
  hostelworld: { id: "hostelworld", name: "Hostelworld", slot: "hotel", envKey: "", cta: "", enabled: false, internationalOnly: false },
  tripadvisor: { id: "tripadvisor", name: "Tripadvisor", slot: "tours", envKey: "", cta: "", enabled: false, internationalOnly: false },
  rentalcars: { id: "rentalcars", name: "Rentalcars.com", slot: "car", envKey: "", cta: "", enabled: false, internationalOnly: false },
  discovercars: { id: "discovercars", name: "DiscoverCars.com", slot: "car", envKey: "", cta: "", enabled: false, internationalOnly: false },
  vipcars: { id: "vipcars", name: "VIP Cars", slot: "car", envKey: "", cta: "", enabled: false, internationalOnly: false },
  cars_scanner: { id: "cars_scanner", name: "Cars Scanner", slot: "car", envKey: "", cta: "", enabled: false, internationalOnly: false },
  ratehawk: { id: "ratehawk", name: "RateHawk", slot: "hotel", envKey: "", cta: "", enabled: false, internationalOnly: false },
  wayaway: { id: "wayaway", name: "WayAway", slot: "flights", envKey: "", cta: "", enabled: false, internationalOnly: false },
  cheapoair: { id: "cheapoair", name: "CheapOair", slot: "flights", envKey: "", cta: "", enabled: false, internationalOnly: false },
  onetravel: { id: "onetravel", name: "OneTravel", slot: "flights", envKey: "", cta: "", enabled: false, internationalOnly: false },
  "12go": { id: "12go", name: "12Go", slot: "transfer", envKey: "", cta: "", enabled: false, internationalOnly: false },
  rome2rio: { id: "rome2rio", name: "Rome2Rio", slot: "transfer", envKey: "", cta: "", enabled: false, internationalOnly: false },
  omio: { id: "omio", name: "Omio", slot: "transfer", envKey: "", cta: "", enabled: false, internationalOnly: false },
  busbud: { id: "busbud", name: "Busbud", slot: "transfer", envKey: "", cta: "", enabled: false, internationalOnly: false },
  goopti: { id: "goopti", name: "GoOpti", slot: "transfer", envKey: "", cta: "", enabled: false, internationalOnly: false },

  trip_com: { id: "trip_com", name: "Trip.com", slot: "flights", envKey: "", cta: "", enabled: false, internationalOnly: false },
  qatarairways: { id: "qatarairways", name: "Qatar Airways", slot: "flights", envKey: "", cta: "", enabled: false, internationalOnly: false },
  airserbia: { id: "airserbia", name: "Air Serbia", slot: "flights", envKey: "", cta: "", enabled: false, internationalOnly: false },
  airarabia: { id: "airarabia", name: "Air Arabia", slot: "flights", envKey: "", cta: "", enabled: false, internationalOnly: false },
  musement: { id: "musement", name: "Musement", slot: "tours", envKey: "", cta: "", enabled: false, internationalOnly: false },
  tripster: { id: "tripster", name: "Tripster", slot: "tours", envKey: "", cta: "", enabled: false, internationalOnly: false },
  ticketnetwork: { id: "ticketnetwork", name: "TicketNetwork", slot: "tours", envKey: "", cta: "", enabled: false, internationalOnly: false },
  ekta: { id: "ekta", name: "EKTA", slot: "insurance", envKey: "", cta: "", enabled: false, internationalOnly: true },
  visitorscoverage: { id: "visitorscoverage", name: "VisitorsCoverage", slot: "insurance", envKey: "", cta: "", enabled: false, internationalOnly: true },
  jetpac: { id: "jetpac", name: "Jetpac", slot: "esim", envKey: "", cta: "", enabled: false, internationalOnly: true },
};

function escHtml(s) {
  return String(s == null ? "" : s)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

export function isBlockedUrl(rawUrl) {
  if (!rawUrl) return false;
  try {
    const host = new URL(String(rawUrl).trim()).hostname.toLowerCase();
    return BLOCKED_AFFILIATE_DOMAINS.some((d) => host === d || host.endsWith("." + d));
  } catch {
    return true;
  }
}

export function parseTravelMeta(post) {
  let raw = post && post.travel_meta;
  if (typeof raw === "string") {
    try {
      raw = raw.trim() ? JSON.parse(raw) : {};
    } catch {
      raw = {};
    }
  }
  if (!raw || typeof raw !== "object") raw = {};
  const iataCandidate = String(raw.iata_code || "").trim().toUpperCase();
  const iata_code = VALID_IATA_CODES.has(iataCandidate) ? iataCandidate : "";
  const verified_programs = Array.isArray(raw.verified_programs)
    ? [...new Set(raw.verified_programs.map((x) => String(x || "").trim().toLowerCase()).filter(Boolean))]
    : [];
  const offer_links = raw.offer_links && typeof raw.offer_links === "object" ? raw.offer_links : {};
  return {
    is_international: Boolean(raw.is_international),
    iata_code,
    verified_programs,
    verified_at: raw.verified_at ? String(raw.verified_at) : null,
    offer_links,
  };
}

export function buildSubId(slug, position, programId) {
  const clean = (v) => String(v || "").toLowerCase().replace(/[^a-z0-9_-]+/g, "-").replace(/^-+|-+$/g, "");
  return `${clean(slug) || "post"}_${clean(position) || "body"}_${clean(programId) || "tp"}`.slice(0, 120);
}

export function buildAffiliateUrl(baseUrl, { slug = "post", position = "body", programId = "tp", marker = "", iataCode = "" } = {}) {
  const raw = String(baseUrl || "").trim();
  if (!raw || !raw.startsWith("https://")) return "";
  if (raw.includes("{IATA}") || raw.includes("%7BIATA%7D")) {
    if (!iataCode) return "";
  }
  const hydrated = iataCode ? raw.replace(/\{IATA\}|%7BIATA%7D/g, iataCode) : raw;
  if (isBlockedUrl(hydrated)) return "";
  try {
    const u = new URL(hydrated);
    const host = u.hostname.toLowerCase();
    const isShortTp = host === "tpx.lv" || host.endsWith(".tpx.lv");
    const subId = buildSubId(slug, position, programId);
    if (!u.searchParams.has("sub_id")) u.searchParams.set("sub_id", subId);
    const cleanMarker = String(marker || "").trim();
    if (!isShortTp && cleanMarker && !u.searchParams.has("marker")) {
      u.searchParams.set("marker", cleanMarker);
    }
    return u.toString();
  } catch {
    return "";
  }
}

export function resolveCoveredPrograms(meta, env, slotOrSlots) {
  const slots = Array.isArray(slotOrSlots) ? slotOrSlots : [slotOrSlots];
  if (!meta.verified_programs.length) return [];
  const marker = String(env?.TRAVELPAYOUTS_MARKER || "574770").trim();
  const out = [];
  for (const id of meta.verified_programs) {
    const prog = AFFILIATE_PROGRAMS[id];
    if (!prog || !prog.enabled) continue;
    if (!slots.includes(prog.slot)) continue;
    if (prog.internationalOnly && !meta.is_international) continue;
    const rawLink = (meta.offer_links && meta.offer_links[id]) || (prog.envKey && env && env[prog.envKey]) || "";
    const url = buildAffiliateUrl(rawLink, {
      slug: meta._slug || "post",
      position: meta._position || slots[0],
      programId: prog.id,
      marker,
      iataCode: meta.iata_code,
    });
    if (!url) continue;
    out.push({ ...prog, url });
  }
  return out;
}

export function renderDisclosureBanner() {
  return `<div class="aff-disclosure small text-body-secondary mb-3" role="note" data-tp-skip="1">
  <strong>Transparência:</strong> alguns links desta página são de afiliados. O blog pode ganhar uma comissão sem custo extra para você. <a href="/transparencia" data-tp-skip="1">Saiba mais</a>.
</div>`;
}

export function renderAffiliateSlot(post, env, { slot, position, title, subtitle = "", limit = 3 } = {}) {
  const meta = parseTravelMeta(post);
  meta._slug = post?.slug || "post";
  meta._position = position || "body";
  const items = resolveCoveredPrograms(meta, env, slot).slice(0, limit);
  if (!items.length) return "";
  const hasComp = items.some((p) => p.slot === "compensation");
  const extraNote = hasComp
    ? `<p class="small text-body-secondary mb-2"><strong>Aviso importante:</strong> Compensair e AirHelp auxiliam em indenização por atraso ou cancelamento de voo; não substituem seguro-saúde internacional.</p>`
    : "";
  const buttons = items
    .map(
      (p) =>
        `<a class="btn btn-sm btn-outline-primary" href="${escHtml(p.url)}" target="_blank" rel="sponsored nofollow noopener" data-tp-skip="1" data-aff-program="${escHtml(p.id)}" data-aff-pos="${escHtml(position || "body")}">${escHtml(p.cta)}</a>`
    )
    .join("");
  return `<aside class="aff-box my-4" aria-label="${escHtml(title || "Serviços verificados")}" data-tp-skip="1">
  <div class="fw-semibold mb-1">${escHtml(title || "Serviços verificados para este destino")}</div>
  ${subtitle ? `<p class="small text-body-secondary mb-2">${escHtml(subtitle)}</p>` : ""}
  ${extraNote}
  <div class="d-flex flex-wrap gap-2">${buttons}</div>
</aside>`;
}

export function renderHotelBookingBlock(_post, _env) {
  if (!HOTEL_BOOKING_ENABLED) return "";
  return "";
}

export function renderWhiteLabelSlot(post, env) {
  const raw = String(env?.TRAVELPAYOUTS_WHITELABEL_URL || "").trim();
  if (!raw || !raw.startsWith("https://") || isBlockedUrl(raw)) return "";
  try {
    const u = new URL(raw);
    if (!u.searchParams.has("locale")) u.searchParams.set("locale", "pt-BR");
    if (!u.searchParams.has("currency")) u.searchParams.set("currency", "BRL");
    const marker = String(env?.TRAVELPAYOUTS_MARKER || "574770").trim();
    if (marker && !u.searchParams.has("marker")) u.searchParams.set("marker", marker);
    if (post?.slug && !u.searchParams.has("sub_id")) {
      u.searchParams.set("sub_id", buildSubId(post.slug, "whitelabel", "wl"));
    }
    const wlUrl = u.toString();
    return `<section class="wl-slot my-4" aria-label="Buscador de viagens" data-wl-src="${escHtml(wlUrl)}" data-tp-skip="1">
  <div class="d-flex flex-wrap align-items-center justify-content-between gap-2 mb-2">
    <span class="fw-semibold">Pesquisar opções de viagem (pt-BR · BRL)</span>
    <a class="btn btn-sm btn-outline-primary" href="${escHtml(wlUrl)}" target="_blank" rel="sponsored nofollow noopener" data-tp-skip="1" data-aff-program="whitelabel" data-aff-pos="widget">Abrir buscador</a>
  </div>
  <p class="small text-body-secondary mb-0">Carregamento sob demanda. Caso seu navegador bloqueie scripts externos, use o botão acima.</p>
</section>`;
  } catch {
    return "";
  }
}

export function renderSummaryBookingBox(post, env) {
  const meta = parseTravelMeta(post);
  meta._slug = post?.slug || "post";
  meta._position = "resumo";
  const allSlots = ["flights", "tours", "car", "transfer", "luggage", ...(meta.is_international ? ["esim", "compensation"] : [])];
  const items = resolveCoveredPrograms(meta, env, allSlots).slice(0, 6);
  if (!items.length) return "";
  const verifiedNote = meta.verified_at
    ? `<p class="small text-body-secondary mb-2">Cobertura verificada em ${escHtml(meta.verified_at)}. Valores e disponibilidade variam no parceiro.</p>`
    : "";
  const links = items
    .map(
      (p) =>
        `<a class="btn btn-sm btn-outline-primary" href="${escHtml(p.url)}" target="_blank" rel="sponsored nofollow noopener" data-tp-skip="1" data-aff-program="${escHtml(p.id)}" data-aff-pos="resumo">${escHtml(p.name)}</a>`
    )
    .join("");
  return `<section class="aff-box aff-summary mt-4" aria-label="Resumo de reservas do roteiro" data-tp-skip="1">
  <h2 class="h5 mb-2">Resumo de reservas para este roteiro</h2>
  ${verifiedNote}
  <div class="d-flex flex-wrap gap-2">${links}</div>
</section>`;
}

function insertAfterMatchingH2(html, headingRegex, snippet) {
  if (!snippet) return { html, inserted: false };
  const h2Regex = /(<h2\b[^>]*>[\s\S]*?<\/h2>)/gi;
  let match;
  while ((match = h2Regex.exec(html)) !== null) {
    const plain = match[1].replace(/<[^>]+>/g, " ").toLowerCase();
    if (headingRegex.test(plain)) {
      const pos = match.index + match[0].length;
      return {
        html: html.slice(0, pos) + "\n" + snippet + "\n" + html.slice(pos),
        inserted: true,
      };
    }
  }
  return { html, inserted: false };
}

export function injectContextualAffiliates(contentHtml, post, env) {
  if (!contentHtml) return "";
  const meta = parseTravelMeta(post);
  if (!meta.verified_programs.length) return contentHtml;

  let out = contentHtml;
  let injectedCount = 0;

  const slots = [
    {
      regex: /como chegar|voos|passagens|aeroporto|chegando/,
      opts: {
        slot: "flights",
        position: "como_chegar",
        title: meta.iata_code ? `Voos para ${meta.iata_code}` : "Voos para este destino",
        subtitle: "Compare rotas aéreas para a região.",
      },
    },
    {
      regex: /transporte|locomo|carro|transfer|aeroporto|como circular|deslocamento/,
      opts: {
        slot: ["car", "transfer"],
        position: "logistica",
        title: "Transporte e transfer na chegada",
        subtitle: "Opções com cobertura verificada para se locomover.",
      },
    },
    {
      regex: /roteiro|o que fazer|atra[çc][õo]es|passeios|dia 1|programa[çc][ãa]o/,
      opts: {
        slot: ["tours", "luggage"],
        position: "passeios",
        title: "Ingressos, passeios e apoio local",
        subtitle: "Reserve entradas antecipadas quando disponíveis.",
      },
    },
  ];

  if (meta.is_international) {
    slots.push({
      regex: /dicas|documentos|planejamento|internet|chip|esim|seguro|bagagem|imprevistos/,
      opts: {
        slot: ["esim", "compensation"],
        position: "internacional",
        title: "Conectividade (eSIM) e direitos em voos",
        subtitle: "Ferramentas úteis para viagem internacional.",
      },
    });
  }

  for (const cfg of slots) {
    const htmlSlot = renderAffiliateSlot(post, env, cfg.opts);
    if (!htmlSlot) continue;
    const prefix = injectedCount === 0 ? renderDisclosureBanner() + "\n" : "";
    const res = insertAfterMatchingH2(out, cfg.regex, prefix + htmlSlot);
    if (res.inserted) {
      out = res.html;
      injectedCount++;
    } else if (/<h2\b/i.test(out) && /como_chegar|internacional/.test(cfg.opts.position)) {
      // Fallback contextual ao fim do conteúdo se não houver título específico (nunca no 1º viewport)
      out += "\n" + prefix + htmlSlot;
      injectedCount++;
    }
  }

  return out;
}
