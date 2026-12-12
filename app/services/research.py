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


def research_wikipedia_pt(topic: str, timeout: float = 4.0) -> list[str]:
    """Busca resumo factual gratuito na Wikipedia em português (fail-open)."""
    clean_topic = (topic or "").strip()
    if not clean_topic:
        return []
    safe_q = urllib.parse.quote(clean_topic[:MAX_QUERY_LEN])
    search_url = (
        f"https://pt.wikipedia.org/w/api.php?action=opensearch&search={safe_q}"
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
            "https://pt.wikipedia.org/api/rest_v1/page/summary/"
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
        if page_url:
            return [f"- [Wikipedia PT] {title}: {snippet} (Fonte: {page_url})"]
        return [f"- [Wikipedia PT] {title}: {snippet}"]
    except Exception as exc:
        logger.debug("Pesquisa Wikipedia PT ignorada (%s): %s", topic, exc)
        return []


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


def research(topic: str, tags: list[str] | None = None, limit: int = 6, timeout: float = 12.0) -> str:
    """Trechos em pt-BR sobre o tema, um por linha (deduplicados)."""
    snippets: list[str] = []
    seen: set[str] = set()

    def _add(lines: list[str]) -> None:
        for text in lines:
            dedupe_key = text.lower()[:80]
            if text and dedupe_key not in seen:
                seen.add(dedupe_key)
                snippets.append(text)

    # 1. Wikipedia PT (RAG gratuito para dados geográficos e culturais)
    _add(research_wikipedia_pt(topic, timeout=min(timeout, 4.0)))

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
                    text = f"{title}. {desc}".strip() if desc else title
                    if text:
                        news_lines.append(f"- {text}")
                _add(news_lines)
            except Exception as exc:
                logger.warning("Pesquisa via NewsAPI indisponível (%s): %s", safe, exc)

    return "\n".join(snippets[:limit])
