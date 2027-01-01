use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, RwLock};
use std::time::Duration;

use regex::Regex;
use reqwest::Client;
use serde_json::Value;

use sha2::{Digest, Sha256};

use crate::config::Settings;
use crate::crud;
use crate::db::DbPool;

pub const WIDTH: u32 = 1200;
pub const HEIGHT: u32 = 600;
pub const ATTRIBUTION: &str = "*Fotos: [Wikimedia Commons](https://commons.wikimedia.org)*";
pub const USER_AGENT: &str =
    "BlogTurismoAPI/1.0 (+https://github.com/lucasemmanuelfda/blog-turismo-api)";

pub const BAD_TERMS: &[&str] = &[
    "map", "mapa", "plan", "diagram", "chart", "flag", "bandeira",
    "coat of arms", "brasao", "brasão", "escudo", "logo", "locator",
    "satellite", "satelite", "document", "esquema", "icon", ".gif",
    "infographic", "infografico", "simbolo", "símbolo", ".tif", ".tiff",
    "lossy-page", "specimen",
    "conferencia", "conferência", "evento", "governo", "ciencia", "ciência",
    "animal", "palestra", "entrada de", "placa", "portrait", "retrato",
    "selo", "prefeitura", "camara", "câmara",
    "pmm", "payload", "module", "spacecraft", "tanager", "bird", "ave ",
    "passaro", "pássaro", "insect", "inseto", "herbarium", "fossil", "fóssil",
];

const STOPWORDS_DESTINO: &[&str] = &[
    "guia", "roteiro", "dicas", "melhor", "melhores", "como", "onde", "quando", "ir",
    "viagem", "destinos", "sobre", "visitar", "fazer", "dias", "turismo", "ecoturismo",
    "completo", "completa", "pratico", "pratica", "primeira", "expedicao", "expedição",
    "alem", "além", "para", "sua", "pelo", "pela", "tudo", "vale", "pena", "passeio", "passeios",
    "definitivo", "definitiva", "atualizado", "atualizada",
];

static LIST_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[-*]\s+|\d+[.)]\s+)").expect("valid list regex"));
static MD_IMG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"!\[[^\]]*\]\(https?://[^)\s]+\)").expect("valid img regex"));
static ATTR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\n*\*Fotos:.*?\*").expect("valid attribution regex"));

/// Simple bounded LRU-ish cache (128 entries) for `is_image_url_live`.
struct BoundedUrlCache {
    map: HashMap<String, bool>,
    order: VecDeque<String>,
    cap: usize,
}

impl BoundedUrlCache {
    fn new(cap: usize) -> Self {
        Self {
            map: HashMap::with_capacity(cap),
            order: VecDeque::with_capacity(cap),
            cap,
        }
    }

    fn get(&self, key: &str) -> Option<bool> {
        self.map.get(key).copied()
    }

    fn insert(&mut self, key: String, val: bool) {
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.map.entry(key.clone()) {
            e.insert(val);
            return;
        }
        if self.order.len() >= self.cap {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, val);
    }
}

static LIVE_CACHE: LazyLock<RwLock<BoundedUrlCache>> =
    LazyLock::new(|| RwLock::new(BoundedUrlCache::new(128)));

pub fn clear_live_cache() {
    if let Ok(mut guard) = LIVE_CACHE.write() {
        guard.map.clear();
        guard.order.clear();
    }
}

/// Per-URL photo credit ("Autor (Licença) — via Fonte") captured during
/// the image searches, so `insert_images`/`add_attribution` — whose public
/// signatures only carry URLs — can still print author/license credits.
/// Bounded like the live cache; a miss just falls back to the generic
/// generic attribution.
static CREDIT_CACHE: LazyLock<RwLock<HashMap<String, String>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

fn remember_credit(url: &str, credit: &str) {
    if credit.trim().is_empty() {
        return;
    }
    if let Ok(mut guard) = CREDIT_CACHE.write() {
        if guard.len() >= 256 && !guard.contains_key(url) {
            guard.clear();
        }
        guard.insert(url.to_string(), credit.to_string());
    }
}

fn credit_for(url: &str) -> Option<String> {
    CREDIT_CACHE.read().ok()?.get(url).cloned()
}

/// Placeholder/stock hosts that must never be published as destination photos.
pub fn is_placeholder_image_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("picsum.photos")
}

/// Strips HTML tags/entities from a Wikimedia extmetadata value and removes
/// markdown-breaking characters, returning plain text.
fn clean_credit_text(raw: &str) -> String {
    static TAG_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<[^>]*>").expect("valid tag regex"));
    let no_tags = TAG_RE.replace_all(raw, " ");
    let decoded = no_tags
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">");
    let plain: String = decoded
        .chars()
        .filter(|c| !matches!(c, '*' | '_' | '`' | '[' | ']' | '(' | ')' | '\n' | '\r'))
        .collect();
    let collapsed = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(120).collect::<String>().trim().to_string()
}

