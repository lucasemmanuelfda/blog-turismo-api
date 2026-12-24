"""Validação editorial/técnica e autocorreção idempotente de posts."""
from __future__ import annotations

import json
import re
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
from typing import Any

from sqlalchemy import select
from sqlalchemy.orm import Session

from app.services.images import ATTRIBUTION, BAD_TERMS, is_image_url_live
from app.timeutil import utcnow

BLOCKED_AFFILIATE_DOMAINS: tuple[str, ...] = (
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
    # Programas desativados / ainda não liberados na conta Travelpayouts (12/12/2026)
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
)

# Nunca disparar requisições HTTP para links de afiliados durante checagens automáticas.
AFFILIATE_SKIP_DOMAINS: tuple[str, ...] = BLOCKED_AFFILIATE_DOMAINS + (
    "amazon.com.br",
    "amazon.com",
    "amzn.to",
    "aviasales.com",
    "kiwi.com",
    "klook.com",
    "kkday.com",
    "tiqets.com",
    "wegotrip.com",
    "gocity.com",
    "localrent.com",
    "economybookings.com",
    "autoeurope.com",
    "getrentacar.com",
    "qeeq.com",
    "bikesbooking.com",
    "gettransfer.com",
    "welcomepickups.com",
    "kiwitaxi.com",
    "intui.travel",
    "compensair.com",
    "airhelp.com",
    "airalo.com",
    "yesim.app",
    "saily.com",
    "gigsky.com",
    "drimsim.com",
    "radicalstorage.com",
    "emrld.ltd",
    "tp.media",
)

REPORT_SETTING_KEY = "self_audit_report"
MEDIA_CURSOR_KEY = "self_audit_media_cursor"

REQUIRED_STRUCTURED_FIELDS: tuple[str, ...] = (
    "destination",
    "state",
    "best_season",
    "duration",
    "budget_estimate",
)


BR_IATA_CODES: frozenset[str] = frozenset({
    "GRU", "CGH", "VCP", "GIG", "SDU", "BSB", "CNF", "SSA", "REC", "FOR",
    "MCZ", "NAT", "JPA", "AJU", "SLZ", "THE", "BEL", "MAO", "CWB", "POA",
    "FLN", "VIX", "GYN", "CGB", "CGR", "IGU", "BPS", "IOS", "FEN", "NVT",
    "JOI", "LDB", "MGF", "XAP", "PMW", "PVH", "RBR", "BVB", "MCP", "STM",
    "JDO", "PNZ", "PHB",
})


def _parse_json_dict(raw: Any) -> dict[str, Any]:
    if isinstance(raw, dict):
        return raw
    if isinstance(raw, str) and raw.strip():
        try:
            parsed = json.loads(raw)
            return parsed if isinstance(parsed, dict) else {}
        except ValueError:
            return {}
    return {}


def validate_travel_meta_deterministic(travel_raw: Any, structured_raw: Any) -> list[str]:
    """Checagens determinísticas estilo TREK: coerência IATA x escopo e fontes oficiais."""
    issues: list[str] = []
    tm = _parse_json_dict(travel_raw)
    sm = _parse_json_dict(structured_raw)
    iata = str(tm.get("iata_code") or "").strip().upper()
    is_intl = bool(tm.get("is_international"))
    if iata:
        if len(iata) != 3 or not iata.isalpha():
            issues.append(f"iata_invalido:{iata}")
        elif is_intl and iata in BR_IATA_CODES:
            issues.append(f"iata_br_em_post_internacional:{iata}")
        elif (not is_intl) and iata not in BR_IATA_CODES:
            issues.append(f"iata_estrangeiro_em_post_nacional:{iata}")
    sources = sm.get("official_sources")
    if isinstance(sources, list):
        bad_sources = [s for s in sources if s and not str(s).strip().startswith("https://")]
        if bad_sources:
            issues.append("official_source_nao_https")
    return issues


def missing_structured_fields(raw: Any) -> list[str]:
    """Lista campos estruturados ausentes para gerar TODOs sem inventar dados."""
    if isinstance(raw, str):
        try:
            raw = json.loads(raw) if raw.strip() else {}
        except ValueError:
            raw = {}
    if not isinstance(raw, dict):
        raw = {}
    missing = [f for f in REQUIRED_STRUCTURED_FIELDS if not str(raw.get(f) or "").strip()]
    if raw.get("budget_estimate") and not str(raw.get("budget_collected_at") or "").strip():
        missing.append("budget_collected_at")
    return missing

