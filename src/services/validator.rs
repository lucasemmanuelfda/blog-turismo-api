use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use futures::stream::{self, StreamExt};
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::{
    crud::{self, ListPostsFilter},
    db::DbPool,
    schemas::{PostRead, PostStatus, StructuredMeta, TravelMeta},
    services::{
        destinations::catalog_travel_meta_for_slug,
        images::{is_image_url_live, is_public_http_url, ATTRIBUTION, BAD_TERMS},
        slug::norm_text,
    },
    timeutil::utcnow,
};

pub const BLOCKED_AFFILIATE_DOMAINS: &[&str] = &[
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
    // Programs deactivated / not yet approved on Travelpayouts (12/12/2026)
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

pub const AFFILIATE_SKIP_DOMAINS: &[&str] = &[
    "amazon.com.br", "amazon.com", "amzn.to",
    "aviasales.com", "kiwi.com", "klook.com", "kkday.com", "tiqets.com",
    "wegotrip.com", "gocity.com", "localrent.com", "economybookings.com",
    "autoeurope.com", "getrentacar.com", "qeeq.com", "bikesbooking.com",
    "gettransfer.com", "welcomepickups.com", "kiwitaxi.com", "intui.travel",
    "compensair.com", "airhelp.com", "airalo.com", "yesim.app", "saily.com",
    "gigsky.com", "drimsim.com", "radicalstorage.com", "emrld.ltd", "tp.media",
];

pub const REPORT_SETTING_KEY: &str = "self_audit_report";
pub const MEDIA_CURSOR_KEY: &str = "self_audit_media_cursor";

pub const REQUIRED_STRUCTURED_FIELDS: &[&str] = &[
    "destination",
    "state",
    "best_season",
    "duration",
    "budget_estimate",
];

pub const BR_IATA_CODES: &[&str] = &[
    "GRU", "CGH", "VCP", "GIG", "SDU", "BSB", "CNF", "SSA", "REC", "FOR",
    "MCZ", "NAT", "JPA", "AJU", "SLZ", "THE", "BEL", "MAO", "CWB", "POA",
    "FLN", "VIX", "GYN", "CGB", "CGR", "IGU", "BPS", "IOS", "FEN", "NVT",
    "JOI", "LDB", "MGF", "XAP", "PMW", "PVH", "RBR", "BVB", "MCP", "STM",
    "JDO", "PNZ", "PHB",
];

static IMAGE_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^!\[([^\]]*)\]\(([^)\s]+)\)\s*$").expect("valid img line regex"));
static IMAGE_ANY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"!\[([^\]]*)\]\(([^)\s]+)\)").expect("valid img any regex"));
static MD_LINK_NO_LOOKAROUND_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[([^\]]+)\]\((https?://[^)\s]+)\)").expect("valid link regex"));
static RAW_URL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"https?://[^\s)"'>]+"#).expect("valid url regex"));
static TABLE_SEP_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\|?(?:\s*:?-+:?\s*\|)+\s*$").expect("valid table sep regex"));
static HR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:---+|\*\*\*+|___+)\s*$").expect("valid hr regex"));
static RAW_FILENAME_ALT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:\d+px-|img[-_]?|dsc[-_]?)?.*\.(?:jpe?g|png|webp|gif|svg|tiff?)$")
        .expect("valid filename alt regex")
});
static H1_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^#\s+(.+)$").expect("valid h1 regex"));
static WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+").expect("valid word regex"));
static MULTI_NL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\n{3,}").expect("valid nl regex"));
static INLINE_CODE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"`[^`]*`").expect("valid inline code regex"));

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationResult {
    pub post_id: Option<i32>,
    pub slug: String,
    pub valid: bool,
    pub issues: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelfAuditReport {
    pub checked_at: String,
    pub total_checked: usize,
    pub healthy: usize,
    pub failing_count: usize,
    pub fixed_content: usize,
    pub fixed_categories: usize,
    pub fixed_affiliates: usize,
    pub relinked: u64,
    pub issue_totals: BTreeMap<String, usize>,
    pub samples: Vec<ValidationResult>,
}

fn host_of(raw_url: &str) -> String {
    Url::parse(raw_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .unwrap_or_default()
}

fn matches_domain<'a>(raw_url: &str, domains: &[&'a str]) -> Option<&'a str> {
    let host = host_of(raw_url);
    if host.is_empty() {
        return None;
    }
    for &d in domains {
        if host == d || host.ends_with(&format!(".{d}")) {
            return Some(d);
        }
    }
    None
}

