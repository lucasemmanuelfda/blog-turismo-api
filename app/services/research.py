"""Pesquisa gratuita na internet (Wikipedia PT, PubMed restrito a natureza e NewsAPI)."""
import logging
import re
import urllib.parse

from app.config import get_settings
from app.services import http_get_json

logger = logging.getLogger(__name__)

MAX_QUERY_LEN = 120

NATURE_KEYWORDS = {
    "trilha", "trilhas", "serra", "montanha", "altitude", "trekking", "escalada",
    "chapada", "ecoturismo", "floresta", "amazonia", "amazônia", "pantanal", "selva",
    "mergulho", "litoral", "ilha", "costa", "cachoeira", "gruta", "parque", "cerrado",
    "machu", "picchu", "andes", "patagonia", "patagônia", "canyon", "cânion", "jalapao",
    "jalapão", "bonito", "noronha", "maranhenses",
}


def is_ecotourism_topic(topic: str, tags: list[str] | None = None) -> bool:
    """Retorna True apenas quando o tema envolve ecoturismo, trilha, altitude, mergulho ou floresta."""
    text = f"{topic or ''} {' '.join(tags or [])}".lower()
    words = set(re.findall(r"\b[a-zà-ÿ0-9]+\b", text))
    return bool(words & NATURE_KEYWORDS)


def _research_wikipedia(topic: str, lang: str = "pt", timeout: float = 4.0) -> list[tuple[str, str]]:
    """Busca resumo factual gratuito na Wikipedia (pt/en) retornando (linha, url)."""
    clean_topic = (topic or "").strip()
    if not clean_topic:
        return []
    safe_q = urllib.parse.quote(clean_topic[:MAX_QUERY_LEN])
    search_url = (
        f"https://{lang}.wikipedia.org/w/api.php?action=opensearch&search={safe_q}"
        "&limit=2&namespace=0&format=json"
    )
    try:
        data = http_get_json(search_url, timeout=timeout)
        if not isinstance(data, list) or len(data) < 2 or not data[1]:
            return []
        title = str(data[1][0] or "").strip()
        if not title:
            return []
        summary_url = (
            f"https://{lang}.wikipedia.org/api/rest_v1/page/summary/"
            f"{urllib.parse.quote(title.replace(' ', '_'))}"
        )
        summary = http_get_json(summary_url, timeout=timeout)
        extract = str(summary.get("extract") or "").strip()
        page_url = str(
            summary.get("content_urls", {}).get("desktop", {}).get("page") or ""
        ).strip()
        if not extract:
            return []
        snippet = extract[:280].rstrip()
        label = f"Wikipedia {lang.upper()}"
        if page_url:
            return [(f"- [{label}] {title}: {snippet} (Fonte: {page_url})", page_url)]
        return [(f"- [{label}] {title}: {snippet}", "")]
    except Exception as exc:
        logger.debug("Pesquisa Wikipedia %s ignorada (%s): %s", lang.upper(), topic, exc)
        return []


def research_wikipedia_pt(topic: str, timeout: float = 4.0) -> list[str]:
    """Busca resumo factual gratuito na Wikipedia em português (fail-open)."""
    return [line for line, _ in _research_wikipedia(topic, lang="pt", timeout=timeout)]


def research_wikipedia_en(topic: str, timeout: float = 4.0) -> list[str]:
    """Busca resumo factual gratuito na Wikipedia em inglês para destinos globais (fail-open)."""
    return [line for line, _ in _research_wikipedia(topic, lang="en", timeout=timeout)]