_IMAGE_LINE_RE = re.compile(r"^!\[([^\]]*)\]\(([^)\s]+)\)\s*$")
_IMAGE_ANY_RE = re.compile(r"!\[([^\]]*)\]\(([^)\s]+)\)")
_MD_LINK_RE = re.compile(r"(?<!!)\[([^\]]+)\]\((https?://[^)\s]+)\)")
_RAW_URL_RE = re.compile(r"https?://[^\s)\"'>]+")
_TABLE_SEP_RE = re.compile(r"^\|?(?:\s*:?-+:?\s*\|)+\s*$")
_HR_RE = re.compile(r"^\s*(?:---+|\*\*\*+|___+)\s*$")
_RAW_FILENAME_ALT_RE = re.compile(r"^(?:\d+px-|img[-_]?|dsc[-_]?)?.*\.(?:jpe?g|png|webp|gif|svg|tiff?)$", re.IGNORECASE)


def _norm(text: str) -> str:
    s = unicodedata.normalize("NFKD", text or "").encode("ascii", "ignore").decode("ascii")
    return re.sub(r"\s+", " ", re.sub(r"[^a-z0-9\s]", " ", s.lower())).strip()


def _host(url: str) -> str:
    try:
        return (urllib.parse.urlparse(url).hostname or "").lower()
    except ValueError:
        return ""


def _matches_domain(url: str, domains: tuple[str, ...]) -> str | None:
    host = _host(url)
    if not host:
        return None
    for d in domains:
        if host == d or host.endswith("." + d):
            return d
    return None


def _is_table_row(line: str) -> bool:
    s = line.strip()
    return s.startswith("|") and s.endswith("|") and len(s) >= 2


def _parse_tags(raw: Any) -> list[str]:
    if isinstance(raw, list):
        return [str(t) for t in raw]
    if isinstance(raw, str) and raw.strip():
        try:
            parsed = json.loads(raw)
            if isinstance(parsed, list):
                return [str(t) for t in parsed]
        except ValueError:
            return [t.strip() for t in raw.split(",") if t.strip()]
    return []


def classify_category_name(title: str, tags: Any = None) -> str:
    """Classifica um post em uma das 5 categorias padrão de forma determinística."""
    text = f"{title} {' '.join(_parse_tags(tags))}".lower()
    words = set(re.findall(r"[a-z0-9\u00e0-\u00ff]+", text))
    if words & {"praia", "praias", "litoral", "mar", "ilha", "ilhas", "mergulho", "costa", "baia", "enseada"}:
        return "Praias"
    if words & {"trilha", "trilhas", "cachoeira", "cachoeiras", "ecoturismo", "serra", "chapada", "parque", "floresta", "montanha", "natureza", "gruta", "pantanal", "amazonia"}:
        return "Ecoturismo"
    if words & {"gastronomia", "comer", "comida", "vinicola", "vinicolas", "restaurante", "prato", "culinaria", "cafe", "queijo", "cerveja"}:
        return "Gastronomia"
    if words & {"dica", "dicas", "seguro", "esim", "passagem", "passagens", "aeroporto", "documentos", "visto", "como", "quanto", "custa", "economizar", "orcamento", "citypass"}:
        return "Dicas Praticas"
    return "Roteiros"


def _is_generic_search_url(url: str) -> bool:
    parsed = urllib.parse.urlparse(url)
    host = (parsed.hostname or "").lower()
    path = (parsed.path or "").lower()
    qs = urllib.parse.parse_qs(parsed.query)
    if "google." in host and path.startswith("/search"):
        return True
    if any(k in qs for k in ("k", "q", "query")) and not any(qs.get(k, [""])[0].strip() for k in ("k", "q", "query") if k in qs):
        return True
    return False


def _is_http_link_live(url: str, timeout: float = 5.0) -> bool:
    if _matches_domain(url, AFFILIATE_SKIP_DOMAINS):
        return True
    headers = {"User-Agent": "BlogTurismoValidator/1.0"}
    for method in ("HEAD", "GET"):
        try:
            req = urllib.request.Request(url, headers=headers, method=method)
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                return 200 <= resp.status < 400
        except urllib.error.HTTPError as err:
            if err.code == 405 and method == "HEAD":
                continue
            return err.code < 400
        except Exception:
            return False
    return False


