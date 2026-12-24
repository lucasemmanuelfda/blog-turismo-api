use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use crate::{
    crud,
    db::DbPool,
    models::PostLightRow,
    schemas::parse_json_string_vec_or_csv,
    services::slug::ascii_fold,
};

static TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b[a-z]{3,}\b").expect("valid token regex"));

const CANNIBALIZATION_STOPWORDS: &[&str] = &[
    "para", "como", "onde", "qual", "fazer", "melhor", "melhores", "dias", "roteiro",
    "dicas", "viagem", "guia", "tudo", "sobre", "visitar", "completo", "quando",
    "que", "com", "por", "uma", "dos", "das", "nos", "nas",
];

/// Very light Portuguese plural normalization (`praias` -> `praia`, `trilhas` -> `trilha`).
fn light_stem_pt(word: &str) -> String {
    if word.len() > 4 && word.ends_with("oes") {
        return format!("{}ao", &word[..word.len() - 3]);
    }
    if word.len() > 4 && word.ends_with("eis") {
        return format!("{}el", &word[..word.len() - 3]);
    }
    if word.len() > 4 && word.ends_with('s') && !word.ends_with("ss") {
        return word[..word.len() - 1].to_string();
    }
    word.to_string()
}

pub fn normalize_tokens(text: &str) -> HashSet<String> {
    if text.trim().is_empty() {
        return HashSet::new();
    }
    let folded = ascii_fold(text).to_ascii_lowercase();
    TOKEN_RE
        .find_iter(&folded)
        .map(|m| m.as_str())
        .filter(|w| !CANNIBALIZATION_STOPWORDS.contains(w))
        .map(light_stem_pt)
        .collect()
}

/// Hybrid cannibalization detector combining:
/// 1. Exact stemmed lexical overlap (>= threshold and >= 2 shared tokens), and
/// 2. IDF-weighted similarity so rare destination entity names carry much higher weight
///    than generic tourism terms (`trilha`, `mergulho`, `praia`), reducing false positives
///    across pillar-cluster sibling destinations while catching paraphrased duplicates.
pub fn find_cannibalizing_in_rows<'a>(
    posts: &'a [PostLightRow],
    topic: &str,
    threshold: f64,
) -> Option<&'a PostLightRow> {
    let topic_tokens = normalize_tokens(topic);
    if topic_tokens.len() < 2 {
        return None;
    }

    let eligible: Vec<(&PostLightRow, HashSet<String>)> = posts
        .iter()
        .filter(|p| matches!(p.status.as_str(), "published" | "scheduled" | "draft"))
        .map(|p| {
            let mut toks = normalize_tokens(&p.title);
            toks.extend(normalize_tokens(&p.slug.replace('-', " ")));
            for kw in parse_json_string_vec_or_csv(&p.keywords) {
                toks.extend(normalize_tokens(&kw));
            }
            (p, toks)
        })
        .filter(|(_, toks)| toks.len() >= 2)
        .collect();

    if eligible.is_empty() {
        return None;
    }

    let n = eligible.len() as f64 + 1.0;
    let mut df: HashMap<&str, usize> = HashMap::new();
    for (_, toks) in &eligible {
        for t in toks {
            *df.entry(t.as_str()).or_insert(0) += 1;
        }
    }
    let idf = |t: &str| -> f64 {
        let count = df.get(t).copied().unwrap_or(0) as f64;
        ((n + 1.0) / (count + 1.0)).ln() + 1.0
    };
    let topic_weight: f64 = topic_tokens.iter().map(|t| idf(t)).sum();

    for (post, post_tokens) in &eligible {
        let common: Vec<&String> = topic_tokens.intersection(post_tokens).collect();
        if common.len() < 2 {
            continue;
        }
        let lexical_overlap = common.len() as f64 / topic_tokens.len() as f64;
        let idf_overlap = if topic_weight > 0.0 {
            common.iter().map(|t| idf(t)).sum::<f64>() / topic_weight
        } else {
            0.0
        };
        if lexical_overlap >= threshold || (idf_overlap >= (threshold + 0.12) && common.len() >= 2) {
            return Some(post);
        }
    }
    None
}

pub async fn find_cannibalizing_post(
    pool: &DbPool,
    topic: &str,
    threshold: f64,
) -> Result<Option<PostLightRow>, sqlx::Error> {
    let posts = crud::fetch_post_light_all(pool).await?;
    Ok(find_cannibalizing_in_rows(&posts, topic, threshold).cloned())
}