fn is_skip_domain(raw_url: &str) -> bool {
    matches_domain(raw_url, BLOCKED_AFFILIATE_DOMAINS).is_some()
        || matches_domain(raw_url, AFFILIATE_SKIP_DOMAINS).is_some()
}

fn is_table_row(line: &str) -> bool {
    let s = line.trim();
    s.starts_with('|') && s.ends_with('|') && s.len() >= 2
}

fn is_generic_search_url(raw_url: &str) -> bool {
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();
    if host.contains("google.") && path.starts_with("/search") {
        return true;
    }
    let query_pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let has_search_key = query_pairs
        .iter()
        .any(|(k, _)| matches!(k.as_str(), "k" | "q" | "query"));
    if has_search_key {
        let any_non_empty = query_pairs
            .iter()
            .filter(|(k, _)| matches!(k.as_str(), "k" | "q" | "query"))
            .any(|(_, v)| !v.trim().is_empty());
        if !any_non_empty {
            return true;
        }
    }
    false
}

/// Deterministic TREK-style metadata checks: IATA vs scope and HTTPS official sources.
pub fn validate_travel_meta_deterministic(travel_meta: &Value, structured_meta: &Value) -> Vec<String> {
    let mut issues = Vec::new();
    let iata = travel_meta
        .get("iata_code")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    let is_intl = travel_meta
        .get("is_international")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if !iata.is_empty() {
        if iata.len() != 3 || !iata.chars().all(|c| c.is_ascii_alphabetic()) {
            issues.push(format!("iata_invalido:{iata}"));
        } else if is_intl && BR_IATA_CODES.contains(&iata.as_str()) {
            issues.push(format!("iata_br_em_post_internacional:{iata}"));
        } else if !is_intl && !BR_IATA_CODES.contains(&iata.as_str()) {
            issues.push(format!("iata_estrangeiro_em_post_nacional:{iata}"));
        }
    }

    if let Some(sources) = structured_meta
        .get("official_sources")
        .and_then(|v| v.as_array())
    {
        let bad = sources.iter().any(|s| {
            let text = s.as_str().unwrap_or("").trim();
            !text.is_empty() && !text.starts_with("https://")
        });
        if bad {
            issues.push("official_source_nao_https".to_string());
        }
    }
    issues
}

pub fn missing_structured_fields(structured_meta: &Value) -> Vec<String> {
    let obj = structured_meta.as_object();
    let mut missing: Vec<String> = REQUIRED_STRUCTURED_FIELDS
        .iter()
        .filter(|&&field| {
            obj.and_then(|m| m.get(field))
                .and_then(|v| v.as_str())
                .map(|s| s.trim().is_empty())
                .unwrap_or(true)
        })
        .map(|s| (*s).to_string())
        .collect();

    let has_budget = obj
        .and_then(|m| m.get("budget_estimate"))
        .and_then(|v| v.as_str())
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_collected = obj
        .and_then(|m| m.get("budget_collected_at"))
        .and_then(|v| v.as_str())
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if has_budget && !has_collected {
        missing.push("budget_collected_at".to_string());
    }
    missing
}