def validate_post(post: Any, *, check_links: bool = False) -> dict[str, Any]:
    """Audita estrutura Markdown, imagens, categorias e links comerciais de um post."""
    content = getattr(post, "content", "") or ""
    cover_image = getattr(post, "cover_image", "") or ""
    category_id = getattr(post, "category_id", None)
    lines = content.replace("\r\n", "\n").split("\n")

    issues: dict[str, list[str]] = {
        "broken_table": [],
        "raw_markdown": [],
        "multiple_h1": [],
        "image_issues": [],
        "blocked_affiliate": [],
        "generic_search_link": [],
        "fallback_content": [],
        "missing_category": [],
        "broken_link": [],
    }

    # 1. H1 extra no corpo, --- literal adjacente, ** solto e tabelas quebradas
    in_table = False
    for idx, line in enumerate(lines):
        stripped = line.strip()
        if re.match(r"^#\s+\S", line):
            issues["multiple_h1"].append(f"L{idx + 1}: {stripped[:60]}")

        if _HR_RE.match(line):
            prev_line = lines[idx - 1].strip() if idx > 0 else ""
            next_line = lines[idx + 1].strip() if idx + 1 < len(lines) else ""
            if (
                prev_line.startswith("#")
                or next_line.startswith("#")
                or _is_table_row(prev_line)
                or _is_table_row(next_line)
                or _HR_RE.match(prev_line)
            ):
                issues["raw_markdown"].append(f"L{idx + 1}: separador literal '{stripped}'")

        if line.count("**") % 2 == 1:
            issues["raw_markdown"].append(f"L{idx + 1}: negrito '**' não fechado")

        if _is_table_row(line):
            if not in_table:
                has_sep = idx + 1 < len(lines) and bool(_TABLE_SEP_RE.match(lines[idx + 1].strip()))
                if not has_sep and not _TABLE_SEP_RE.match(stripped):
                    issues["broken_table"].append(f"L{idx + 1}: linha de tabela órfã")
                else:
                    in_table = True
        elif in_table:
            if _IMAGE_LINE_RE.match(stripped):
                has_more_rows = any(_is_table_row(lines[j]) for j in range(idx + 1, min(idx + 3, len(lines))))
                if has_more_rows:
                    issues["broken_table"].append(f"L{idx + 1}: imagem inserida dentro da tabela")
            elif stripped == "":
                has_more_rows = idx + 1 < len(lines) and _is_table_row(lines[idx + 1])
                if not has_more_rows:
                    in_table = False
            else:
                in_table = False

    # 2. Imagens e créditos
    if not cover_image or not cover_image.startswith("http"):
        issues["image_issues"].append("cover_image ausente ou não HTTP")
    elif "picsum.photos" in cover_image:
        issues["image_issues"].append("cover_image genérica (picsum.photos)")
    elif any(term in cover_image.lower() for term in BAD_TERMS):
        issues["image_issues"].append("cover_image contém termo proibido")

    has_wikimedia = False
    for alt, url in _IMAGE_ANY_RE.findall(content):
        alt_clean = (alt or "").strip()
        if "wikimedia.org" in url:
            has_wikimedia = True
        if not alt_clean or _RAW_FILENAME_ALT_RE.match(alt_clean):
            issues["image_issues"].append(f"alt genérico/nome de arquivo: '{alt_clean}'")
        if "picsum.photos" in url or any(term in url.lower() for term in BAD_TERMS):
            issues["image_issues"].append(f"imagem suspeita no corpo: {url[:80]}")

    if has_wikimedia and "commons.wikimedia.org" not in content:
        issues["image_issues"].append("crédito Wikimedia Commons ausente")

    # 3. Links bloqueados, buscas genéricas e HTTP check opcional
    seen_urls: set[str] = set()
    for url in _RAW_URL_RE.findall(content):
        clean_url = url.rstrip(".,;:)")
        if clean_url in seen_urls:
            continue
        seen_urls.add(clean_url)
        blocked = _matches_domain(clean_url, BLOCKED_AFFILIATE_DOMAINS)
        if blocked:
            issues["blocked_affiliate"].append(f"{blocked}: {clean_url[:80]}")
        elif _is_generic_search_url(clean_url):
            issues["generic_search_link"].append(clean_url[:80])
        elif check_links and not _is_http_link_live(clean_url):
            issues["broken_link"].append(clean_url[:80])

    if check_links and cover_image.startswith("http") and not is_image_url_live(cover_image):
        issues["image_issues"].append("cover_image retornou erro HTTP")

    if "Texto gerado automaticamente" in content:
        issues["fallback_content"].append("conteúdo de fallback detectado")

    if category_id is None:
        issues["missing_category"].append("category_id nulo")

    structured_raw = getattr(post, "structured_meta", None)
    if structured_raw is not None:
        missing_meta = missing_structured_fields(structured_raw)
        if missing_meta:
            issues["missing_structured_todos"] = missing_meta

    travel_raw = getattr(post, "travel_meta", None)
    if travel_raw is not None or structured_raw is not None:
        det_issues = validate_travel_meta_deterministic(travel_raw, structured_raw)
        if det_issues:
            issues["deterministic_meta"] = det_issues

    non_empty = {k: v for k, v in issues.items() if v}
    return {
        "post_id": getattr(post, "id", None),
        "slug": getattr(post, "slug", ""),
        "valid": len(non_empty) == 0,
        "issues": non_empty,
    }


