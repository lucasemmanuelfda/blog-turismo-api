use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::Duration;

use chrono::{Datelike, NaiveDate, Utc};
use quick_xml::{events::Event, Reader};
use reqwest::Client;
use serde_json::Value;

use crate::{config::Settings, crud, db::DbPool, services::images::USER_AGENT};

pub const TRENDS_SETTING_KEY: &str = "trends_cache_data";

pub const SEED_TOPICS: &[&str] = &[
    "praias do nordeste",
    "serra fluminense",
    "caminhos rurais do sul",
    "vilas históricas de minas",
    "ecoturismo na amazônia",
    "vinícolas da serra gaúcha",
    "roteiro em bonito",
    "trilhas em chapada dos veadeiros",
    "cataratas do iguaçu",
    "fernando de noronha",
    "gramado e canela",
    "ilha do mel",
    "lençóis maranhenses",
    "ilha grande rio de janeiro",
    "morro de são paulo bahia",
    "petrópolis serra fluminense",
];

pub fn get_seasonal_topics(month: u32) -> Vec<&'static str> {
    match month {
        12 | 1 | 2 | 3 => vec![
            "melhores praias de alagoas",
            "roteiro maragogi e sao miguel dos milagres",
            "mergulho em arraial do cabo rj",
            "praias desertas em ubatuba",
            "roteiro em ilhabela sp",
            "florianopolis no verao praias e trilhas",
            "porto de galinhas e carneiros pe",
        ],
        4..=6 => vec![
            "cidades historicas de minas gerais tiradentes e ouro preto",
            "vale dos vinhedos serra gaucha no outono",
            "roteiro em bonito ms flutuacao e grutas",
            "chapada diamantina bahia trilhas e cachoeiras",
            "paraty e trindade rj centro historico e praias",
            "petropolis serra fluminense gastronomia e historia",
        ],
        7 | 8 => vec![
            "gramado e canela no inverno dicas e passeios",
            "campos do jordao sp roteiro de inverno",
            "monte verde mg gastronomia e montanha",
            "urubici e sao joaquim sc serra catarinense",
            "visconde de maua rj e mg gastronomia e cachoeiras",
            "serra negra e circuito das aguas paulista",
        ],
        _ => vec![
            "chapada dos veadeiros goias cachoeiras e trilhas",
            "foz do iguacu pr cataratas e compras",
            "jalapao tocantins fervedouros e dunas",
            "ecoturismo em manaus e floresta amazonica",
            "lencois maranhenses melhores lagoas",
            "serra da canastra mg nascente do sao francisco",
        ],
    }
}

pub fn dedupe(items: &[String], max_keys: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in items {
        let key = item
            .to_lowercase()
            .replace('-', " ")
            .split_whitespace()
            .take(max_keys)
            .collect::<Vec<_>>()
            .join(" ");
        if !key.is_empty() && seen.insert(key) {
            out.push(item.trim().to_string());
        }
    }
    out
}

pub fn purge_old_entries(data: &mut BTreeMap<String, Vec<String>>, today: NaiveDate) {
    let cutoff = today - chrono::Duration::days(7);
    data.retain(|k, _| match NaiveDate::parse_from_str(k, "%Y-%m-%d") {
        Ok(d) => d >= cutoff,
        Err(_) => true,
    });
}