pub fn classify_category_name(title: &str, tags: &[String]) -> &'static str {
    let text = format!("{title} {}", tags.join(" ")).to_lowercase();
    let words: HashSet<&str> = WORD_RE.find_iter(&text).map(|m| m.as_str()).collect();
    if [
        "praia", "praias", "litoral", "mar", "ilha", "ilhas", "mergulho", "costa", "baia",
        "enseada",
    ]
    .iter()
    .any(|w| words.contains(w))
    {
        return "Praias";
    }
    if [
        "trilha", "trilhas", "cachoeira", "cachoeiras", "ecoturismo", "serra", "chapada",
        "parque", "floresta", "montanha", "natureza", "gruta", "pantanal", "amazonia",
    ]
    .iter()
    .any(|w| words.contains(w))
    {
        return "Ecoturismo";
    }
    if [
        "gastronomia", "comer", "comida", "vinicola", "vinicolas", "restaurante", "prato",
        "culinaria", "cafe", "queijo", "cerveja",
    ]
    .iter()
    .any(|w| words.contains(w))
    {
        return "Gastronomia";
    }
    if [
        "dica", "dicas", "seguro", "esim", "passagem", "passagens", "aeroporto", "documentos",
        "visto", "como", "quanto", "custa", "economizar", "orcamento", "citypass",
    ]
    .iter()
    .any(|w| words.contains(w))
    {
        return "Dicas Praticas";
    }
    "Roteiros"
}

async fn is_http_link_live(client: &Client, url: &str) -> bool {
    if !is_public_http_url(url) {
        return false;
    }
    if is_skip_domain(url) {
        return true;
    }
    let timeout = Duration::from_secs(5);
    match client
        .head(url)
        .timeout(timeout)
        .header("User-Agent", "BlogTurismoValidator/1.0")
        .send()
        .await
    {
        Ok(resp) if resp.status().as_u16() < 400 => return true,
        Ok(resp) if resp.status().as_u16() == 405 => {}
        Ok(_) | Err(_) => return false,
    }
    match client
        .get(url)
        .timeout(timeout)
        .header("User-Agent", "BlogTurismoValidator/1.0")
        .send()
        .await
    {
        Ok(resp) => resp.status().as_u16() < 400,
        Err(_) => false,
    }
}