/// Builds "Autor (Licença)" from a Wikimedia `extmetadata` object, using
/// whichever of author/license the API actually provides.
fn credit_from_extmetadata(info: &Value) -> Option<String> {
    let meta = info.get("extmetadata")?;
    let field = |key: &str| {
        meta.get(key)
            .and_then(|v| v.get("value"))
            .and_then(|v| v.as_str())
            .map(clean_credit_text)
            .filter(|s| !s.is_empty())
    };
    let author = field("Artist");
    let license = field("LicenseShortName").or_else(|| field("License"));
    match (author, license) {
        (Some(a), Some(l)) => Some(format!("{a} ({l})")),
        (Some(a), None) => Some(a),
        (None, Some(l)) => Some(l),
        (None, None) => None,
    }
}

pub fn is_valid_travel_photo(
    title: &str,
    mime: &str,
    thumb_url: &str,
    width: Option<u64>,
    height: Option<u64>,
) -> bool {
    let mime_lower = mime.to_lowercase();
    let thumb_lower = thumb_url.to_lowercase();
    let title_lower = title.to_lowercase();

    for ext in [".tif", ".tiff", ".svg", ".gif", "lossy-page"] {
        if thumb_lower.contains(ext) || title_lower.contains(ext) {
            return false;
        }
    }

    if !mime_lower.is_empty()
        && !(mime_lower.starts_with("image/jpeg") || mime_lower.starts_with("image/jpg"))
    {
        return false;
    }

    if !(thumb_lower.contains(".jpg") || thumb_lower.contains(".jpeg")) {
        return false;
    }

    if let (Some(w), Some(h)) = (width, height) {
        if w < 800 || h == 0 || (w as f64 / h as f64) < 1.15 {
            return false;
        }
    }

    !BAD_TERMS.iter().any(|term| title_lower.contains(term))
}

/// SSRF guard for URLs that come from third-party APIs / AI content:
/// only http(s), no embedded credentials, and the host must not be
/// localhost, an intranet name, or a private/reserved IP literal.
/// (A public hostname that resolves to a private address via DNS is
/// not covered here; redirects are followed by reqwest as before.)
pub fn is_public_http_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host == "localhost"
        || !host.contains('.')
        || [".localhost", ".local", ".internal", ".intranet", ".home.arpa"]
            .iter()
            .any(|suffix| host.ends_with(suffix))
    {
        return false;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            let [a, b, c, _] = ip.octets();
            !(a == 0
                || a == 10
                || a == 127
                || (a == 100 && (64..=127).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 192 && b == 0 && c == 2)
                || (a == 192 && b == 88 && c == 99)
                || (a == 192 && b == 168)
                || (a == 198 && (b == 18 || b == 19))
                || (a == 198 && b == 51 && c == 100)
                || (a == 203 && b == 0 && c == 113)
                || a >= 224)
        }
        Ok(std::net::IpAddr::V6(ip)) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return is_public_http_url(&format!("http://{v4}/"));
            }
            let seg = ip.segments();
            !(ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || (seg[0] & 0xfe00) == 0xfc00
                || (seg[0] & 0xffc0) == 0xfe80
                || (seg[0] == 0x2001 && seg[1] == 0x0db8))
        }
        Err(_) => true,
    }
}

pub async fn is_image_url_live(client: &Client, url: &str) -> bool {
    if !is_public_http_url(url) {
        return false;
    }
    if let Ok(guard) = LIVE_CACHE.read() {
        if let Some(hit) = guard.get(url) {
            return hit;
        }
    }

    let ok = probe_image_url(client, url, Duration::from_secs(5)).await;
    if let Ok(mut guard) = LIVE_CACHE.write() {
        guard.insert(url.to_string(), ok);
    }
    ok
}

async fn probe_image_url(client: &Client, url: &str, timeout: Duration) -> bool {
    let head = client
        .head(url)
        .timeout(timeout)
        .header("User-Agent", USER_AGENT)
        .send()
        .await;

    match head {
        Ok(resp) if resp.status().as_u16() == 200 => {
            let ct = resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_lowercase();
            return ct.contains("image/");
        }
        Ok(resp) if matches!(resp.status().as_u16(), 405 | 301 | 302 | 307 | 308) => {}
        Ok(_) | Err(_) => return false,
    }

    let get = client
        .get(url)
        .timeout(timeout)
        .header("User-Agent", USER_AGENT)
        .header("Range", "bytes=0-511")
        .send()
        .await;
    match get {
        Ok(mut resp) if resp.status().is_success() || resp.status().as_u16() == 206 => {
            let ct = resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_lowercase();
            if !ct.contains("image/") {
                return false;
            }
            matches!(resp.chunk().await, Ok(Some(bytes)) if !bytes.is_empty())
        }
        _ => false,
    }
}

