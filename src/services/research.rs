use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use reqwest::Client;
use serde_json::Value;

use crate::{config::Settings, services::images::USER_AGENT};

pub const MAX_QUERY_LEN: usize = 120;

const NATURE_KEYWORDS: &[&str] = &[
    "trilha", "trilhas", "serra", "montanha", "altitude", "trekking", "escalada",
    "chapada", "ecoturismo", "floresta", "amazonia", "amazônia", "pantanal", "selva",
    "mergulho", "litoral", "ilha", "costa", "cachoeira", "gruta", "parque", "cerrado",
    "machu", "picchu", "andes", "patagonia", "patagônia", "canyon", "cânion", "jalapao",
    "jalapão", "bonito", "noronha", "maranhenses",
];

static WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[\p{L}\p{N}]+\b").expect("valid word regex"));

#[derive(Debug, Clone)]
pub struct ResearchEndpoints {
    pub wiki_pt_base: String,
    pub wiki_en_base: String,
    pub wikidata_base: String,
    pub nominatim_base: String,
    pub pubmed_base: String,
    pub news_api_base: String,
}

impl Default for ResearchEndpoints {
    fn default() -> Self {
        Self {
            wiki_pt_base: "https://pt.wikipedia.org".to_string(),
            wiki_en_base: "https://en.wikipedia.org".to_string(),
            wikidata_base: "https://www.wikidata.org".to_string(),
            nominatim_base: "https://nominatim.openstreetmap.org".to_string(),
            pubmed_base: "https://eutils.ncbi.nlm.nih.gov".to_string(),
            news_api_base: "https://newsapi.org".to_string(),
        }
    }
}