/// Validates Markdown structure, images, affiliates, links, and metadata coherence.
pub async fn validate_post(
    post: &PostRead,
    check_links: bool,
    client: Option<&Client>,
) -> ValidationResult {
    let content = &post.content;
    let cover_image = post.cover_image.as_deref().unwrap_or("");
    let normalized = content.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();

    let mut issues: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut push_issue = |key: &str, msg: String| {
        issues.entry(key.to_string()).or_default().push(msg);
    };

    let mut in_table = false;
    let mut in_fence = false;

    for (idx, &line) in lines.iter().enumerate() {
        let stripped = line.trim();
        if stripped.starts_with("```") || stripped.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }

        if H1_RE.is_match(line) {
            let preview: String = stripped.chars().take(60).collect();
            push_issue("multiple_h1", format!("L{}: {preview}", idx + 1));
        }

        if HR_RE.is_match(line) {
            let prev_line = if idx > 0 { lines[idx - 1].trim() } else { "" };
            let next_line = lines.get(idx + 1).map(|l| l.trim()).unwrap_or("");
            if prev_line.starts_with('#')
                || next_line.starts_with('#')
                || is_table_row(prev_line)
                || is_table_row(next_line)
                || HR_RE.is_match(prev_line)
            {
                push_issue(
                    "raw_markdown",
                    format!("L{}: separador literal '{stripped}'", idx + 1),
                );
            }
        }

        // Ignore inline code spans when checking unmatched `**`
        let line_no_code = INLINE_CODE_RE.replace_all(line, "");
        if line_no_code.matches("**").count() % 2 == 1 {
            push_issue(
                "raw_markdown",
                format!("L{}: negrito '**' não fechado", idx + 1),
            );
        }

        if is_table_row(line) {
            if !in_table {
                let has_sep = lines
                    .get(idx + 1)
                    .map(|l| TABLE_SEP_RE.is_match(l.trim()))
                    .unwrap_or(false);
                if !has_sep && !TABLE_SEP_RE.is_match(stripped) {
                    push_issue("broken_table", format!("L{}: linha de tabela órfã", idx + 1));
                } else {
                    in_table = true;
                }
            }
        } else if in_table {
            if IMAGE_LINE_RE.is_match(stripped) {
                let end = (idx + 3).min(lines.len());
                if lines[idx + 1..end].iter().any(|l| is_table_row(l)) {
                    push_issue(
                        "broken_table",
                        format!("L{}: imagem inserida dentro da tabela", idx + 1),
                    );
                }
            } else if stripped.is_empty() {
                let has_more = lines.get(idx + 1).is_some_and(|l| is_table_row(l));
                if !has_more {
                    in_table = false;
                }
            } else {
                in_table = false;
            }
        }
    }

    // Cover and body images
    if cover_image.is_empty() || !cover_image.starts_with("http") {
        // Advisory, not publish-blocking: no real photo found (or Wikimedia
        // down) means the post goes out without a cover, per images.rs —
        // it must not silently become a draft and kill the daily post.
        // A BAD cover (picsum/prohibited term, below) still blocks.
        push_issue("missing_cover", "cover_image ausente ou não HTTP".to_string());
    } else if cover_image.contains("picsum.photos") {
        push_issue("image_issues", "cover_image genérica (picsum.photos)".to_string());
    } else {
        let lower_cover = cover_image.to_lowercase();
        if BAD_TERMS.iter().any(|t| lower_cover.contains(t)) {
            push_issue(
                "image_issues",
                "cover_image contém termo proibido".to_string(),
            );
        }
    }

    let mut has_wikimedia = false;
    for cap in IMAGE_ANY_RE.captures_iter(content) {
        let alt_clean = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        let img_url = cap.get(2).map(|m| m.as_str()).unwrap_or("");
        if img_url.contains("wikimedia.org") {
            has_wikimedia = true;
        }
        if alt_clean.is_empty() || RAW_FILENAME_ALT_RE.is_match(alt_clean) {
            push_issue(
                "image_issues",
                format!("alt genérico/nome de arquivo: '{alt_clean}'"),
            );
        }
        let lower_url = img_url.to_lowercase();
        if img_url.contains("picsum.photos") || BAD_TERMS.iter().any(|t| lower_url.contains(t)) {
            let preview: String = img_url.chars().take(80).collect();
            push_issue("image_issues", format!("imagem suspeita no corpo: {preview}"));
        }
    }
    if has_wikimedia && !content.contains("commons.wikimedia.org") {
        push_issue(
            "image_issues",
            "crédito Wikimedia Commons ausente".to_string(),
        );
    }

    // Links, affiliates, and optional bounded concurrent live checks
    let mut seen_urls = HashSet::new();
    let mut urls_to_probe = Vec::new();
    for m in RAW_URL_RE.find_iter(content) {
        let clean = m.as_str().trim_end_matches(['.', ',', ';', ':', ')']);
        if !seen_urls.insert(clean.to_string()) {
            continue;
        }
        if let Some(domain) = matches_domain(clean, BLOCKED_AFFILIATE_DOMAINS) {
            let preview: String = clean.chars().take(80).collect();
            push_issue("blocked_affiliate", format!("{domain}: {preview}"));
        } else if is_generic_search_url(clean) {
            let preview: String = clean.chars().take(80).collect();
            push_issue("generic_search_link", preview);
        } else if check_links && client.is_some() {
            urls_to_probe.push(clean.to_string());
        }
    }

    if check_links {
        if let Some(http) = client {
            let broken: Vec<String> = stream::iter(urls_to_probe)
                .map(|u| async move {
                    let ok = is_http_link_live(http, &u).await;
                    (u, ok)
                })
                .buffer_unordered(6)
                .filter_map(|(u, ok)| async move {
                    if ok {
                        None
                    } else {
                        Some(u.chars().take(80).collect())
                    }
                })
                .collect()
                .await;
            for b in broken {
                push_issue("broken_link", b);
            }
            if cover_image.starts_with("http") && !is_image_url_live(http, cover_image).await {
                push_issue("image_issues", "cover_image retornou erro HTTP".to_string());
            }
        }
    }

    if content.contains("Texto gerado automaticamente") {
        push_issue(
            "fallback_content",
            "conteúdo de fallback detectado".to_string(),
        );
    }

    if post.category_id.is_none() {
        push_issue("missing_category", "category_id nulo".to_string());
    }

    let sm_val = serde_json::to_value(&post.structured_meta).unwrap_or(Value::Null);
    let tm_val = serde_json::to_value(&post.travel_meta).unwrap_or(Value::Null);

    let missing_meta = missing_structured_fields(&sm_val);
    if !missing_meta.is_empty() {
        issues.insert("missing_structured_todos".to_string(), missing_meta);
    }

    let det = validate_travel_meta_deterministic(&tm_val, &sm_val);
    if !det.is_empty() {
        issues.insert("deterministic_meta".to_string(), det);
    }

    ValidationResult {
        post_id: Some(post.id),
        slug: post.slug.clone(),
        valid: issues.is_empty(),
        issues,
    }
}