def research_nominatim(topic: str, timeout: float = 4.0) -> tuple[str, str, str]:
    """Consulta coordenadas reais no OpenStreetMap Nominatim. Retorna (linha, url, 'lat,lon')."""
    clean_topic = (topic or "").strip()
    if not clean_topic:
        return "", "", ""
    q = urllib.parse.quote(clean_topic[:MAX_QUERY_LEN])
    url = f"https://nominatim.openstreetmap.org/search?format=json&limit=1&q={q}"
    try:
        data = http_get_json(url, timeout=timeout)
        if not isinstance(data, list) or not data:
            return "", "", ""
        hit = data[0]
        lat = str(hit.get("lat") or "").strip()
        lon = str(hit.get("lon") or "").strip()
        name = str(hit.get("display_name") or clean_topic).strip()[:120]
        if not lat or not lon:
            return "", "", ""
        coords = f"{float(lat):.4f},{float(lon):.4f}"
        osm_url = f"https://www.openstreetmap.org/?mlat={lat}&mlon={lon}#map=11/{lat}/{lon}"
        return f"- [OpenStreetMap] {name} (coords: {coords})", osm_url, coords
    except Exception as exc:
        logger.debug("Pesquisa Nominatim ignorada (%s): %s", topic, exc)
        return "", "", ""


def research_wikidata(topic: str, lang: str = "pt", timeout: float = 4.0) -> tuple[str, str]:
    """Consulta entidade oficial no Wikidata. Retorna (linha, url)."""
    clean_topic = (topic or "").strip()
    if not clean_topic:
        return "", ""
    q = urllib.parse.quote(clean_topic[:MAX_QUERY_LEN])
    url = (
        f"https://www.wikidata.org/w/api.php?action=wbsearchentities"
        f"&search={q}&language={lang}&format=json&limit=1"
    )
    try:
        data = http_get_json(url, timeout=timeout)
        hits = data.get("search") if isinstance(data, dict) else None
        if not hits:
            return "", ""
        item = hits[0]
        qid = str(item.get("id") or "").strip()
        label = str(item.get("label") or "").strip()
        desc = str(item.get("description") or "").strip()
        if not qid or not label:
            return "", ""
        wd_url = f"https://www.wikidata.org/wiki/{qid}"
        text = f"{label} — {desc}" if desc else label
        return f"- [Wikidata {qid}] {text}", wd_url
    except Exception as exc:
        logger.debug("Pesquisa Wikidata ignorada (%s): %s", topic, exc)
        return "", ""


def research_pubmed(topic: str, tags: list[str] | None = None, limit: int = 2, timeout: float = 4.0) -> list[str]:
    """Busca orientações médicas no PubMed apenas para ecoturismo, trilha, altitude, mergulho ou floresta."""
    clean_topic = (topic or "").strip()
    if not clean_topic or not is_ecotourism_topic(clean_topic, tags):
        return []

    text = f"{clean_topic} {' '.join(tags or [])}".lower()
    words = set(re.findall(r"\b[a-zà-ÿ0-9]+\b", text))
    if any(w in words for w in ("trilha", "serra", "montanha", "altitude", "trekking", "escalada", "chapada", "machu", "picchu", "andes")):
        context_terms = "altitude sickness OR hypothermia OR prevention"
    elif any(w in words for w in ("praia", "litoral", "mar", "mergulho", "ilha", "costa", "noronha")):
        context_terms = "marine stings OR sun protection OR decompression sickness"
    elif any(w in words for w in ("floresta", "amazonia", "amazônia", "pantanal", "ecoturismo", "selva", "rio")):
        context_terms = "malaria prevention OR yellow fever OR insect repellent"
    else:
        context_terms = "wilderness travel health OR prevention"

    query = f"{clean_topic} (travel medicine OR {context_terms})"
    safe_q = urllib.parse.quote(query[:MAX_QUERY_LEN])
    search_url = (
        f"https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?"
        f"db=pubmed&term={safe_q}&retmode=json&retmax={limit}&tool=blog-turismo"
    )
    results: list[str] = []
    try:
        search_data = http_get_json(search_url, timeout=timeout)
        id_list = search_data.get("esearchresult", {}).get("idlist", [])
        if not id_list:
            return []
        ids_str = ",".join(id_list)
        summary_url = (
            f"https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esummary.fcgi?"
            f"db=pubmed&id={ids_str}&retmode=json&tool=blog-turismo"
        )
        summary_data = http_get_json(summary_url, timeout=timeout)
        result_dict = summary_data.get("result", {})
        for pmid in id_list:
            item = result_dict.get(pmid)
            if item and item.get("title"):
                title = str(item.get("title")).rstrip(".")
                results.append(f"- [Evidência PubMed] {title}")
    except Exception as exc:
        logger.debug("Pesquisa PubMed silenciosamente ignorada (%s): %s", topic, exc)
    return results


