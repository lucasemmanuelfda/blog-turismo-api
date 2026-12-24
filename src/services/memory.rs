use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{crud, db::DbPool, timeutil::utcnow};

pub const MAX_FACTS_KEPT: usize = 20;
pub const MAX_FACTS_IN_PROMPT: usize = 5;
pub const MAX_TOPICS_KEPT: usize = 25;
pub const SETTING_KEY: &str = "blog_memory";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemoryTitle {
    pub title: String,
    pub slug: String,
    pub when: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemoryFact {
    pub label: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemoryTopicSlot {
    #[serde(default)]
    pub titles: Vec<MemoryTitle>,
    #[serde(default)]
    pub facts: Vec<MemoryFact>,
    #[serde(default)]
    pub category: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemoryData {
    #[serde(default)]
    pub topics: BTreeMap<String, MemoryTopicSlot>,
}

pub fn topic_key(topic: &str) -> String {
    topic
        .to_lowercase()
        .replace('-', " ")
        .split_whitespace()
        .take(3)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Retains only the `MAX_TOPICS_KEPT` most recently updated topics.
pub fn purge_old_topics(data: &mut MemoryData) {
    if data.topics.len() <= MAX_TOPICS_KEPT {
        return;
    }
    let mut keys: Vec<(String, String)> = data
        .topics
        .iter()
        .map(|(k, slot)| {
            let latest = slot
                .titles
                .last()
                .map(|t| t.when.clone())
                .unwrap_or_default();
            (k.clone(), latest)
        })
        .collect();
    keys.sort_by(|a, b| a.1.cmp(&b.1));
    let remove_count = data.topics.len() - MAX_TOPICS_KEPT;
    for (k, _) in keys.into_iter().take(remove_count) {
        data.topics.remove(&k);
    }
}

pub async fn load_memory(pool: &DbPool, fallback_path: &str) -> MemoryData {
    if let Ok(Some(raw)) = crud::get_setting(pool, SETTING_KEY).await {
        if let Ok(parsed) = serde_json::from_str::<MemoryData>(&raw) {
            return parsed;
        }
    }
    if !fallback_path.trim().is_empty() {
        if let Ok(raw) = tokio::fs::read_to_string(fallback_path).await {
            if let Ok(parsed) = serde_json::from_str::<MemoryData>(&raw) {
                return parsed;
            }
        }
    }
    MemoryData::default()
}

pub async fn save_memory(pool: &DbPool, fallback_path: &str, data: &mut MemoryData) {
    purge_old_topics(data);
    let Ok(serialized) = serde_json::to_string(data) else {
        return;
    };
    let _ = crud::set_setting(pool, SETTING_KEY, &serialized).await;

    // Best-effort local JSON mirror (atomic write via temp file).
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

pub async fn remember(
    pool: &DbPool,
    fallback_path: &str,
    topic: &str,
    facts: &serde_json::Map<String, Value>,
    title: &str,
    slug: &str,
    category: Option<&str>,
) {
    let mut data = load_memory(pool, fallback_path).await;
    let key = topic_key(topic);
    let slot = data.topics.entry(key).or_default();

    slot.titles.push(MemoryTitle {
        title: title.to_string(),
        slug: slug.to_string(),
        when: utcnow().format("%Y-%m-%dT%H:%M:%S").to_string(),
    });
    if slot.titles.len() > 20 {
        let drain = slot.titles.len() - 20;
        slot.titles.drain(0..drain);
    }

    let mut known: HashSet<String> = slot.facts.iter().map(|f| f.detail.clone()).collect();
    for (label, value) in facts {
        let detail = match value {
            Value::String(s) => s.trim().to_string(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        if !detail.is_empty() && known.insert(detail.clone()) {
            slot.facts.push(MemoryFact {
                label: label.clone(),
                detail,
            });
        }
    }
    if slot.facts.len() > MAX_FACTS_KEPT {
        let drain = slot.facts.len() - MAX_FACTS_KEPT;
        slot.facts.drain(0..drain);
    }
    if let Some(cat) = category {
        if slot.category.is_none() && !cat.is_empty() {
            slot.category = Some(cat.to_string());
        }
    }
    save_memory(pool, fallback_path, &mut data).await;
}

pub fn format_context_block(data: &MemoryData, topic: &str) -> String {
    let key = topic_key(topic);
    let mut lines: Vec<String> = Vec::new();
    for (k, slot) in &data.topics {
        let prefix = if k == &key { "" } else { "(tema) " };
        let title_start = slot.titles.len().saturating_sub(3);
        let titles: String = slot.titles[title_start..]
            .iter()
            .map(|t| format!("- {}\n", t.title))
            .collect();
        if !titles.is_empty() {
            lines.push(format!("{prefix}Já publicamos sobre '{k}':\n{titles}"));
        }
        let fact_start = slot.facts.len().saturating_sub(MAX_FACTS_IN_PROMPT);
        for fact in &slot.facts[fact_start..] {
            lines.push(format!("{prefix}{}: {}", fact.label, fact.detail));
        }
    }
    if lines.is_empty() {
        "Nenhum conteúdo prévio ainda.".to_string()
    } else {
        lines.into_iter().take(12).collect::<Vec<_>>().join("\n")
    }
}

pub async fn context_block(pool: &DbPool, fallback_path: &str, topic: &str) -> String {
    let data = load_memory(pool, fallback_path).await;
    format_context_block(&data, topic)
}

pub async fn queue_topics(pool: &DbPool, fallback_path: &str, daily_topics: &str) -> Vec<String> {
    let data = load_memory(pool, fallback_path).await;
    daily_topics
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty() && !data.topics.contains_key(&topic_key(t)))
        .map(ToString::to_string)
        .collect()
}
