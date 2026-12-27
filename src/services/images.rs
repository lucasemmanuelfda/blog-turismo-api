use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, RwLock};
use std::time::Duration;

use regex::Regex;
use reqwest::Client;
use serde_json::Value;

use crate::config::Settings;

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

/// Per-URL Wikimedia credit ("Autor (Licença)") captured during
/// `wikimedia_search`, so `insert_images`/`add_attribution` — whose public
/// signatures only carry URLs — can still print author/license credits.
/// Bounded like the live cache; a miss just falls back to the generic
/// Wikimedia Commons attribution.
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

pub async fn is_image_url_live(client: &Client, url: &str) -> bool {
    if url.is_empty() || !(url.starts_with("http://") || url.starts_with("https://")) {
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
            .timeout(Duration::from_secs(20))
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
                tracing::debug!(error = %e, attempt, "Wikimedia Commons retry");
                tokio::time::sleep(Duration::from_millis(300 * (attempt as u64 + 1))).await;
            }
            Err(e) => {
                tracing::warn!(error = %e, "Wikimedia Commons indisponível");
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
                    remember_credit(&clean, &credit);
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

pub async fn image_urls(
    client: &Client,
    settings: &Settings,
    topic: &str,
    tags: &[String],
    n: usize,
) -> Vec<String> {
    let keyword = extract_clean_keyword(topic, tags);
    // Only real, relevant Wikimedia photos: no placeholder/stock fallback
    // (never picsum.photos) and no broadening to the keyword's first word,
    // which pulled in generic photos of other places. When nothing relevant
    // is found the post simply goes out without images.
    // `validate_images=false` only skips the live-URL probe, not the source.
    let urls = wikimedia_search(
        client,
        &settings.wikimedia_api_url,
        &keyword,
        n,
        settings.validate_images,
    )
    .await;
    urls.into_iter()
        .filter(|u| !is_placeholder_image_url(u))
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
                && !(t.starts_with("*Foto:") && t.contains("Wikimedia Commons"))
                && !(t.starts_with("*Fotos:") && t.contains("Wikimedia Commons"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_table_or_list_line(line: &str) -> bool {
    let s = line.trim_start();
    s.starts_with('|') || LIST_LINE_RE.is_match(s)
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
        let alt = if inserted == 0 {
            format!("Foto ilustrativa de {base_alt}")
        } else {
            format!("Foto ilustrativa de {base_alt} ({})", inserted + 1)
        };
        out.push(String::new());
        out.push(format!("![{alt}]({})", urls[inserted]));
        if let Some(credit) = credit_for(&urls[inserted]) {
            out.push(format!("*Foto: {credit} — via Wikimedia Commons*"));
        }
        inserted += 1;
    }

    while inserted < urls.len() {
        let alt = if inserted == 0 {
            format!("Foto ilustrativa de {base_alt}")
        } else {
            format!("Foto ilustrativa de {base_alt} ({})", inserted + 1)
        };
        out.push(String::new());
        out.push(format!("![{alt}]({})", urls[inserted]));
        if let Some(credit) = credit_for(&urls[inserted]) {
            out.push(format!("*Foto: {credit} — via Wikimedia Commons*"));
        }
        inserted += 1;
    }

    (out.join("\n"), urls[0].clone())
}

pub fn add_attribution(content: &str, urls: &[String]) -> String {
    let cleaned = ATTR_RE.replace_all(content, "\n");
    let cleaned = cleaned.trim_matches('\n');
    let wiki_urls: Vec<&String> = urls
        .iter()
        .filter(|u| u.contains("wikimedia.org") && !is_placeholder_image_url(u))
        .collect();
    if wiki_urls.is_empty() {
        return cleaned.to_string();
    }
    // Author/license credits captured from the Wikimedia API when available;
    // otherwise keep the generic Commons attribution.
    let mut credits: Vec<String> = Vec::new();
    for url in &wiki_urls {
        if let Some(credit) = credit_for(url).filter(|c| !credits.contains(c)) {
            credits.push(credit);
        }
    }
    if credits.is_empty() {
        format!("{cleaned}\n\n{ATTRIBUTION}")
    } else {
        format!(
            "{cleaned}\n\n*Fotos: {} — via [Wikimedia Commons](https://commons.wikimedia.org)*",
            credits.join("; ")
        )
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
        remember_credit(url, "Ana Souza (CC BY-SA 4.0)");
        let (with_img, cover) = insert_images(
            "Parágrafo um.\n\nParágrafo dois.\n\nParágrafo três.\n\nParágrafo quatro.",
            &[url.to_string()],
            "Paraty",
        );
        assert_eq!(cover, url);
        assert!(with_img.contains("*Foto: Ana Souza (CC BY-SA 4.0) — via Wikimedia Commons*"));
        let attributed = add_attribution(&with_img, &[url.to_string()]);
        assert!(attributed.contains("*Fotos: Ana Souza (CC BY-SA 4.0) — via [Wikimedia Commons]"));
        let stripped = strip_markdown_images(&attributed);
        assert!(!stripped.contains("Wikimedia Commons"));
        assert!(!stripped.contains("Foto:"));
    }
}