pub fn is_ecotourism_topic(topic: &str, tags: &[String]) -> bool {
    let text = format!("{topic} {}", tags.join(" ")).to_lowercase();
    WORD_RE
        .find_iter(&text)
        .any(|m| NATURE_KEYWORDS.contains(&m.as_str()))
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

async fn get_json(client: &Client, url: &str, timeout: Duration) -> Option<Value> {
    let resp = client
        .get(url)
        .timeout(timeout)
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<Value>().await.ok()
}

pub async fn research_wikipedia(
    client: &Client,
    base: &str,
    lang: &str,
    topic: &str,
    timeout: Duration,
) -> Vec<(String, String)> {
    let clean = topic.trim();
    if clean.is_empty() {
        return Vec::new();
    }
    let truncated = truncate_chars(clean, MAX_QUERY_LEN);
    let safe_q = urlencoding::encode(&truncated);
    let search_url = format!(
        "{base}/w/api.php?action=opensearch&search={safe_q}&limit=2&namespace=0&format=json"
    );
    let Some(data) = get_json(client, &search_url, timeout).await else {
        return Vec::new();
    };
    let Some(title) = data
        .as_array()
        .and_then(|arr| arr.get(1))
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Vec::new();
    };

    let summary_url = format!(
        "{base}/api/rest_v1/page/summary/{}",
        urlencoding::encode(&title.replace(' ', "_"))
    );
    let Some(summary) = get_json(client, &summary_url, timeout).await else {
        return Vec::new();
    };
    let extract = summary
        .get("extract")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if extract.is_empty() {
        return Vec::new();
    }
    let page_url = summary
        .get("content_urls")
        .and_then(|v| v.get("desktop"))
        .and_then(|v| v.get("page"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let snippet = truncate_chars(extract, 280).trim_end().to_string();
    let label = format!("Wikipedia {}", lang.to_uppercase());
    if !page_url.is_empty() {
        vec![(format!("- [{label}] {title}: {snippet} (Fonte: {page_url})"), page_url)]
    } else {
        vec![(format!("- [{label}] {title}: {snippet}"), String::new())]
    }
}

pub async fn research_wikidata(
    client: &Client,
    base: &str,
    topic: &str,
    lang: &str,
    timeout: Duration,
) -> (String, String) {
    let clean = topic.trim();
    if clean.is_empty() {
        return (String::new(), String::new());
    }
    let truncated = truncate_chars(clean, MAX_QUERY_LEN);
    let q = urlencoding::encode(&truncated);
    let url = format!(
        "{base}/w/api.php?action=wbsearchentities&search={q}&language={lang}&format=json&limit=1"
    );
    let Some(data) = get_json(client, &url, timeout).await else {
        return (String::new(), String::new());
    };
    let Some(item) = data
        .get("search")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
    else {
        return (String::new(), String::new());
    };
    let qid = item.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
    let label = item
        .get("label")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let desc = item
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if qid.is_empty() || label.is_empty() {
        return (String::new(), String::new());
    }
    let wd_url = format!("https://www.wikidata.org/wiki/{qid}");
    let text = if desc.is_empty() {
        label.to_string()
    } else {
        format!("{label} — {desc}")
    };
    (format!("- [Wikidata {qid}] {text}"), wd_url)
}

pub async fn research_nominatim(
    client: &Client,
    base: &str,
    topic: &str,
    timeout: Duration,
) -> (String, String, String) {
    let clean = topic.trim();
    if clean.is_empty() {
        return (String::new(), String::new(), String::new());
    }
    let truncated = truncate_chars(clean, MAX_QUERY_LEN);
    let q = urlencoding::encode(&truncated);
    let url = format!("{base}/search?format=json&limit=1&q={q}");
    let Some(data) = get_json(client, &url, timeout).await else {
        return (String::new(), String::new(), String::new());
    };
    let Some(hit) = data.as_array().and_then(|a| a.first()) else {
        return (String::new(), String::new(), String::new());
    };
    let lat = hit.get("lat").and_then(|v| v.as_str()).unwrap_or("").trim();
    let lon = hit.get("lon").and_then(|v| v.as_str()).unwrap_or("").trim();
    if lat.is_empty() || lon.is_empty() {
        return (String::new(), String::new(), String::new());
    }
    let (Ok(lat_f), Ok(lon_f)) = (lat.parse::<f64>(), lon.parse::<f64>()) else {
        return (String::new(), String::new(), String::new());
    };
    let name_raw = hit
        .get("display_name")
        .and_then(|v| v.as_str())
        .unwrap_or(clean)
        .trim();
    let name = truncate_chars(name_raw, 120);
    let coords = format!("{lat_f:.4},{lon_f:.4}");
    let osm_url = format!("https://www.openstreetmap.org/?mlat={lat}&mlon={lon}#map=11/{lat}/{lon}");
    (
        format!("- [OpenStreetMap] {name} (coords: {coords})"),
        osm_url,
        coords,
    )
}

pub fn pubmed_context_terms(topic: &str, tags: &[String]) -> &'static str {
    let text = format!("{topic} {}", tags.join(" ")).to_lowercase();
    let words: HashSet<&str> = WORD_RE.find_iter(&text).map(|m| m.as_str()).collect();
    if [
        "trilha", "serra", "montanha", "altitude", "trekking", "escalada", "chapada", "machu",
        "picchu", "andes",
    ]
    .iter()
    .any(|w| words.contains(w))
    {
        "altitude sickness OR hypothermia OR prevention"
    } else if ["praia", "litoral", "mar", "mergulho", "ilha", "costa", "noronha"]
        .iter()
        .any(|w| words.contains(w))
    {
        "marine stings OR sun protection OR decompression sickness"
    } else if ["floresta", "amazonia", "amazônia", "pantanal", "ecoturismo", "selva", "rio"]
        .iter()
        .any(|w| words.contains(w))
    {
        "malaria prevention OR yellow fever OR insect repellent"
    } else {
        "wilderness travel health OR prevention"
    }
}

pub async fn research_pubmed(
    client: &Client,
    base: &str,
    topic: &str,
    tags: &[String],
    limit: usize,
    timeout: Duration,
) -> Vec<String> {
    let clean = topic.trim();
    if clean.is_empty() || !is_ecotourism_topic(clean, tags) {
        return Vec::new();
    }
    let context_terms = pubmed_context_terms(clean, tags);
    let query = truncate_chars(
        &format!("{clean} (travel medicine OR {context_terms})"),
        MAX_QUERY_LEN,
    );
    let search_url = format!(
        "{base}/entrez/eutils/esearch.fcgi?db=pubmed&term={}&retmode=json&retmax={limit}&tool=blog-turismo",
        urlencoding::encode(&query)
    );
    let Some(search_data) = get_json(client, &search_url, timeout).await else {
        return Vec::new();
    };
    let ids: Vec<String> = search_data
        .get("esearchresult")
        .and_then(|v| v.get("idlist"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        return Vec::new();
    }

    let summary_url = format!(
        "{base}/entrez/eutils/esummary.fcgi?db=pubmed&id={}&retmode=json&tool=blog-turismo",
        ids.join(",")
    );
    let Some(summary_data) = get_json(client, &summary_url, timeout).await else {
        return Vec::new();
    };
    let Some(result_dict) = summary_data.get("result").and_then(|v| v.as_object()) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for pmid in ids {
        if let Some(title) = result_dict
            .get(&pmid)
            .and_then(|v| v.get("title"))
            .and_then(|v| v.as_str())
        {
            let clean_title = title.trim().trim_end_matches('.');
            if !clean_title.is_empty() {
                out.push(format!("- [Evidência PubMed] {clean_title}"));
            }
        }
    }
    out
}

async fn research_news(
    client: &Client,
    base: &str,
    api_key: &str,
    topic: &str,
    limit: usize,
    timeout: Duration,
) -> (Vec<String>, Vec<String>) {
    if api_key.trim().is_empty() {
        return (Vec::new(), Vec::new());
    }
    let safe = truncate_chars(&topic.replace('"', ""), MAX_QUERY_LEN)
        .trim()
        .to_string();
    if safe.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let q = format!("\"{safe}\" AND (guia OR viagem OR turismo OR dicas)");
    let url = format!(
        "{base}/v2/everything?q={}&language=pt&pageSize={limit}&sortBy=relevancy&apiKey={}",
        urlencoding::encode(&q),
        urlencoding::encode(api_key)
    );
    let Some(payload) = get_json(client, &url, timeout).await else {
        return (Vec::new(), Vec::new());
    };
    let mut lines = Vec::new();
    let mut urls = Vec::new();
    if let Some(articles) = payload.get("articles").and_then(|v| v.as_array()) {
        for art in articles {
            let title = art
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let desc = art
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let art_url = art
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let line = if desc.is_empty() {
                title.to_string()
            } else {
                format!("{title}. {desc}")
            };
            if !line.trim().is_empty() {
                lines.push(format!("- {line}"));
            }
            if !art_url.is_empty() {
                urls.push(art_url.to_string());
            }
        }
    }
    (lines, urls)
}

/// Runs all grounding sources concurrently via `tokio::join!` (Wikipedia PT/EN, Wikidata,
/// OpenStreetMap Nominatim, biome-contextualized PubMed, and optional NewsAPI).
pub async fn research_with_sources(
    client: &Client,
    settings: &Settings,
    endpoints: &ResearchEndpoints,
    topic: &str,
    tags: &[String],
    limit: usize,
) -> (String, Vec<String>) {
    let short_t = Duration::from_secs(4);
    let geo_t = Duration::from_secs(3);
    let news_t = Duration::from_secs(10);

    let (wiki_pt, wd, osm, pubmed, news) = tokio::join!(
        research_wikipedia(client, &endpoints.wiki_pt_base, "pt", topic, short_t),
        research_wikidata(client, &endpoints.wikidata_base, topic, "pt", geo_t),
        research_nominatim(client, &endpoints.nominatim_base, topic, geo_t),
        research_pubmed(client, &endpoints.pubmed_base, topic, tags, 2, short_t),
        research_news(
            client,
            &endpoints.news_api_base,
            &settings.news_api_key,
            topic,
            limit,
            news_t
        ),
    );

    let wiki_lines = if wiki_pt.is_empty() {
        research_wikipedia(client, &endpoints.wiki_en_base, "en", topic, short_t).await
    } else {
        wiki_pt
    };

    let mut snippets = Vec::new();
    let mut source_urls = Vec::new();
    let mut seen_snips = HashSet::new();
    let mut seen_urls = HashSet::new();

    let mut add_line = |line: String| {
        if line.is_empty() {
            return;
        }
        let key: String = line.to_lowercase().chars().take(80).collect();
        if seen_snips.insert(key) {
            snippets.push(line);
        }
    };
    let mut add_url = |url: String| {
        if url.starts_with("https://") && seen_urls.insert(url.clone()) {
            source_urls.push(url);
        }
    };

    for (line, url) in wiki_lines {
        add_line(line);
        add_url(url);
    }
    if !wd.0.is_empty() {
        add_line(wd.0);
        add_url(wd.1);
    }
    if !osm.0.is_empty() {
        add_line(osm.0);
        add_url(osm.1);
    }
    for line in pubmed {
        add_line(line);
    }
    for line in news.0 {
        add_line(line);
    }
    for url in news.1 {
        add_url(url);
    }

    snippets.truncate(limit);
    source_urls.truncate(6);
    (snippets.join("\n"), source_urls)
}