/// Parses `<item><title>...</title></item>` entries from Google Trends public RSS XML.
pub fn parse_trends_rss(xml: &str) -> Vec<String> {
    let mut reader = Reader::from_str(xml);
    // No trim_text: entities arrive as separate GeneralRef events, so
    // trimming each chunk would eat the spaces around e.g. `&amp;`.
    // Accumulate the whole title and trim once at `</title>`.
    let mut buf = Vec::new();
    let mut in_item = false;
    let mut in_title = false;
    let mut current = String::new();
    let mut titles = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.name().as_ref() {
                b"item" => in_item = true,
                b"title" if in_item => {
                    in_title = true;
                    current.clear();
                }
                _ => {}
            },
            Ok(Event::End(ref e)) => match e.name().as_ref() {
                b"item" => {
                    in_item = false;
                    in_title = false;
                }
                b"title" if in_item && in_title => {
                    in_title = false;
                    let s = current.trim().to_string();
                    if !s.is_empty() {
                        titles.push(s);
                    }
                }
                _ => {}
            },
            Ok(Event::Text(e)) if in_item && in_title => {
                if let Ok(t) = e.xml10_content() {
                    if let Ok(t) = quick_xml::escape::unescape(&t) {
                        current.push_str(&t);
                    }
                }
            }
            Ok(Event::CData(e)) if in_item && in_title => {
                if let Ok(t) = std::str::from_utf8(e.as_ref()) {
                    current.push_str(t);
                }
            }
            Ok(Event::GeneralRef(e)) if in_item && in_title => {
                crate::services::push_general_ref(&mut current, &e);
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    titles
}

/// Resilient replacement for archived Python `pytrends`:
/// combines Google Trends public RSS feed + Google Suggest travel autocomplete.
async fn fetch_google_trends_and_suggest(client: &Client, country: &str, n: usize) -> Vec<String> {
    let mut collected = Vec::new();

    // 1. Travel autocomplete rising suggestions (clean tourism intent)
    for seed in ["viagem turismo ", "roteiro de viagem ", "melhores destinos "] {
        let url = format!(
            "https://suggestqueries.google.com/complete/search?client=firefox&hl=pt-BR&gl={}&q={}",
            urlencoding::encode(country),
            urlencoding::encode(seed)
        );
        if let Ok(resp) = client
            .get(&url)
            .timeout(Duration::from_secs(6))
            .header("User-Agent", USER_AGENT)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(json) = resp.json::<Value>().await {
                    if let Some(arr) = json.as_array().and_then(|a| a.get(1)).and_then(|v| v.as_array()) {
                        for item in arr {
                            if let Some(s) = item.as_str() {
                                let t = s.trim();
                                if !t.is_empty() {
                                    collected.push(t.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Public Google Trends RSS endpoint (if available / not rate-limited)
    let rss_url = format!(
        "https://trends.google.com/trending/rss?geo={}",
        urlencoding::encode(country)
    );
    if let Ok(resp) = client
        .get(&rss_url)
        .timeout(Duration::from_secs(8))
        .header("User-Agent", USER_AGENT)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(xml) = resp.text().await {
                collected.extend(parse_trends_rss(&xml));
            }
        }
    }

    dedupe(&collected, 4).into_iter().take(n).collect()
}

async fn fetch_news_candidates(client: &Client, api_key: &str, n: usize) -> Vec<String> {
    if api_key.trim().is_empty() {
        return Vec::new();
    }
    let url = format!(
        "https://newsapi.org/v2/everything?q={}&language=pt&pageSize=20&sortBy=publishedAt&apiKey={}",
        urlencoding::encode("turismo OR viagem"),
        urlencoding::encode(api_key)
    );
    let Ok(resp) = client
        .get(&url)
        .timeout(Duration::from_secs(12))
        .header("User-Agent", USER_AGENT)
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(payload) = resp.json::<Value>().await else {
        return Vec::new();
    };
    let mut titles = Vec::new();
    if let Some(articles) = payload.get("articles").and_then(|v| v.as_array()) {
        for a in articles {
            if let Some(t) = a.get("title").and_then(|v| v.as_str()) {
                titles.push(t.to_string());
            }
            if let Some(d) = a.get("description").and_then(|v| v.as_str()) {
                titles.push(d.to_string());
            }
        }
    }
    dedupe(&titles, 4).into_iter().take(n).collect()
}

pub async fn load_trends_cache(pool: &DbPool, fallback_path: &str) -> BTreeMap<String, Vec<String>> {
    if let Ok(Some(raw)) = crud::get_setting(pool, TRENDS_SETTING_KEY).await {
        if let Ok(parsed) = serde_json::from_str::<BTreeMap<String, Vec<String>>>(&raw) {
            return parsed;
        }
    }
    if !fallback_path.trim().is_empty() {
        if let Ok(raw) = tokio::fs::read_to_string(fallback_path).await {
            if let Ok(parsed) = serde_json::from_str::<BTreeMap<String, Vec<String>>>(&raw) {
                return parsed;
            }
        }
    }
    BTreeMap::new()
}

pub async fn save_trends_cache(
    pool: &DbPool,
    fallback_path: &str,
    data: &mut BTreeMap<String, Vec<String>>,
    today: NaiveDate,
) {
    purge_old_entries(data, today);
    let Ok(serialized) = serde_json::to_string(data) else {
        return;
    };
    let _ = crud::set_setting(pool, TRENDS_SETTING_KEY, &serialized).await;
    if !fallback_path.trim().is_empty() {
        let p = Path::new(fallback_path);
        if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let tmp = format!("{fallback_path}.tmp");
        if tokio::fs::write(&tmp, &serialized).await.is_ok() {
            let _ = tokio::fs::rename(&tmp, fallback_path).await;
        }
    }
}

pub async fn daily_candidates(client: &Client, pool: &DbPool, settings: &Settings) -> Vec<String> {
    let today = Utc::now().date_naive();
    let key = today.format("%Y-%m-%d").to_string();
    let mut cache = load_trends_cache(pool, &settings.topics_cache_file).await;
    if let Some(cached) = cache.get(&key) {
        if !cached.is_empty() {
            return cached.clone();
        }
    }

    let n = (settings.max_posts_per_day * 2).max(8);
    let mut fetched = fetch_google_trends_and_suggest(client, &settings.trends_country, n).await;
    if fetched.is_empty() {
        fetched = fetch_news_candidates(client, &settings.news_api_key, n).await;
    }

    let mut combined = fetched;
    combined.extend(
        get_seasonal_topics(today.month())
            .into_iter()
            .map(ToString::to_string),
    );
    combined.extend(SEED_TOPICS.iter().map(|s| (*s).to_string()));
    let deduped = dedupe(&combined, 4);

    cache.insert(key, deduped.clone());
    save_trends_cache(pool, &settings.topics_cache_file, &mut cache, today).await;
    deduped
}