pub fn extract_clean_keyword(topic: &str, tags: &[String]) -> String {
    for tag in tags {
        let spaced = tag.trim().replace(['-', '_'], " ");
        let cleaned: String = spaced
            .chars()
            .filter(|c| c.is_alphanumeric() || c.is_whitespace())
            .collect();
        let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        if cleaned.chars().count() > 2
            && !STOPWORDS_DESTINO.contains(&cleaned.to_lowercase().as_str())
        {
            return cleaned;
        }
    }

    let spaced: String = topic
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' })
        .collect();
    let words: Vec<&str> = spaced
        .split_whitespace()
        .filter(|w| w.chars().count() > 2 && !STOPWORDS_DESTINO.contains(w))
        .collect();

    if words.len() >= 2 {
        format!("{} {}", words[0], words[1])
    } else if let Some(first) = words.first() {
        (*first).to_string()
    } else {
        "brasil turismo".to_string()
    }
}

pub async fn wikimedia_search(
    client: &Client,
    base_url: &str,
    keyword: &str,
    n: usize,
    verify_live: bool,
) -> Vec<String> {
    let limit = (n * 5).max(15);
    let url = format!(
        "{}?action=query&format=json&generator=search&gsrsearch={}&gsrnamespace=6&gsrlimit={limit}&prop=imageinfo&iiprop=url%7Cmime%7Csize%7Cextmetadata&iiurlwidth={WIDTH}",
        base_url,
        urlencoding::encode(&format!("filetype:bitmap {keyword}"))
    );

    let mut payload: Option<Value> = None;
    for attempt in 0..3 {
        let resp = client
            .get(&url)
            .timeout(Duration::from_secs(10))
            .header("User-Agent", USER_AGENT)
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => {
                if let Ok(json) = r.json::<Value>().await {
                    // The API answers HTTP 200 with an error payload when
                    // search is overloaded ("cirrussearch-too-busy-error");
                    // that is transient, so retry instead of giving up
                    // with zero photos.
                    if json.get("error").is_some() && attempt < 2 {
                        tokio::time::sleep(Duration::from_millis(300 * (attempt as u64 + 1)))
                            .await;
                        continue;
                    }
                    payload = Some(json);
                    break;
                }
            }
            Ok(r) if matches!(r.status().as_u16(), 429 | 500 | 502 | 503 | 504) && attempt < 2 => {
                tokio::time::sleep(Duration::from_millis(300 * (attempt as u64 + 1))).await;
            }
            Ok(r) => {
                tracing::warn!(status = %r.status(), "Wikimedia Commons indisponível");
                return Vec::new();
            }
            Err(e) if attempt < 2 => {
                tracing::debug!(error = %e.without_url(), attempt, "Wikimedia Commons retry");
                tokio::time::sleep(Duration::from_millis(300 * (attempt as u64 + 1))).await;
            }
            Err(e) => {
                tracing::warn!(error = %e.without_url(), "Wikimedia Commons indisponível");
                return Vec::new();
            }
        }
    }

    let Some(pages) = payload
        .as_ref()
        .and_then(|v| v.get("query"))
        .and_then(|q| q.get("pages"))
        .and_then(|p| p.as_object())
    else {
        return Vec::new();
    };

    // Generator search ranks by relevance in each page's `index`; the pages
    // object itself is unordered, so restore that ranking before filtering.
    let mut ranked: Vec<&Value> = pages.values().collect();
    ranked.sort_by_key(|page| page.get("index").and_then(|v| v.as_u64()).unwrap_or(u64::MAX));

    let mut out = Vec::new();
    for page in ranked {
        let info = page
            .get("imageinfo")
            .and_then(|a| a.as_array())
            .and_then(|a| a.first());
        let Some(info) = info else { continue };
        let thumb = info.get("thumburl").and_then(|v| v.as_str()).unwrap_or("");
        let mime = info.get("mime").and_then(|v| v.as_str()).unwrap_or("");
        let title = page.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let width = info.get("width").and_then(|v| v.as_u64());
        let height = info.get("height").and_then(|v| v.as_u64());

        if !thumb.is_empty()
            && !is_placeholder_image_url(thumb)
            && is_valid_travel_photo(title, mime, thumb, width, height)
        {
            let clean = thumb.split('&').next().unwrap_or(thumb).to_string();
            if !out.contains(&clean) && (!verify_live || is_image_url_live(client, &clean).await) {
                if let Some(credit) = credit_from_extmetadata(info) {
                    remember_credit(&clean, &format!("{credit} — via Wikimedia Commons"));
                }
                out.push(clean);
            }
        }
        if out.len() >= n {
            break;
        }
    }
    out
}

/// Licenses allowed on this monetized blog: commercial use + cropping.
/// NC (non-commercial) and ND (no derivatives) are always rejected.
const OPENVERSE_ALLOWED_LICENSES: &[&str] = &["cc0", "pdm", "by", "by-sa"];

fn license_display(license: &str, version: Option<&str>) -> String {
    let base = match license.to_ascii_lowercase().as_str() {
        "cc0" => "CC0".to_string(),
        "pdm" => "Public Domain".to_string(),
        other => format!("CC {}", other.to_uppercase()),
    };
    match version.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) if base.starts_with("CC ") => format!("{base} {v}"),
        _ => base,
    }
}