def autofix_content(content: str, title: str = "") -> tuple[str, list[str]]:
    """Corrige falhas determinísticas no Markdown de forma estritamente idempotente."""
    if not content:
        return content, []

    original = content
    actions: list[str] = []
    lines = content.replace("\r\n", "\n").split("\n")

    # 1. Mover imagens presas entre linhas de tabela para o fim da tabela
    repaired_lines: list[str] = []
    deferred_imgs: list[str] = []
    in_table = False
    moved_any = False
    for idx, line in enumerate(lines):
        stripped = line.strip()
        if _is_table_row(line):
            if not in_table and idx + 1 < len(lines) and _TABLE_SEP_RE.match(lines[idx + 1].strip()):
                in_table = True
            repaired_lines.append(line)
            continue
        if in_table:
            if _IMAGE_LINE_RE.match(stripped):
                has_more_rows = any(_is_table_row(lines[j]) for j in range(idx + 1, min(idx + 4, len(lines))))
                if has_more_rows:
                    deferred_imgs.append(stripped)
                    moved_any = True
                    continue
            if stripped == "" and idx + 1 < len(lines):
                if _is_table_row(lines[idx + 1]):
                    continue
                if _IMAGE_LINE_RE.match(lines[idx + 1].strip()) and any(
                    _is_table_row(lines[j]) for j in range(idx + 2, min(idx + 5, len(lines)))
                ):
                    continue
            in_table = False
            if deferred_imgs:
                repaired_lines.append("")
                for img in deferred_imgs:
                    repaired_lines.append(img)
                deferred_imgs.clear()
        repaired_lines.append(line)

    if deferred_imgs:
        repaired_lines.append("")
        repaired_lines.extend(deferred_imgs)
    if moved_any:
        actions.append("moved_table_images")

    # 2. Remover H1 duplicado com o título ou rebaixar # para ##
    norm_title = _norm(title)
    h1_fixed: list[str] = []
    h1_changed = False
    for line in repaired_lines:
        m = re.match(r"^#\s+(.+)$", line)
        if m:
            heading = m.group(1).strip()
            h1_changed = True
            if norm_title and _norm(heading) == norm_title:
                continue
            h1_fixed.append(f"## {heading}")
        else:
            h1_fixed.append(line)
    if h1_changed:
        actions.append("normalized_h1")

    # 3. Remover separadores --- redundantes adjacentes a títulos/tabelas ou repetidos
    hr_cleaned: list[str] = []
    hr_changed = False
    for idx, line in enumerate(h1_fixed):
        if _HR_RE.match(line):
            prev_non_empty = next((l.strip() for l in reversed(hr_cleaned) if l.strip()), "")
            next_non_empty = next((h1_fixed[j].strip() for j in range(idx + 1, len(h1_fixed)) if h1_fixed[j].strip()), "")
            if (
                not prev_non_empty
                or not next_non_empty
                or prev_non_empty.startswith("#")
                or next_non_empty.startswith("#")
                or _is_table_row(prev_non_empty)
                or _is_table_row(next_non_empty)
                or _HR_RE.match(prev_non_empty)
            ):
                hr_changed = True
                continue
        hr_cleaned.append(line)
    if hr_changed:
        actions.append("cleaned_hr")

    text = "\n".join(hr_cleaned)

    # 4. Neutralizar links para os 21 domínios de afiliados bloqueados
    def _strip_blocked_md(match: re.Match[str]) -> str:
        label, url = match.group(1), match.group(2)
        if _matches_domain(url, BLOCKED_AFFILIATE_DOMAINS):
            return label
        return match.group(0)

    new_text = _MD_LINK_RE.sub(_strip_blocked_md, text)
    for url in _RAW_URL_RE.findall(new_text):
        clean_url = url.rstrip(".,;:)")
        if _matches_domain(clean_url, BLOCKED_AFFILIATE_DOMAINS):
            new_text = new_text.replace(clean_url, "")
    if new_text != text:
        actions.append("stripped_blocked_affiliates")
        text = new_text

    # 5. Trocar alt com nome bruto de arquivo por alt descritivo
    safe_alt_base = title.strip() or "destino turístico"

    def _fix_alt(match: re.Match[str]) -> str:
        alt, url = match.group(1).strip(), match.group(2)
        if not alt or _RAW_FILENAME_ALT_RE.match(alt):
            return f"![Foto ilustrativa de {safe_alt_base}]({url})"
        return match.group(0)

    alt_text = _IMAGE_ANY_RE.sub(_fix_alt, text)
    if alt_text != text:
        actions.append("fixed_image_alt")
        text = alt_text

    # 6. Garantir crédito Wikimedia quando houver URL Wikimedia sem atribuição
    if "wikimedia.org" in text and "commons.wikimedia.org" not in text:
        text = text.rstrip() + "\n\n" + ATTRIBUTION
        actions.append("added_wikimedia_attribution")

    text = re.sub(r"\n{3,}", "\n\n", text).strip()

    # Trava de segurança: nunca truncar >15% do conteúdo original
    if len(original) > 200 and len(text) < int(len(original) * 0.85):
        return original, []

    return text, actions