/// Replaces Markdown links `[label](https://blocked...)` -> `label` without touching
/// image syntax `![alt](url)` (no regex lookbehind needed).
fn strip_blocked_markdown_links(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last = 0usize;

    for cap in MD_LINK_NO_LOOKAROUND_RE.captures_iter(input) {
        let m = cap.get(0).expect("full match");
        let start = m.start();
        let end = m.end();
        let is_image = start > 0 && input.as_bytes()[start - 1] == b'!';
        out.push_str(&input[last..start]);
        if is_image {
            out.push_str(m.as_str());
        } else {
            let label = cap.get(1).map(|c| c.as_str()).unwrap_or("");
            let url = cap.get(2).map(|c| c.as_str()).unwrap_or("");
            if matches_domain(url, BLOCKED_AFFILIATE_DOMAINS).is_some() {
                out.push_str(label);
            } else {
                out.push_str(m.as_str());
            }
        }
        last = end;
    }
    out.push_str(&input[last..]);
    out
}

/// Strictly idempotent deterministic Markdown autofixer with a 15% truncation guard.
pub fn autofix_content(content: &str, title: &str) -> (String, Vec<String>) {
    if content.is_empty() {
        return (content.to_string(), Vec::new());
    }

    let original = content;
    let mut actions = Vec::new();
    let normalized = content.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();

    // 1. Move images trapped inside tables to right after the table
    let mut repaired_lines: Vec<String> = Vec::with_capacity(lines.len());
    let mut deferred_imgs: Vec<String> = Vec::new();
    let mut in_table = false;
    let mut moved_any = false;

    for (idx, &line) in lines.iter().enumerate() {
        let stripped = line.trim();
        if is_table_row(line) {
            if !in_table
                && lines
                    .get(idx + 1)
                    .is_some_and(|l| TABLE_SEP_RE.is_match(l.trim()))
            {
                in_table = true;
            }
            repaired_lines.push(line.to_string());
            continue;
        }
        if in_table {
            if IMAGE_LINE_RE.is_match(stripped) {
                let end = (idx + 4).min(lines.len());
                if lines[idx + 1..end].iter().any(|l| is_table_row(l)) {
                    deferred_imgs.push(stripped.to_string());
                    moved_any = true;
                    continue;
                }
            }
            if stripped.is_empty() {
                if let Some(next_l) = lines.get(idx + 1) {
                    if is_table_row(next_l) {
                        continue;
                    }
                    let end = (idx + 5).min(lines.len());
                    if IMAGE_LINE_RE.is_match(next_l.trim())
                        && lines.len() > idx + 2
                        && lines[idx + 2..end].iter().any(|l| is_table_row(l))
                    {
                        continue;
                    }
                }
            }
            in_table = false;
            if !deferred_imgs.is_empty() {
                repaired_lines.push(String::new());
                repaired_lines.append(&mut deferred_imgs);
            }
        }
        repaired_lines.push(line.to_string());
    }
    if !deferred_imgs.is_empty() {
        repaired_lines.push(String::new());
        repaired_lines.extend(deferred_imgs);
    }
    if moved_any {
        actions.push("moved_table_images".to_string());
    }

    // 2. Remove H1 duplicating the title or demote `#` to `##`
    let norm_title = norm_text(title);
    let mut h1_fixed: Vec<String> = Vec::with_capacity(repaired_lines.len());
    let mut h1_changed = false;
    for line in &repaired_lines {
        if let Some(cap) = H1_RE.captures(line) {
            let heading = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
            h1_changed = true;
            if !norm_title.is_empty() && norm_text(heading) == norm_title {
                continue;
            }
            h1_fixed.push(format!("## {heading}"));
        } else {
            h1_fixed.push(line.clone());
        }
    }
    if h1_changed {
        actions.push("normalized_h1".to_string());
    }

    // 3. Remove redundant HR lines adjacent to headings, tables, start/end, or other HRs
    let mut hr_cleaned: Vec<String> = Vec::with_capacity(h1_fixed.len());
    let mut hr_changed = false;
    for (idx, line) in h1_fixed.iter().enumerate() {
        if HR_RE.is_match(line) {
            let prev_non_empty = hr_cleaned
                .iter()
                .rev()
                .map(|l| l.trim())
                .find(|l| !l.is_empty())
                .unwrap_or("");
            let next_non_empty = h1_fixed[idx + 1..]
                .iter()
                .map(|l| l.trim())
                .find(|l| !l.is_empty())
                .unwrap_or("");
            if prev_non_empty.is_empty()
                || next_non_empty.is_empty()
                || prev_non_empty.starts_with('#')
                || next_non_empty.starts_with('#')
                || is_table_row(prev_non_empty)
                || is_table_row(next_non_empty)
                || HR_RE.is_match(prev_non_empty)
            {
                hr_changed = true;
                continue;
            }
        }
        hr_cleaned.push(line.clone());
    }
    if hr_changed {
        actions.push("cleaned_hr".to_string());
    }

    let mut text = hr_cleaned.join("\n");

    // 4. Neutralize blocked affiliate links & strip raw blocked URLs
    let mut stripped_text = strip_blocked_markdown_links(&text);
    let raw_urls: Vec<String> = RAW_URL_RE
        .find_iter(&stripped_text)
        .map(|m| {
            m.as_str()
                .trim_end_matches(['.', ',', ';', ':', ')'])
                .to_string()
        })
        .collect();
    for u in raw_urls {
        if matches_domain(&u, BLOCKED_AFFILIATE_DOMAINS).is_some() {
            stripped_text = stripped_text.replace(&u, "");
        }
    }
    if stripped_text != text {
        actions.push("stripped_blocked_affiliates".to_string());
        text = stripped_text;
    }

    // 5. Replace raw-filename or empty alt text with descriptive alt
    let safe_alt_base = if title.trim().is_empty() {
        "destino turístico"
    } else {
        title.trim()
    };
    let alt_text = IMAGE_ANY_RE
        .replace_all(&text, |cap: &regex::Captures<'_>| {
            let alt = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
            let url = cap.get(2).map(|m| m.as_str()).unwrap_or("");
            if alt.is_empty() || RAW_FILENAME_ALT_RE.is_match(alt) {
                format!("![Foto ilustrativa de {safe_alt_base}]({url})")
            } else {
                cap.get(0).unwrap().as_str().to_string()
            }
        })
        .into_owned();
    if alt_text != text {
        actions.push("fixed_image_alt".to_string());
        text = alt_text;
    }

    // 6. Ensure Wikimedia Commons attribution
    if text.contains("wikimedia.org") && !text.contains("commons.wikimedia.org") {
        text = format!("{}\n\n{ATTRIBUTION}", text.trim_end());
        actions.push("added_wikimedia_attribution".to_string());
    }

    let final_text = MULTI_NL_RE.replace_all(&text, "\n\n").trim().to_string();

    // Truncation safety guard (>15% shrink aborts autofix)
    let orig_len = original.chars().count();
    let new_len = final_text.chars().count();
    if orig_len > 200 && new_len < (orig_len * 85) / 100 {
        return (original.to_string(), Vec::new());
    }

    (final_text, actions)
}

