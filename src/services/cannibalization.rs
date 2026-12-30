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
    // Boilerplate de titulo ("guia pratico/definitivo/essencial"): nao e angulo.
    "pratico", "pratica", "definitivo", "essencial",
];

/// Generic tourism vocabulary. Sharing only these words (e.g. `praia` +
/// `trilha`) never proves two topics are the same destination+angle; the
/// containment rule below requires at least one shared non-generic token
/// (usually the destination itself, e.g. `nordeste`).
const GENERIC_TOKENS: &[&str] = &[
    "praia", "trilha", "cachoeira", "museu", "bairro", "centro", "historico",
    "gastronomia", "compra", "natureza", "cultura", "passeio", "atracao",
    "destino", "cidade", "parque", "lagoa", "ilha", "montanha", "serra",
    "vale", "rio", "mar", "litoral", "costa", "inverno", "verao", "rota",
    "caminho", "custo", "preco", "taxa", "ingresso", "transporte",
    "hospedagem", "hotel", "restaurante", "comida", "vinicola", "mergulho",
    "aventura", "ecoturismo", "turismo", "brasil", "brasileiro", "ano",
    "vez", "primeira", "novo", "nova", "grande", "pequeno",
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

/// One existing item a candidate topic/title is compared against: a post
/// (core = title+slug, all = core+keywords) or a queued/selected topic
/// (core = all = topic tokens).
struct Existing<'a> {
    label: &'a str,
    core: HashSet<String>,
    all: HashSet<String>,
}

/// Hybrid duplicate detector combining:
/// 1. Stemmed lexical overlap of the candidate (>= threshold, >= 2 shared),
/// 2. IDF-weighted similarity so rare destination names weigh more than
///    generic tourism terms, and
/// 3. Containment: the candidate covers >= threshold of the existing item's
///    core (title+slug) tokens with >= 2 shared and at least one
///    non-generic shared token. This catches paraphrases whose extra angle
///    words diluted rules 1-2, e.g. "As melhores praias do Nordeste para
///    visitar o ano todo" vs "Praias do Nordeste: guia pratico e completo"
///    (shared core `praia`+`nordeste` = 2/3), while a distinct angle on the
///    same destination ("Onde comer em Lisboa") shares only the destination
///    and passes.
fn find_duplicate_label<'a>(
    existing: &[Existing<'a>],
    topic: &str,
    threshold: f64,
) -> Option<&'a str> {
    let topic_tokens = normalize_tokens(topic);
    if topic_tokens.len() < 2 {
        return None;
    }
    let eligible: Vec<&Existing<'a>> =
        existing.iter().filter(|e| e.all.len() >= 2).collect();
    if eligible.is_empty() {
        return None;
    }

    let n = eligible.len() as f64 + 1.0;
    let mut df: HashMap<&str, usize> = HashMap::new();
    for e in &eligible {
        for t in &e.all {
            *df.entry(t.as_str()).or_insert(0) += 1;
        }
    }
    let idf = |t: &str| -> f64 {
        let count = df.get(t).copied().unwrap_or(0) as f64;
        ((n + 1.0) / (count + 1.0)).ln() + 1.0
    };
    let topic_weight: f64 = topic_tokens.iter().map(|t| idf(t)).sum();

    for e in &eligible {
        let common: Vec<&String> = topic_tokens.intersection(&e.all).collect();
        if common.len() >= 2 {
            let lexical_overlap = common.len() as f64 / topic_tokens.len() as f64;
            let idf_overlap = if topic_weight > 0.0 {
                common.iter().map(|t| idf(t)).sum::<f64>() / topic_weight
            } else {
                0.0
            };
            if lexical_overlap >= threshold || idf_overlap >= threshold + 0.12 {
                return Some(e.label);
            }
        }
        if e.core.len() >= 2 {
            let common_core: Vec<&String> = topic_tokens.intersection(&e.core).collect();
            let has_destination_token = common_core
                .iter()
                .any(|t| !GENERIC_TOKENS.contains(&t.as_str()));
            if common_core.len() >= 2
                && has_destination_token
                && common_core.len() as f64 / e.core.len() as f64 >= threshold
            {
                return Some(e.label);
            }
        }
    }
    None
}

fn post_existing(posts: &[PostLightRow]) -> Vec<Existing<'_>> {
    posts
        .iter()
        .filter(|p| matches!(p.status.as_str(), "published" | "scheduled" | "draft"))
        .map(|p| {
            let mut core = normalize_tokens(&p.title);
            core.extend(normalize_tokens(&p.slug.replace('-', " ")));
            let mut all = core.clone();
            for kw in parse_json_string_vec_or_csv(&p.keywords) {
                all.extend(normalize_tokens(&kw));
            }
            Existing {
                label: &p.title,
                core,
                all,
            }
        })
        .collect()
}

pub fn find_cannibalizing_in_rows<'a>(
    posts: &'a [PostLightRow],
    topic: &str,
    threshold: f64,
) -> Option<&'a PostLightRow> {
    let label = find_duplicate_label(&post_existing(posts), topic, threshold)?;
    posts.iter().find(|p| p.title == label)
}

/// Duplicate check against plain topic strings (queued topics, or topics
/// already selected in the same batch). Returns the matching topic.
pub fn find_cannibalizing_in_topics<'a>(
    topics: &'a [String],
    topic: &str,
    threshold: f64,
) -> Option<&'a str> {
    let existing: Vec<Existing<'a>> = topics
        .iter()
        .map(|t| {
            let toks = normalize_tokens(t);
            Existing {
                label: t.as_str(),
                core: toks.clone(),
                all: toks,
            }
        })
        .collect();
    find_duplicate_label(&existing, topic, threshold)
}