def run_self_audit(
    db: Session,
    *,
    fix: bool = False,
    check_media: bool = False,
    limit: int = 200,
    max_fixes: int = 20,
) -> dict[str, Any]:
    """Executa auditoria rápida em memória e opcionalmente aplica autocorreções seguras."""
    from app import crud, models

    posts = list(
        db.scalars(
            select(models.Post)
            .where(models.Post.status.in_(["published", "scheduled"]))
            .order_by(models.Post.id.desc())
            .limit(limit)
        ).all()
    )

    media_ids: set[int] = set()
    if check_media and posts:
        batch_size = min(len(posts), 20)
        cursor_row = db.get(models.AppSetting, MEDIA_CURSOR_KEY)
        cursor = int(cursor_row.value) if cursor_row and cursor_row.value.isdigit() else 0
        ordered = sorted(posts, key=lambda p: p.id)
        if cursor >= len(ordered):
            cursor = 0
        selected = ordered[cursor : cursor + batch_size]
        media_ids = {p.id for p in selected}
        next_cursor = (cursor + batch_size) % len(ordered)
        if cursor_row:
            cursor_row.value = str(next_cursor)
        else:
            db.add(models.AppSetting(key=MEDIA_CURSOR_KEY, value=str(next_cursor)))

    fixed_content_count = 0
    fixed_category_count = 0
    category_cache: dict[str, int] = {}

    if fix:
        for post in posts:
            if post.category_id is None:
                cat_name = classify_category_name(post.title, post.tags)
                cat_id = category_cache.get(cat_name)
                if cat_id is None:
                    cat_id = crud.get_or_create_category(db, cat_name).id
                    category_cache[cat_name] = cat_id
                post.category_id = cat_id
                fixed_category_count += 1

            if fixed_content_count < max_fixes:
                new_content, actions = autofix_content(post.content or "", post.title or "")
                if actions and new_content != post.content:
                    post.content = new_content
                    fixed_content_count += 1

        db.commit()
        relinked = crud.backfill_related_posts(db)
    else:
        relinked = 0

    results = [validate_post(p, check_links=(p.id in media_ids)) for p in posts]
    failing = [r for r in results if not r["valid"]]
    issue_totals: dict[str, int] = {}
    for r in failing:
        for k in r["issues"]:
            issue_totals[k] = issue_totals.get(k, 0) + 1

    report = {
        "checked_at": utcnow().isoformat(timespec="seconds"),
        "total_checked": len(posts),
        "healthy": len(posts) - len(failing),
        "failing_count": len(failing),
        "fixed_content": fixed_content_count,
        "fixed_categories": fixed_category_count,
        "relinked": relinked,
        "issue_totals": issue_totals,
        "samples": failing[:15],
    }

    report_row = db.get(models.AppSetting, REPORT_SETTING_KEY)
    compact_report = {k: v for k, v in report.items() if k != "samples"}
    compact_json = json.dumps(compact_report, ensure_ascii=False)
    if report_row:
        report_row.value = compact_json
    else:
        db.add(models.AppSetting(key=REPORT_SETTING_KEY, value=compact_json))
    db.commit()

    return report