/// posts.title / topic_queue.topic are VARCHAR(200); longer titles make
/// PostgreSQL reject the INSERT, so truncate by chars (never mid-codepoint).
pub const MAX_TITLE_CHARS: usize = 200;

pub fn truncate_title(title: &str) -> String {
    let trimmed = title.trim();
    if trimmed.chars().count() <= MAX_TITLE_CHARS {
        return trimmed.to_string();
    }
    trimmed
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// Issue keys that must keep a generated post as draft instead of publishing.
/// Deliberately NOT blocking: `missing_structured_todos` (the AI prompt never
/// asks for budget_estimate, so blocking on it would stop all publishing),
/// `deterministic_meta` (mostly non-HTTPS research sources),
/// `missing_category` (auto-classified before creation) and `missing_cover`
/// (no real photo found / Wikimedia unavailable: post publishes without a
/// cover instead of dying as a draft; a bad cover still blocks via
/// `image_issues`). Those stay visible in the self-audit as advisory.
pub const PUBLISH_BLOCKING_ISSUES: &[&str] = &[
    "multiple_h1",
    "raw_markdown",
    "broken_table",
    "image_issues",
    "blocked_affiliate",
    "generic_search_link",
    "broken_link",
    "fallback_content",
];

/// Blocking issues of a validation result, formatted "key: detail".
pub fn publish_blocking_issues(result: &ValidationResult) -> Vec<String> {
    result
        .issues
        .iter()
        .filter(|(key, _)| PUBLISH_BLOCKING_ISSUES.contains(&key.as_str()))
        .flat_map(|(key, msgs)| msgs.iter().map(move |m| format!("{key}: {m}")))
        .collect()
}

pub fn is_publishable(result: &ValidationResult) -> bool {
    publish_blocking_issues(result).is_empty()
}

/// Validates a not-yet-persisted candidate (offline checks only, no link
/// probing) so the caller can downgrade scheduled/published to draft.
pub async fn validate_candidate(
    title: &str,
    content: &str,
    cover_image: Option<&str>,
    category_id: Option<i32>,
    structured_meta: &StructuredMeta,
    travel_meta: &TravelMeta,
) -> ValidationResult {
    let now = utcnow();
    let candidate = PostRead {
        id: 0,
        title: title.to_string(),
        slug: String::new(),
        summary: String::new(),
        content: content.to_string(),
        cover_image: cover_image.map(str::to_string),
        image_prompt: None,
        status: PostStatus::Draft,
        scheduled_at: None,
        published_at: None,
        keywords: Vec::new(),
        tags: Vec::new(),
        kit_recommendations: Vec::new(),
        travel_meta: travel_meta.clone(),
        structured_meta: structured_meta.clone(),
        meta_title: String::new(),
        meta_description: String::new(),
        is_ai_generated: true,
        created_at: now,
        updated_at: now,
        category_id,
        category: None,
        related_post: None,
    };
    validate_post(&candidate, false, None).await
}

/// Autofixes a persisted post in place (persisting the fixed content) and
/// validates it offline. Callers publish only when `is_publishable` holds;
/// otherwise the post stays draft for manual review.
pub async fn autofix_and_validate_post(
    pool: &DbPool,
    post: &mut PostRead,
) -> Result<(Vec<String>, ValidationResult), sqlx::Error> {
    let (fixed, actions) = autofix_content(&post.content, &post.title);
    if !actions.is_empty() && fixed != post.content {
        crud::set_post_content_and_cover(pool, post.id, &fixed, post.cover_image.as_deref())
            .await?;
        post.content = fixed;
    }
    let result = validate_post(post, false, None).await;
    Ok((actions, result))
}

pub async fn run_self_audit(
    pool: &DbPool,
    client: Option<&Client>,
    fix: bool,
    check_media: bool,
    limit: i64,
    max_fixes: usize,
) -> Result<SelfAuditReport, sqlx::Error> {
    let mut posts = crud::list_posts(
        pool,
        ListPostsFilter {
            status: Some("published"),
            limit,
            ..Default::default()
        },
    )
    .await?;
    let mut scheduled = crud::list_posts(
        pool,
        ListPostsFilter {
            status: Some("scheduled"),
            limit,
            ..Default::default()
        },
    )
    .await?;
    posts.append(&mut scheduled);
    posts.sort_by_key(|a| std::cmp::Reverse(a.id));
    posts.truncate(limit.max(0) as usize);

    let mut media_ids = HashSet::new();
    if check_media && !posts.is_empty() {
        let batch_size = posts.len().min(20);
        let cursor = crud::get_setting(pool, MEDIA_CURSOR_KEY)
            .await?
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let mut ordered_ids: Vec<i32> = posts.iter().map(|p| p.id).collect();
        ordered_ids.sort_unstable();
        let start = if cursor >= ordered_ids.len() { 0 } else { cursor };
        let end = (start + batch_size).min(ordered_ids.len());
        for &id in &ordered_ids[start..end] {
            media_ids.insert(id);
        }
        let next_cursor = (start + batch_size) % ordered_ids.len();
        crud::set_setting(pool, MEDIA_CURSOR_KEY, &next_cursor.to_string()).await?;
    }

    let mut fixed_content_count = 0usize;
    let mut fixed_category_count = 0usize;
    let mut fixed_affiliate_count = 0usize;
    let mut category_cache: HashMap<String, i32> = HashMap::new();

    if fix {
        for post in &mut posts {
            if post.category_id.is_none() {
                let cat_name = classify_category_name(&post.title, &post.tags);
                let cat_id = match category_cache.get(cat_name) {
                    Some(&id) => id,
                    None => {
                        let cat = crud::get_or_create_category(pool, cat_name, None).await?;
                        category_cache.insert(cat_name.to_string(), cat.id);
                        cat.id
                    }
                };
                crud::set_post_category_id(pool, post.id, cat_id).await?;
                post.category_id = Some(cat_id);
                fixed_category_count += 1;
            }
            // Post publicado/agendado sem programa: corrige IATA pelo
            // catálogo (slug começa pelo destino) e ativa os programas
            // padrão verificados. Quem já tem programa não é tocado.
            if post.travel_meta.verified_programs.is_empty() {
                let mut meta = post.travel_meta.clone();
                if let Some((is_intl, iata)) = catalog_travel_meta_for_slug(&post.slug) {
                    meta.is_international = is_intl;
                    meta.iata_code = iata.to_string();
                }
                if meta.fill_default_programs(&utcnow().format("%Y-%m-%d").to_string()) {
                    crud::set_post_travel_meta(pool, post.id, &meta).await?;
                    post.travel_meta = meta;
                    fixed_affiliate_count += 1;
                }
            }
            if fixed_content_count < max_fixes {
                let (new_content, actions) = autofix_content(&post.content, &post.title);
                if !actions.is_empty() && new_content != post.content {
                    crud::set_post_content_and_cover(
                        pool,
                        post.id,
                        &new_content,
                        post.cover_image.as_deref(),
                    )
                    .await?;
                    post.content = new_content;
                    fixed_content_count += 1;
                }
            }
        }
    }

    let relinked = if fix {
        crud::backfill_related_posts(pool).await?
    } else {
        0
    };

    // Capacidade inicial com teto: a lista cresce conforme o uso, sem
    // pré-alocar pelo tamanho total vindo do banco (CodeQL #20).
    let mut results = Vec::with_capacity(posts.len().min(1024));
    for post in &posts {
        let probe = check_media && media_ids.contains(&post.id);
        results.push(validate_post(post, probe, client).await);
    }

    let failing: Vec<ValidationResult> = results.into_iter().filter(|r| !r.valid).collect();
    let mut issue_totals = BTreeMap::new();
    for r in &failing {
        for key in r.issues.keys() {
            *issue_totals.entry(key.clone()).or_insert(0) += 1;
        }
    }

    let report = SelfAuditReport {
        checked_at: utcnow().format("%Y-%m-%dT%H:%M:%S").to_string(),
        total_checked: posts.len(),
        healthy: posts.len().saturating_sub(failing.len()),
        failing_count: failing.len(),
        fixed_content: fixed_content_count,
        fixed_categories: fixed_category_count,
        fixed_affiliates: fixed_affiliate_count,
        relinked,
        issue_totals,
        samples: failing.into_iter().take(15).collect(),
    };

    if let Ok(compact_json) = serde_json::to_string(&serde_json::json!({
        "checked_at": report.checked_at,
        "total_checked": report.total_checked,
        "healthy": report.healthy,
        "failing_count": report.failing_count,
        "fixed_content": report.fixed_content,
        "fixed_categories": report.fixed_categories,
        "fixed_affiliates": report.fixed_affiliates,
        "relinked": report.relinked,
        "issue_totals": report.issue_totals,
    })) {
        crud::set_setting(pool, REPORT_SETTING_KEY, &compact_json).await?;
    }

    Ok(report)
}