def research_with_sources(
    topic: str, tags: list[str] | None = None, limit: int = 6, timeout: float = 12.0
) -> tuple[str, list[str]]:
    """Retorna (contexto_em_linhas, urls_oficiais_encontradas) sem inventar fontes."""
    snippets: list[str] = []
    source_urls: list[str] = []
    seen: set[str] = set()
    seen_urls: set[str] = set()

    def _add(lines: list[str]) -> None:
        for text in lines:
            dedupe_key = text.lower()[:80]
            if text and dedupe_key not in seen:
                seen.add(dedupe_key)
                snippets.append(text)

    def _add_url(url: str) -> None:
        if url and url.startswith("https://") and url not in seen_urls:
            seen_urls.add(url)
            source_urls.append(url)

    # 1. Wikipedia PT e, se necessário para destinos globais, Wikipedia EN
    wiki_pt = _research_wikipedia(topic, lang="pt", timeout=min(timeout, 4.0))
    for line, url in wiki_pt:
        _add([line])
        _add_url(url)
    if not wiki_pt:
        wiki_en = _research_wikipedia(topic, lang="en", timeout=min(timeout, 4.0))
        for line, url in wiki_en:
            _add([line])
            _add_url(url)

    # 1b. Wikidata (entidade oficial) e OpenStreetMap Nominatim (coordenadas reais)
    wd_line, wd_url = research_wikidata(topic, lang="pt", timeout=min(timeout, 3.0))
    if wd_line:
        _add([wd_line])
        _add_url(wd_url)
    osm_line, osm_url, _coords = research_nominatim(topic, timeout=min(timeout, 3.0))
    if osm_line:
        _add([osm_line])
        _add_url(osm_url)

    # 2. PubMed (somente destinos de natureza/ecoturismo/altitude/mergulho)
    _add(research_pubmed(topic, tags=tags, limit=2, timeout=min(timeout, 4.0)))

    # 3. NewsAPI (opcional, se chave configurada)
    key = get_settings().news_api_key
    if key:
        safe = topic.replace('"', "").strip()[:MAX_QUERY_LEN]
        if safe:
            q = f'"{safe}" AND (guia OR viagem OR turismo OR dicas)'
            url = (
                "https://newsapi.org/v2/everything?"
                f"q={urllib.parse.quote(q)}&language=pt&pageSize={limit}"
                f"&sortBy=relevancy&apiKey={key}"
            )
            try:
                payload = http_get_json(url, timeout=timeout)
                news_lines = []
                for article in payload.get("articles", []):
                    title = str(article.get("title") or "").strip()
                    desc = str(article.get("description") or "").strip()
                    art_url = str(article.get("url") or "").strip()
                    text = f"{title}. {desc}".strip() if desc else title
                    if text:
                        news_lines.append(f"- {text}")
                    _add_url(art_url)
                _add(news_lines)
            except Exception as exc:
                logger.warning("Pesquisa via NewsAPI indisponível (%s): %s", safe, exc)

    return "\n".join(snippets[:limit]), source_urls[:6]


def research(topic: str, tags: list[str] | None = None, limit: int = 6, timeout: float = 12.0) -> str:
    """Trechos em pt-BR sobre o tema, um por linha (deduplicados)."""
    context, _ = research_with_sources(topic, tags=tags, limit=limit, timeout=timeout)
    return context