/// Anti-irrelevance filter shared by the fallback sources: same BAD_TERMS
/// as Wikimedia, landscape and big enough for a cover when size is known.
fn is_valid_fallback_photo(title: &str, width: Option<u64>, height: Option<u64>) -> bool {
    let title_lower = title.to_lowercase();
    if BAD_TERMS.iter().any(|term| title_lower.contains(term)) {
        return false;
    }
    if let (Some(w), Some(h)) = (width, height) {
        if w < 800 || h == 0 || (w as f64 / h as f64) < 1.15 {
            return false;
        }
    }
    true
}

// Logs de erro usam without_url(): a chave do Pixabay vai na query
// string e o Display do reqwest inclui a URL completa.
async fn get_json_retry(
    client: &Client,
    url: &str,
    source: &str,
    attempts: u64,
) -> Option<Value> {
    for attempt in 0..attempts {
        let resp = client
            .get(url)
            .timeout(Duration::from_secs(8))
            .header("User-Agent", USER_AGENT)
            .send()
            .await;
        match resp {
            Ok(r) if r.status().is_success() => {
                if let Ok(json) = r.json::<Value>().await {
                    // Error payloads with HTTP 200 (e.g. Openverse
                    // throttling detail) are transient, not "no photos".
                    if (json.get("error").is_some() || json.get("detail").is_some())
                        && attempt + 1 < attempts
                    {
                        tokio::time::sleep(Duration::from_millis(300 * (attempt + 1))).await;
                        continue;
                    }
                    return Some(json);
                }
            }
            Ok(r) if matches!(r.status().as_u16(), 429 | 500 | 502 | 503 | 504)
                && attempt + 1 < attempts =>
            {
                tokio::time::sleep(Duration::from_millis(300 * (attempt + 1))).await;
            }
            Ok(r) => {
                tracing::warn!(status = %r.status(), source, "fonte de imagens indisponível");
                return None;
            }
            Err(e) if attempt + 1 < attempts => {
                tracing::debug!(error = %e.without_url(), attempt, source, "fonte de imagens retry");
                tokio::time::sleep(Duration::from_millis(300 * (attempt + 1))).await;
            }
            Err(e) => {
                tracing::warn!(error = %e.without_url(), source, "fonte de imagens indisponível");
                return None;
            }
        }
    }
    None
}

/// Openverse (WordPress): aggregates Creative Commons / public-domain
/// photos. Anonymous use is rate-limited, which is fine for a fallback.
/// Only commercial, croppable licenses pass — checked again client-side
/// even though the API filter already asks for them.
pub async fn openverse_search(
    client: &Client,
    base_url: &str,
    keyword: &str,
    n: usize,
    verify_live: bool,
) -> Vec<String> {
    let sep = if base_url.contains('?') { "&" } else { "?" };
    let url = format!(
        "{base_url}{sep}q={}&license_type=commercial&license={}&page_size={}&aspect_ratio=wide",
        urlencoding::encode(keyword),
        OPENVERSE_ALLOWED_LICENSES.join(","),
        (n * 5).clamp(5, 20),
    );
    let Some(payload) = get_json_retry(client, &url, "openverse", 2).await else {
        return Vec::new();
    };
    let Some(results) = payload.get("results").and_then(|r| r.as_array()) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in results {
        let license = item
            .get("license")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !OPENVERSE_ALLOWED_LICENSES.contains(&license.as_str()) {
            continue; // nc/nd/unknown: never on a monetized blog
        }
        let filetype = item
            .get("filetype")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !filetype.is_empty() && !matches!(filetype.as_str(), "jpg" | "jpeg") {
            continue;
        }
        let img_url = item.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let width = item.get("width").and_then(|v| v.as_u64());
        let height = item.get("height").and_then(|v| v.as_u64());
        if img_url.is_empty()
            || is_placeholder_image_url(img_url)
            || !is_valid_fallback_photo(title, width, height)
            || out.contains(&img_url.to_string())
        {
            continue;
        }
        if verify_live && !is_image_url_live(client, img_url).await {
            continue;
        }
        let creator = item
            .get("creator")
            .and_then(|v| v.as_str())
            .map(clean_credit_text)
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "Autor desconhecido".to_string());
        let version = item.get("license_version").and_then(|v| v.as_str());
        let landing = item
            .get("foreign_landing_url")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let credit = if landing.is_empty() {
            format!("{creator} ({}) — via Openverse", license_display(&license, version))
        } else {
            format!(
                "{creator} ({}) — via Openverse ({landing})",
                license_display(&license, version)
            )
        };
        remember_credit(img_url, &credit);
        out.push(img_url.to_string());
        if out.len() >= n {
            break;
        }
    }
    out
}