pub async fn find_cannibalizing_post(
    pool: &DbPool,
    topic: &str,
    threshold: f64,
) -> Result<Option<PostLightRow>, sqlx::Error> {
    let posts = crud::fetch_post_light_all(pool).await?;
    Ok(find_cannibalizing_in_rows(&posts, topic, threshold).cloned())
}

/// Full generation guard: is `topic` (or a generated title) a near-duplicate
/// of an existing published/scheduled/draft post or of a topic still waiting
/// in the queue? Returns a human-readable reason naming the existing item.
///
/// When the candidate itself came from the queue (`queue_id` is `Some`), the
/// queue-vs-queue comparison is skipped: generating this one is correct and
/// any near-duplicate still pending will be skipped when picked, because by
/// then this post exists. Comparing a non-queue candidate against the queue
/// prevents the daily/manual routes from stealing a queued destination.
pub async fn find_duplicate_topic(
    pool: &DbPool,
    topic: &str,
    queue_id: Option<i32>,
) -> Result<Option<String>, sqlx::Error> {
    if let Some(post) = find_cannibalizing_post(pool, topic, 0.60).await? {
        return Ok(Some(format!("post existente '{}'", post.title)));
    }
    if queue_id.is_none() {
        let queued: Vec<(i32, String, String)> = match pool {
            DbPool::Sqlite(p) => {
                sqlx::query_as(
                    "SELECT id, topic, destination FROM topic_queue \
                     WHERE status IN ('pending', 'processing') ORDER BY id ASC",
                )
                .fetch_all(p)
                .await?
            }
            DbPool::Postgres(p) => {
                sqlx::query_as(
                    "SELECT id, topic, destination FROM topic_queue \
                     WHERE status IN ('pending', 'processing') ORDER BY id ASC",
                )
                .persistent(false)
                .fetch_all(p)
                .await?
            }
        };
        // Destination goes into the compared text so a candidate naming only
        // the destination+angle still matches the queued topic.
        let labels: Vec<String> = queued
            .iter()
            .map(|(_, topic, destination)| format!("{destination}: {topic}"))
            .collect();
        if let Some(hit) = find_cannibalizing_in_topics(&labels, topic, 0.60) {
            let idx = labels.iter().position(|l| l == hit).unwrap_or(0);
            return Ok(Some(format!("tema ja na fila '{}'", queued[idx].1)));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(id: i32, title: &str, slug: &str, status: &str) -> PostLightRow {
        PostLightRow {
            id,
            title: title.to_string(),
            slug: slug.to_string(),
            keywords: "[]".to_string(),
            tags: "[]".to_string(),
            structured_meta: "{}".to_string(),
            category_id: None,
            status: status.to_string(),
            related_post_id: None,
        }
    }

    #[test]
    fn nordeste_pair_blocks_in_both_directions() {
        // Real pair published 30/12/2026 after the redundant-post cleanup.
        let guia = post(
            219,
            "Praias do Nordeste: guia prático e completo",
            "praias-do-nordeste-guia-pratico-e-completo",
            "published",
        );
        let ano_todo = post(
            220,
            "As melhores praias do Nordeste para visitar o ano todo",
            "as-melhores-praias-do-nordeste-para-visitar-o-ano-todo",
            "scheduled",
        );
        assert!(find_cannibalizing_in_rows(
            std::slice::from_ref(&guia),
            &ano_todo.title,
            0.60
        )
        .is_some());
        assert!(find_cannibalizing_in_rows(
            std::slice::from_ref(&ano_todo),
            &guia.title,
            0.60
        )
        .is_some());
    }

    #[test]
    fn distinct_angle_same_destination_passes() {
        let posts = vec![
            post(1, "Lisboa em 4 dias: bairros e mirantes", "lisboa-em-4-dias", "published"),
            post(
                2,
                "Chapada dos Veadeiros: trilhas e cachoeiras",
                "chapada-dos-veadeiros-trilhas-e-cachoeiras",
                "published",
            ),
        ];
        assert!(find_cannibalizing_in_rows(
            &posts,
            "Onde comer em Lisboa: restaurantes e mercados",
            0.60
        )
        .is_none());
        assert!(find_cannibalizing_in_rows(
            &posts,
            "Chapada dos Veadeiros na época de chuvas: vale a pena?",
            0.60
        )
        .is_none());
    }

    #[test]
    fn generic_words_alone_do_not_block() {
        let posts = vec![post(
            1,
            "Praias do Nordeste: guia prático e completo",
            "praias-do-nordeste-guia-pratico-e-completo",
            "published",
        )];
        // Shares only generic `praia` (+ boilerplate) with the existing post.
        assert!(find_cannibalizing_in_rows(
            &posts,
            "Guia prático de Fernando de Noronha: praias e taxas",
            0.60
        )
        .is_none());
    }

    #[test]
    fn queued_topics_block_paraphrase() {
        let queue = vec![
            "Mendoza na Argentina: vinícolas e Cordilheira".to_string(),
            "Seul na Coreia do Sul: palácios, cultura e transporte".to_string(),
        ];
        assert!(find_cannibalizing_in_topics(
            &queue,
            "Vinícolas de Mendoza: roteiro completo",
            0.60
        )
        .is_some());
        assert!(find_cannibalizing_in_topics(
            &queue,
            "Onde comer em Lisboa: restaurantes e mercados",
            0.60
        )
        .is_none());
    }
}