/// Pexels stock photos (commercial use allowed, credit not required but
/// recorded anyway). Only runs when PEXELS_API_KEY is configured.
pub async fn pexels_search(
    client: &Client,
    settings: &Settings,
    keyword: &str,
    n: usize,
    verify_live: bool,
) -> Vec<String> {
    if settings.pexels_api_key.trim().is_empty() {
        return Vec::new();
    }
    let sep = if settings.pexels_api_url.contains('?') { "&" } else { "?" };
    let url = format!(
        "{}{sep}query={}&per_page={}&orientation=landscape&size=large",
        settings.pexels_api_url,
        urlencoding::encode(keyword),
        (n * 5).clamp(5, 20),
    );
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(8))
        .header("User-Agent", USER_AGENT)
        .header("Authorization", settings.pexels_api_key.trim())
        .send()
        .await;
    let payload = match resp {
        Ok(r) if r.status().is_success() => r.json::<Value>().await.ok(),
        Ok(r) => {
            tracing::warn!(status = %r.status(), source = "pexels", "fonte de imagens indisponível");
            None
        }
        Err(e) => {
            tracing::warn!(error = %e.without_url(), source = "pexels", "fonte de imagens indisponível");
            None
        }
    };
    let Some(photos) = payload
        .as_ref()
        .and_then(|v| v.get("photos"))
        .and_then(|p| p.as_array())
    else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for photo in photos {
        let img_url = photo
            .get("src")
            .and_then(|src| {
                src.get("large2x")
                    .or_else(|| src.get("large"))
                    .or_else(|| src.get("original"))
            })
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let alt = photo.get("alt").and_then(|v| v.as_str()).unwrap_or("");
        let width = photo.get("width").and_then(|v| v.as_u64());
        let height = photo.get("height").and_then(|v| v.as_u64());
        if img_url.is_empty()
            || is_placeholder_image_url(img_url)
            || !is_valid_fallback_photo(alt, width, height)
            || out.contains(&img_url.to_string())
        {
            continue;
        }
        if verify_live && !is_image_url_live(client, img_url).await {
            continue;
        }
        let photographer = photo
            .get("photographer")
            .and_then(|v| v.as_str())
            .map(clean_credit_text)
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "Autor desconhecido".to_string());
        let page = photo.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let credit = if page.is_empty() {
            format!("{photographer} (Pexels License) — via Pexels")
        } else {
            format!("{photographer} (Pexels License) — via Pexels ({page})")
        };
        remember_credit(img_url, &credit);
        out.push(img_url.to_string());
        if out.len() >= n {
            break;
        }
    }
    out
}

/// Pixabay stock photos (commercial use allowed, credit not required but
/// recorded anyway). Only runs when PIXABAY_API_KEY is configured. The
/// key travels in the query string per Pixabay's API, so this URL is
/// never logged.
pub async fn pixabay_search(
    client: &Client,
    settings: &Settings,
    keyword: &str,
    n: usize,
    verify_live: bool,
) -> Vec<String> {
    if settings.pixabay_api_key.trim().is_empty() {
        return Vec::new();
    }
    let sep = if settings.pixabay_api_url.contains('?') { "&" } else { "?" };
    let url = format!(
        "{}{sep}key={}&q={}&image_type=photo&orientation=horizontal&per_page={}&safesearch=true",
        settings.pixabay_api_url,
        urlencoding::encode(settings.pixabay_api_key.trim()),
        urlencoding::encode(keyword),
        (n * 5).clamp(3, 20),
    );
    let Some(payload) = get_json_retry(client, &url, "pixabay", 1).await else {
        return Vec::new();
    };
    let Some(hits) = payload.get("hits").and_then(|h| h.as_array()) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for hit in hits {
        let img_url = hit
            .get("largeImageURL")
            .or_else(|| hit.get("webformatURL"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let tags = hit.get("tags").and_then(|v| v.as_str()).unwrap_or("");
        let width = hit.get("imageWidth").and_then(|v| v.as_u64());
        let height = hit.get("imageHeight").and_then(|v| v.as_u64());
        if img_url.is_empty()
            || is_placeholder_image_url(img_url)
            || !is_valid_fallback_photo(tags, width, height)
            || out.contains(&img_url.to_string())
        {
            continue;
        }
        if verify_live && !is_image_url_live(client, img_url).await {
            continue;
        }
        let user = hit
            .get("user")
            .and_then(|v| v.as_str())
            .map(clean_credit_text)
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "Autor desconhecido".to_string());
        let page = hit.get("pageURL").and_then(|v| v.as_str()).unwrap_or("");
        let credit = if page.is_empty() {
            format!("{user} (Pixabay Content License) — via Pixabay")
        } else {
            format!("{user} (Pixabay Content License) — via Pixabay ({page})")
        };
        remember_credit(img_url, &credit);
        out.push(img_url.to_string());
        if out.len() >= n {
            break;
        }
    }
    out
}

/// Minimal standard-base64 decoder (no new dependency for one call site).
pub fn decode_base64_pub(input: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        if pad > 2 {
            return None;
        }
        let mut acc: u32 = 0;
        for (i, &c) in chunk.iter().enumerate() {
            let v = if c == b'=' { 0 } else { val(c)? };
            acc |= v << (18 - 6 * i);
        }
        out.push((acc >> 16) as u8);
        if pad < 2 {
            out.push((acc >> 8) as u8);
        }
        if pad < 1 {
            out.push(acc as u8);
        }
    }
    Some(out)
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let acc = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[(acc >> 18) as usize & 63] as char);
        out.push(TABLE[(acc >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(acc >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[acc as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// The AI image call carries a bearer token, so the endpoint must be
/// HTTPS. Plain HTTP is accepted only on loopback (local test doubles);
/// anything else would send the token in cleartext (CodeQL #21).
fn ai_endpoint(raw: &str) -> Option<url::Url> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let safe = match parsed.scheme() {
        "https" => parsed.host_str().is_some(),
        "http" => matches!(
            parsed.host_str(),
            Some("127.0.0.1" | "localhost" | "::1")
        ),
        _ => false,
    };
    safe.then_some(parsed)
}

/// Last-resort illustrative cover generated by Cloudflare Workers AI
/// (FLUX.1 schnell, Apache-2.0, commercial use OK; free daily quota —
/// when it runs out the call fails and the post goes out without a
/// cover). Only runs when CF_AI_ACCOUNT_ID + CF_AI_API_TOKEN are
/// configured and no legal real photo was found. The JPEG is stored in
/// app_settings and served by GET /images/ai/{id} on this API, so no
/// extra hosting service is needed. It is always credited as an
/// AI-generated illustration, never as a real photo of the destination.
pub async fn ai_generated_cover(
    client: &Client,
    settings: &Settings,
    pool: &DbPool,
    keyword: &str,
) -> Option<String> {
    let account = settings.cf_ai_account_id.trim();
    let token = settings.cf_ai_api_token.trim();
    if account.is_empty() || token.is_empty() {
        return None;
    }
    let url = if settings.cf_ai_image_api_url.trim().is_empty() {
        format!(
            "https://api.cloudflare.com/client/v4/accounts/{account}/ai/run/{}",
            settings.cf_ai_image_model.trim()
        )
    } else {
        settings.cf_ai_image_api_url.trim().to_string()
    };
    let Some(endpoint) = ai_endpoint(&url) else {
        tracing::warn!(source = "workers-ai", "endpoint de imagem IA recusado: exige HTTPS");
        return None;
    };
    let prompt = format!(
        "Ilustração de viagem genérica inspirada no tema '{keyword}': paisagem turística          bonita com luz natural, cores vivas, composição ampla. Não é réplica de nenhum          lugar famoso específico. Sem pessoas identificáveis, sem texto, sem logo,          sem marca d'água."
    );
    let resp = client
        .post(endpoint)
        .timeout(Duration::from_secs(60))
        .header("User-Agent", USER_AGENT)
        .header("Authorization", format!("Bearer {token}"))
        .json(&serde_json::json!({"prompt": prompt, "steps": 4}))
        .send()
        .await;
    let payload = match resp {
        Ok(r) if r.status().is_success() => r.json::<Value>().await.ok(),
        Ok(r) => {
            // Includes free-quota exhaustion: fall through to no cover.
            tracing::warn!(status = %r.status(), source = "workers-ai", "geração de imagem indisponível");
            None
        }
        Err(e) => {
            tracing::warn!(error = %e.without_url(), source = "workers-ai", "geração de imagem indisponível");
            None
        }
    }?;
    if payload.get("success").and_then(|v| v.as_bool()) == Some(false) {
        tracing::warn!(source = "workers-ai", "geração de imagem recusada");
        return None;
    }
    let b64 = payload
        .get("result")
        .and_then(|r| r.get("image"))
        .and_then(|v| v.as_str())?;
    let jpeg = decode_base64_pub(b64)?;
    if !(10_000..=5_000_000).contains(&jpeg.len()) || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        tracing::warn!(source = "workers-ai", "imagem gerada inválida");
        return None;
    }
    let digest = Sha256::digest(&jpeg);
    let id: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    crud::set_setting(pool, &format!("ai_image:{id}"), &encode_base64(&jpeg))
        .await
        .ok()?;
    let public_url = format!(
        "{}/images/ai/{id}.jpg",
        settings.public_api_url.trim_end_matches('/')
    );
    remember_credit(
        &public_url,
        "Imagem ilustrativa gerada por IA (Cloudflare Workers AI, FLUX.1 schnell)",
    );
    tracing::info!(fonte = "workers-ai", encontradas = 1, "busca de imagens");
    Some(public_url)
}

pub async fn image_urls(
    client: &Client,
    settings: &Settings,
    pool: Option<&DbPool>,
    topic: &str,
    tags: &[String],
    n: usize,
) -> Vec<String> {
    let keyword = extract_clean_keyword(topic, tags);
    // Legal fallback chain, in order, all searched by the destination
    // keyword with the same anti-irrelevance filters:
    //   1. Wikimedia Commons (CC/public domain)
    //   2. Openverse (CC/public domain, commercial licenses only)
    //   3. Pexels / Pixabay stock (only with a configured free API key)
    // Never news portals (G1/UOL/...), Google Images or third-party
    // Instagram: those photos are copyrighted. Never placeholder/random
    // images (picsum) and no broadening to generic terms. If every legal
    // source fails, the post simply goes out without images.
    // `validate_images=false` only skips the live-URL probe, not the source.
    let mut urls = wikimedia_search(
        client,
        &settings.wikimedia_api_url,
        &keyword,
        n,
        settings.validate_images,
    )
    .await;
    tracing::info!(fonte = "wikimedia", encontradas = urls.len(), "busca de imagens");

    if urls.len() < n {
        let extra = openverse_search(
            client,
            &settings.openverse_api_url,
            &keyword,
            n - urls.len(),
            settings.validate_images,
        )
        .await;
        tracing::info!(fonte = "openverse", encontradas = extra.len(), "busca de imagens");
        urls.extend(extra);
    }
    if urls.len() < n {
        let extra = pexels_search(
            client,
            settings,
            &keyword,
            n - urls.len(),
            settings.validate_images,
        )
        .await;
        if !settings.pexels_api_key.trim().is_empty() {
            tracing::info!(fonte = "pexels", encontradas = extra.len(), "busca de imagens");
        }
        urls.extend(extra);
    }
    if urls.len() < n {
        let extra = pixabay_search(
            client,
            settings,
            &keyword,
            n - urls.len(),
            settings.validate_images,
        )
        .await;
        if !settings.pixabay_api_key.trim().is_empty() {
            tracing::info!(fonte = "pixabay", encontradas = extra.len(), "busca de imagens");
        }
        urls.extend(extra);
    }

    if urls.is_empty() {
        if let Some(pool) = pool {
            if let Some(ai_url) = ai_generated_cover(client, settings, pool, &keyword).await {
                urls.push(ai_url);
            }
        }
    }

    let mut seen = std::collections::HashSet::new();
    urls.into_iter()
        .filter(|u| !is_placeholder_image_url(u) && seen.insert(u.clone()))
        .take(n)
        .collect()
}

pub fn strip_markdown_images(content: &str) -> String {
    let stripped = MD_IMG_RE.replace_all(content, "");
    let stripped = ATTR_RE.replace_all(&stripped, "\n");
    stripped
        .lines()
        // Drop per-photo credit captions too, so refreshing a post's images
        // does not accumulate stale credits for photos that were removed.
        .filter(|line| {
            let t = line.trim();
            !t.is_empty()
                && !t.starts_with("*Foto:")
                && !t.starts_with("*Fotos:")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_table_or_list_line(line: &str) -> bool {
    let s = line.trim_start();
    s.starts_with('|') || LIST_LINE_RE.is_match(s)
}

fn alt_for(url: &str, base_alt: &str, index: usize) -> String {
    // AI-generated covers are illustrative, never a real photo of the
    // destination — say so in the alt text too, not only in the credit.
    let ai = credit_for(url)
        .map(|c| c.contains("gerada por IA"))
        .unwrap_or(false);
    if ai {
        format!("Imagem ilustrativa gerada por IA inspirada em {base_alt}")
    } else if index == 0 {
        format!("Foto ilustrativa de {base_alt}")
    } else {
        format!("Foto ilustrativa de {base_alt} ({})", index + 1)
    }
}

/// Inserts images at safe paragraph boundaries (~25%, 50%, 75%) outside tables, lists,
/// headings, and fenced code blocks.
pub fn insert_images(content: &str, urls: &[String], title: &str) -> (String, String) {
    // Defense in depth: placeholder photos never get inserted, even if a
    // caller hands one over; no relevant photo means no image at all.
    let urls: Vec<String> = urls
        .iter()
        .filter(|u| !u.trim().is_empty() && !is_placeholder_image_url(u))
        .cloned()
        .collect();
    if urls.is_empty() {
        return (content.to_string(), String::new());
    }
    let urls: &[String] = &urls;
    let lines: Vec<&str> = content.split('\n').collect();
    let total = lines.len().max(1);
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + urls.len() * 2);
    let mut inserted = 0usize;
    let mut in_fence = false;
    let base_alt = if title.trim().is_empty() {
        "destino turístico"
    } else {
        title.trim()
    };

    for (i, &line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
        }
        out.push(line.to_string());

        if in_fence || inserted >= urls.len() {
            continue;
        }
        let ratio = (i + 1) as f64 / total as f64;
        if ratio < (inserted + 1) as f64 * 0.25 {
            continue;
        }
        let next_line = lines[i + 1..]
            .iter()
            .copied()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        if is_table_or_list_line(line) || is_table_or_list_line(next_line) {
            continue;
        }
        if trimmed.starts_with('#') {
            continue;
        }
        let alt = alt_for(&urls[inserted], base_alt, inserted);
        out.push(String::new());
        out.push(format!("![{alt}]({})", urls[inserted]));
        if let Some(credit) = credit_for(&urls[inserted]) {
            out.push(format!("*Foto: {credit}*"));
        }
        inserted += 1;
    }

    while inserted < urls.len() {
        let alt = alt_for(&urls[inserted], base_alt, inserted);
        out.push(String::new());
        out.push(format!("![{alt}]({})", urls[inserted]));
        if let Some(credit) = credit_for(&urls[inserted]) {
            out.push(format!("*Foto: {credit}*"));
        }
        inserted += 1;
    }

    (out.join("\n"), urls[0].clone())
}

pub fn add_attribution(content: &str, urls: &[String]) -> String {
    let cleaned = ATTR_RE.replace_all(content, "\n");
    let cleaned = cleaned.trim_matches('\n');
    let usable: Vec<&String> = urls
        .iter()
        .filter(|u| !is_placeholder_image_url(u))
        .collect();
    if usable.is_empty() {
        return cleaned.to_string();
    }
    // Author/license/source credits captured from whichever legal source
    // supplied each photo (Wikimedia, Openverse, Pexels, Pixabay).
    let mut credits: Vec<String> = Vec::new();
    let mut has_uncredited_wikimedia = false;
    for url in &usable {
        match credit_for(url) {
            Some(credit) if !credits.contains(&credit) => credits.push(credit),
            Some(_) => {}
            None if url.contains("wikimedia.org") => has_uncredited_wikimedia = true,
            None => {}
        }
    }
    if credits.is_empty() {
        if has_uncredited_wikimedia {
            format!("{cleaned}\n\n{ATTRIBUTION}")
        } else {
            cleaned.to_string()
        }
    } else {
        format!("{cleaned}\n\n*Fotos: {}*", credits.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn credit_parses_author_and_license_and_strips_html() {
        let info = json!({
            "extmetadata": {
                "Artist": {"value": "<a href=\"//commons.wikimedia.org/wiki/User:Ana\">Ana Souza</a>"},
                "LicenseShortName": {"value": "CC BY-SA 4.0"}
            }
        });
        assert_eq!(
            credit_from_extmetadata(&info).as_deref(),
            Some("Ana Souza (CC BY-SA 4.0)")
        );
        let only_license = json!({
            "extmetadata": {"LicenseShortName": {"value": "CC0"}}
        });
        assert_eq!(credit_from_extmetadata(&only_license).as_deref(), Some("CC0"));
        assert_eq!(credit_from_extmetadata(&json!({})), None);
    }

    #[test]
    fn public_http_url_blocks_private_and_intranet_hosts() {
        for blocked in [
            "http://127.0.0.1/admin",
            "http://2130706433/admin",
            "http://10.0.0.5/x.jpg",
            "http://172.16.1.1/x.jpg",
            "http://192.168.0.1/x.jpg",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]/x.jpg",
            "http://[::ffff:127.0.0.1]/x.jpg",
            "http://[fe80::1]/x.jpg",
            "https://localhost/x.jpg",
            "https://servidor.local/x.jpg",
            "https://intranet/x.jpg",
            "https://user:pass@upload.wikimedia.org/x.jpg",
            "file:///etc/passwd",
        ] {
            assert!(!is_public_http_url(blocked), "{blocked}");
        }
        assert!(is_public_http_url(
            "https://upload.wikimedia.org/wikipedia/commons/a/ab/Foto.jpg"
        ));
        assert!(is_public_http_url("https://images.pexels.com/photos/1/x.jpg"));
    }

    #[test]
    fn ai_endpoint_requires_https_except_loopback() {
        assert!(ai_endpoint(
            "https://api.cloudflare.com/client/v4/accounts/x/ai/run/@cf/model"
        )
        .is_some());
        assert!(ai_endpoint("http://127.0.0.1:1234/workers-ai").is_some());
        assert!(ai_endpoint("http://localhost:1234/workers-ai").is_some());
        // Token nunca sai em claro para host remoto.
        assert!(ai_endpoint("http://api.exemplo.com/workers-ai").is_none());
        assert!(ai_endpoint("https://user:pass@api.exemplo.com/x").is_none());
        assert!(ai_endpoint("file:///etc/passwd").is_none());
        assert!(ai_endpoint("nao-e-url").is_none());
    }

    #[test]
    fn insert_images_never_inserts_picsum() {
        let (content, cover) = insert_images(
            "Parágrafo um.\n\nParágrafo dois.",
            &["https://picsum.photos/seed/x/1200/600".to_string()],
            "Paraty",
        );
        assert!(!content.contains("picsum.photos"));
        assert!(cover.is_empty());
    }

    #[test]
    fn attribution_uses_captured_credit_and_strip_removes_captions() {
        let url = "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Foto.jpg/1200px-Foto.jpg";
        remember_credit(url, "Ana Souza (CC BY-SA 4.0) — via Wikimedia Commons");
        let (with_img, cover) = insert_images(
            "Parágrafo um.\n\nParágrafo dois.\n\nParágrafo três.\n\nParágrafo quatro.",
            &[url.to_string()],
            "Paraty",
        );
        assert_eq!(cover, url);
        assert!(with_img.contains("*Foto: Ana Souza (CC BY-SA 4.0) — via Wikimedia Commons*"));
        let attributed = add_attribution(&with_img, &[url.to_string()]);
        assert!(attributed.contains("*Fotos: Ana Souza (CC BY-SA 4.0) — via Wikimedia Commons*"));
        let stripped = strip_markdown_images(&attributed);
        assert!(!stripped.contains("Wikimedia Commons"));
        assert!(!stripped.contains("Foto:"));
    }
}
