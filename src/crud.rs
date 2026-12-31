use std::collections::{HashMap, HashSet};

use chrono::NaiveDateTime;
use regex::Regex;
use sqlx::{Postgres, QueryBuilder, Sqlite};
use std::sync::LazyLock;

use crate::{
    db::DbPool,
    models::{CategoryRow, PostJoinedRow, PostLightRow, PostRow},
    schemas::{
        parse_json_string_vec_or_csv, CategoryRead, PostCreate, PostRead, PostStatus, PostUpdate,
    },
    services::slug::{norm_tag, unique_slug},
    timeutil::utcnow,
};

static WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{N}]+").expect("valid word regex"));

const POST_SELECT_FULL: &str = r#"
    p.id, p.title, p.slug, p.summary, p.content, p.cover_image, p.image_prompt,
    p.status, p.scheduled_at, p.published_at, p.keywords, p.tags,
    p.kit_recommendations, p.travel_meta, p.structured_meta, p.meta_title,
    p.meta_description, p.is_ai_generated, p.created_at, p.updated_at,
    p.category_id, p.related_post_id,
    c.id AS cat_id, c.name AS cat_name, c.slug AS cat_slug,
    c.description AS cat_description, c.created_at AS cat_created_at,
    rp.id AS rel_id, rp.title AS rel_title, rp.slug AS rel_slug,
    rp.summary AS rel_summary, rp.cover_image AS rel_cover_image
"#;

const POST_SELECT_COMPACT: &str = r#"
    p.id, p.title, p.slug, p.summary, '' AS content, p.cover_image, p.image_prompt,
    p.status, p.scheduled_at, p.published_at, p.keywords, p.tags,
    p.kit_recommendations, p.travel_meta, p.structured_meta, p.meta_title,
    p.meta_description, p.is_ai_generated, p.created_at, p.updated_at,
    p.category_id, p.related_post_id,
    c.id AS cat_id, c.name AS cat_name, c.slug AS cat_slug,
    c.description AS cat_description, c.created_at AS cat_created_at,
    rp.id AS rel_id, rp.title AS rel_title, rp.slug AS rel_slug,
    rp.summary AS rel_summary, rp.cover_image AS rel_cover_image
"#;

// Sitemap: so slug/tags/datas/categoria. O compact ainda traz ~600KB p/ 200
// posts (kit, structured_meta, related...), pesado demais p/ o Worker montar
// o sitemap a frio (503 apos o bump de CACHE_VERSION v14 orfanar o KV antigo).
const POST_SELECT_MINIMAL: &str = r#"
    p.id, '' AS title, p.slug, '' AS summary, '' AS content,
    CAST(NULL AS TEXT) AS cover_image, CAST(NULL AS TEXT) AS image_prompt,
    p.status, p.scheduled_at, p.published_at, '' AS keywords, p.tags,
    '' AS kit_recommendations, '' AS travel_meta, '' AS structured_meta,
    '' AS meta_title, '' AS meta_description, p.is_ai_generated,
    p.created_at, p.updated_at, p.category_id,
    CAST(NULL AS INTEGER) AS related_post_id,
    c.id AS cat_id, c.name AS cat_name, c.slug AS cat_slug,
    CAST(NULL AS TEXT) AS cat_description,
    CAST(NULL AS TIMESTAMP) AS cat_created_at,
    CAST(NULL AS INTEGER) AS rel_id, CAST(NULL AS TEXT) AS rel_title,
    CAST(NULL AS TEXT) AS rel_slug, CAST(NULL AS TEXT) AS rel_summary,
    CAST(NULL AS TEXT) AS rel_cover_image
"#;

const POST_FROM_JOINS: &str = r#"
    FROM posts p
    LEFT JOIN categories c ON c.id = p.category_id
    LEFT JOIN posts rp ON rp.id = p.related_post_id AND rp.status = 'published'
"#;

// ---------- App Settings ----------

pub async fn get_setting(pool: &DbPool, key: &str) -> Result<Option<String>, sqlx::Error> {
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_scalar("SELECT value FROM app_settings WHERE key = ?")
                .bind(key)
                .fetch_optional(p)
                .await
        }
        DbPool::Postgres(p) => {
            sqlx::query_scalar("SELECT value FROM app_settings WHERE key = $1")
                .persistent(false)
                .bind(key)
                .fetch_optional(p)
                .await
        }
    }
}

pub async fn set_setting(pool: &DbPool, key: &str, value: &str) -> Result<(), sqlx::Error> {
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query(
                "INSERT INTO app_settings (key, value) VALUES (?, ?) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )
            .bind(key)
            .bind(value)
            .execute(p)
            .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query(
                "INSERT INTO app_settings (key, value) VALUES ($1, $2) \
                 ON CONFLICT(key) DO UPDATE SET value = EXCLUDED.value",
            )
            .persistent(false)
            .bind(key)
            .bind(value)
            .execute(p)
            .await?;
        }
    }
    Ok(())
}

// ---------- Categories ----------

pub async fn list_categories(pool: &DbPool) -> Result<Vec<CategoryRead>, sqlx::Error> {
    let rows: Vec<CategoryRow> = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(
                "SELECT id, name, slug, description, created_at FROM categories ORDER BY name ASC",
            )
            .fetch_all(p)
            .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(
                "SELECT id, name, slug, description, created_at FROM categories ORDER BY name ASC",
            )
            .persistent(false)
            .fetch_all(p)
            .await?
        }
    };
    Ok(rows.into_iter().map(CategoryRead::from).collect())
}

pub async fn get_category(pool: &DbPool, category_id: i32) -> Result<Option<CategoryRead>, sqlx::Error> {
    let row: Option<CategoryRow> = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(
                "SELECT id, name, slug, description, created_at FROM categories WHERE id = ?",
            )
            .bind(category_id)
            .fetch_optional(p)
            .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(
                "SELECT id, name, slug, description, created_at FROM categories WHERE id = $1",
            )
            .persistent(false)
            .bind(category_id)
            .fetch_optional(p)
            .await?
        }
    };
    Ok(row.map(CategoryRead::from))
}

pub async fn get_or_create_category(
    pool: &DbPool,
    name: &str,
    description: Option<&str>,
) -> Result<CategoryRead, sqlx::Error> {
    let existing: Option<CategoryRow> = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(
                "SELECT id, name, slug, description, created_at FROM categories WHERE name = ?",
            )
            .bind(name)
            .fetch_optional(p)
            .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(
                "SELECT id, name, slug, description, created_at FROM categories WHERE name = $1",
            )
            .persistent(false)
            .bind(name)
            .fetch_optional(p)
            .await?
        }
    };
    if let Some(cat) = existing {
        return Ok(CategoryRead::from(cat));
    }

    let slugs: Vec<String> = match pool {
        DbPool::Sqlite(p) => sqlx::query_scalar("SELECT slug FROM categories").fetch_all(p).await?,
        DbPool::Postgres(p) => sqlx::query_scalar("SELECT slug FROM categories").persistent(false).fetch_all(p).await?,
    };
    let slug = unique_slug(name, &slugs);
    let now = utcnow();

    let created: CategoryRow = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(
                "INSERT INTO categories (name, slug, description, created_at) \
                 VALUES (?, ?, ?, ?) RETURNING id, name, slug, description, created_at",
            )
            .bind(name)
            .bind(&slug)
            .bind(description)
            .bind(now)
            .fetch_one(p)
            .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(
                "INSERT INTO categories (name, slug, description, created_at) \
                 VALUES ($1, $2, $3, $4) RETURNING id, name, slug, description, created_at",
            )
            .persistent(false)
            .bind(name)
            .bind(&slug)
            .bind(description)
            .bind(now)
            .fetch_one(p)
            .await?
        }
    };
    Ok(CategoryRead::from(created))
}

// ---------- Helpers ----------

pub fn dedupe_tags(tags: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for t in tags {
        let clean = t.trim();
        if clean.is_empty() {
            continue;
        }
        let lower = clean.to_lowercase();
        if seen.insert(lower) {
            out.push(clean.to_string());
        }
    }
    out
}

fn post_state_from_raw(raw: &str) -> String {
    if raw.trim().is_empty() {
        return String::new();
    }
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get("state").and_then(|s| s.as_str()).map(ToString::to_string))
        .unwrap_or_default()
        .trim()
        .to_lowercase()
}

fn post_words(title: &str, keywords_raw: &str, tags_raw: &str, structured_raw: &str) -> HashSet<String> {
    let mut source = String::from(title);
    for kw in parse_json_string_vec_or_csv(keywords_raw) {
        source.push(' ');
        source.push_str(&kw);
    }
    for tg in parse_json_string_vec_or_csv(tags_raw) {
        source.push(' ');
        source.push_str(&tg);
    }
    let st = post_state_from_raw(structured_raw);
    if !st.is_empty() {
        source.push(' ');
        source.push_str(&st);
    }
    WORD_RE
        .find_iter(&source.to_lowercase())
        .map(|m| m.as_str().to_string())
        .filter(|w| w.chars().count() > 2)
        .collect()
}

/// Tag filtering runs in SQL (with LIMIT/OFFSET), never by loading every
/// post and filtering in memory. Stored tags are a JSON array
/// (`["mato grosso do sul","bonito"]`) or legacy CSV, and matching mirrors
/// `norm_tag`: case/accent-insensitive, `-`/`_`/space equivalent, and only
/// a whole tag element matches (tag "sul" does not match the tag
/// "mato grosso do sul").
fn escape_like(term: &str) -> String {
    let mut out = String::with_capacity(term.len());
    for ch in term.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Postgres LIKE pattern matching one whole tag element against
/// `canonical_tags_expr_pg` output (a comma-separated list).
fn tag_like_pattern(target_norm: &str) -> String {
    format!("%,{},%", escape_like(target_norm))
}

/// Postgres expression canonicalizing `p.tags` the same way `norm_tag`
/// does: lowercase (Unicode-aware), accents folded, `-`/`_` become spaces,
/// and JSON/CSV separators (`[`, `]`, `"`, `;`) become commas, with
/// separator spacing normalized. Fixed literals only — the searched tag
/// itself is always a bound parameter.
fn canonical_tags_expr_pg() -> &'static str {
    "replace(replace(replace(replace(\
     translate(lower(coalesce(p.tags, '')), \
     'áàâãäåéèêëíìîïóòôõöúùûüçñýÿ-_[]\";', \
     'aaaaaaeeeeiiiiooooouuuucnyy  ,,,,'), \
     ', ', ','), ' ,', ','), '  ', ' '), '  ', ' ')"
}

/// SQLite has no translate() and its parser overflows on deeply nested
/// replace() chains, so instead the searched tag becomes GLOB patterns
/// whose character classes cover case/accent variants of each letter.
/// The patterns anchor the tag between JSON/CSV separators (or the start/
/// end of the field), so only a whole tag element matches.
const TAG_GLOB_CLASSES: &[(char, &str)] = &[
    ('a', "aAáàâãäåÁÀÂÃÄÅ"),
    ('e', "eEéèêëÉÈÊË"),
    ('i', "iIíìîïÍÌÎÏ"),
    ('o', "oOóòôõöÓÒÔÕÖ"),
    ('u', "uUúùûüÚÙÛÜ"),
    ('c', "cCçÇ"),
    ('n', "nNñÑ"),
    ('y', "yYýÿÝ"),
];

fn tag_glob(target_norm: &str) -> String {
    let mut out = String::new();
    for ch in target_norm.chars() {
        if let Some((_, class)) = TAG_GLOB_CLASSES.iter().find(|(base, _)| *base == ch) {
            out.push('[');
            out.push_str(class);
            out.push(']');
        } else if ch == ' ' {
            out.push_str("[-_ ]");
        } else if ch.is_ascii_alphabetic() {
            out.push('[');
            out.push(ch);
            out.push(ch.to_ascii_uppercase());
            out.push(']');
        } else if matches!(ch, '*' | '?' | '[') {
            // GLOB metacharacters match literally inside a class.
            out.push('[');
            out.push(ch);
            out.push(']');
        } else {
            out.push(ch);
        }
    }
    out
}

fn sqlite_tag_glob_patterns(target_norm: &str) -> Vec<String> {
    let glob = tag_glob(target_norm);
    let sep = "[,;\"]";
    let mut patterns = Vec::new();
    for before in [sep.to_string(), format!("{sep} ")] {
        for after in [sep.to_string(), format!(" {sep}")] {
            patterns.push(format!("*{before}{glob}{after}*"));
        }
    }
    for after in [sep.to_string(), format!(" {sep}")] {
        patterns.push(format!("{glob}{after}*"));
    }
    for before in [sep.to_string(), format!("{sep} ")] {
        patterns.push(format!("*{before}{glob}"));
    }
    patterns.push(glob);
    patterns
}

async fn all_post_slugs(pool: &DbPool) -> Result<Vec<String>, sqlx::Error> {
    match pool {
        DbPool::Sqlite(p) => sqlx::query_scalar("SELECT slug FROM posts").fetch_all(p).await,
        DbPool::Postgres(p) => sqlx::query_scalar("SELECT slug FROM posts").persistent(false).fetch_all(p).await,
    }
}

async fn get_post_raw(pool: &DbPool, post_id: i32) -> Result<Option<PostRow>, sqlx::Error> {
    let sql = "SELECT id, title, slug, summary, content, cover_image, image_prompt, \
               status, scheduled_at, published_at, keywords, tags, kit_recommendations, \
               travel_meta, structured_meta, meta_title, meta_description, is_ai_generated, \
               created_at, updated_at, category_id, related_post_id FROM posts WHERE id = ";
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(&format!("{sql}?"))
                .bind(post_id)
                .fetch_optional(p)
                .await
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(&format!("{sql}$1"))
                .persistent(false)
                .bind(post_id)
                .fetch_optional(p)
                .await
        }
    }
}

pub async fn fetch_post_light_all(pool: &DbPool) -> Result<Vec<PostLightRow>, sqlx::Error> {
    let sql = "SELECT id, title, slug, keywords, tags, structured_meta, category_id, status, related_post_id \
               FROM posts ORDER BY id ASC";
    match pool {
        DbPool::Sqlite(p) => sqlx::query_as(sql).fetch_all(p).await,
        DbPool::Postgres(p) => sqlx::query_as(sql).persistent(false).fetch_all(p).await,
    }
}

async fn find_best_related_id(
    pool: &DbPool,
    self_id: i32,
    title: &str,
    keywords_raw: &str,
    tags_raw: &str,
    structured_raw: &str,
    category_id: Option<i32>,
) -> Result<Option<i32>, sqlx::Error> {
    let candidates: Vec<PostLightRow> = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(
                "SELECT id, title, slug, keywords, tags, structured_meta, category_id, status, related_post_id \
                 FROM posts WHERE id != ? AND status = 'published' ORDER BY id DESC LIMIT 50",
            )
            .bind(self_id)
            .fetch_all(p)
            .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(
                "SELECT id, title, slug, keywords, tags, structured_meta, category_id, status, related_post_id \
                 FROM posts WHERE id != $1 AND status = 'published' ORDER BY id DESC LIMIT 50",
            )
            .persistent(false)
            .bind(self_id)
            .fetch_all(p)
            .await?
        }
    };

    let p_words = post_words(title, keywords_raw, tags_raw, structured_raw);
    let p_state = post_state_from_raw(structured_raw);

    let mut best: Option<((i64, i32, i32, i32), i32)> = None;
    for c in candidates {
        let c_words = post_words(&c.title, &c.keywords, &c.tags, &c.structured_meta);
        let c_state = post_state_from_raw(&c.structured_meta);
        let score = (if category_id.is_some() && category_id == c.category_id {
            10i64
        } else {
            0
        }) + (if !p_state.is_empty() && p_state == c_state {
            8
        } else {
            0
        }) + (p_words.intersection(&c_words).count() as i64);

        if score <= 0 {
            continue;
        }
        let unpublished = if c.status == "published" { 0 } else { 1 };
        let mirror = if c.related_post_id == Some(self_id) {
            1
        } else {
            0
        };
        let key = (-score, unpublished, mirror, c.id);
        if best.is_none_or(|(bk, _)| key < bk) {
            best = Some((key, c.id));
        }
    }
    Ok(best.map(|(_, id)| id))
}

// ---------- Posts CRUD ----------

pub async fn create_post(pool: &DbPool, data: &PostCreate) -> Result<PostRead, sqlx::Error> {
    let slugs = all_post_slugs(pool).await?;
    let target_slug = unique_slug(&data.title, &slugs);

    // Clear any stale redirect pointing to the newly allocated slug to avoid redirect loops.
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query("DELETE FROM post_redirects WHERE old_slug = ?")
                .bind(&target_slug)
                .execute(p)
                .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query("DELETE FROM post_redirects WHERE old_slug = $1")
                .persistent(false)
                .bind(&target_slug)
                .execute(p)
                .await?;
        }
    }

    let keywords_json = serde_json::to_string(&data.keywords).unwrap_or_else(|_| "[]".to_string());
    let tags_json =
        serde_json::to_string(&dedupe_tags(&data.tags)).unwrap_or_else(|_| "[]".to_string());
    let kit_json =
        serde_json::to_string(&data.kit_recommendations).unwrap_or_else(|_| "[]".to_string());
    let travel_json = serde_json::to_string(&data.travel_meta).unwrap_or_else(|_| "{}".to_string());
    let structured_json =
        serde_json::to_string(&data.structured_meta).unwrap_or_else(|_| "{}".to_string());
    let meta_title = if data.meta_title.is_empty() {
        data.title.clone()
    } else {
        data.meta_title.clone()
    };

    let related_post_id = match data.related_post_id {
        Some(rid) => Some(rid),
        None => {
            find_best_related_id(
                pool,
                -1,
                &data.title,
                &keywords_json,
                &tags_json,
                &structured_json,
                data.category_id,
            )
            .await?
        }
    };

    let now = utcnow();
    let published_at: Option<NaiveDateTime> = if data.status == PostStatus::Published {
        Some(now)
    } else {
        None
    };

    let id: i32 = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_scalar(
                "INSERT INTO posts (
                    title, slug, summary, content, cover_image, image_prompt,
                    status, scheduled_at, published_at, keywords, tags,
                    kit_recommendations, travel_meta, structured_meta,
                    meta_title, meta_description, is_ai_generated,
                    created_at, updated_at, category_id, related_post_id
                ) VALUES (?, ?, ?, ?, ?, NULL, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?, ?)
                RETURNING id",
            )
            .bind(&data.title)
            .bind(&target_slug)
            .bind(&data.summary)
            .bind(&data.content)
            .bind(&data.cover_image)
            .bind(data.status.as_str())
            .bind(data.scheduled_at)
            .bind(published_at)
            .bind(&keywords_json)
            .bind(&tags_json)
            .bind(&kit_json)
            .bind(&travel_json)
            .bind(&structured_json)
            .bind(&meta_title)
            .bind(&data.meta_description)
            .bind(now)
            .bind(now)
            .bind(data.category_id)
            .bind(related_post_id)
            .fetch_one(p)
            .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_scalar(
                "INSERT INTO posts (
                    title, slug, summary, content, cover_image, image_prompt,
                    status, scheduled_at, published_at, keywords, tags,
                    kit_recommendations, travel_meta, structured_meta,
                    meta_title, meta_description, is_ai_generated,
                    created_at, updated_at, category_id, related_post_id
                ) VALUES ($1, $2, $3, $4, $5, NULL, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, FALSE, $16, $17, $18, $19)
                RETURNING id",
            )
            .persistent(false)
            .bind(&data.title)
            .bind(&target_slug)
            .bind(&data.summary)
            .bind(&data.content)
            .bind(&data.cover_image)
            .bind(data.status.as_str())
            .bind(data.scheduled_at)
            .bind(published_at)
            .bind(&keywords_json)
            .bind(&tags_json)
            .bind(&kit_json)
            .bind(&travel_json)
            .bind(&structured_json)
            .bind(&meta_title)
            .bind(&data.meta_description)
            .bind(now)
            .bind(now)
            .bind(data.category_id)
            .bind(related_post_id)
            .fetch_one(p)
            .await?
        }
    };

    // Guard against self-link if caller explicitly passed matching id
    if related_post_id == Some(id) {
        set_post_related_id(pool, id, None).await?;
    }

    Ok(get_post(pool, id).await?.expect("just inserted post exists"))
}

pub async fn set_post_ai_metadata(
    pool: &DbPool,
    post_id: i32,
    cover_image: Option<&str>,
    image_prompt: Option<&str>,
    is_ai_generated: bool,
) -> Result<Option<PostRead>, sqlx::Error> {
    let now = utcnow();
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query(
                "UPDATE posts SET cover_image = ?, image_prompt = ?, is_ai_generated = ?, updated_at = ? WHERE id = ?",
            )
            .bind(cover_image)
            .bind(image_prompt)
            .bind(is_ai_generated)
            .bind(now)
            .bind(post_id)
            .execute(p)
            .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query(
                "UPDATE posts SET cover_image = $1, image_prompt = $2, is_ai_generated = $3, updated_at = $4 WHERE id = $5",
            )
            .persistent(false)
            .bind(cover_image)
            .bind(image_prompt)
            .bind(is_ai_generated)
            .bind(now)
            .bind(post_id)
            .execute(p)
            .await?;
        }
    }
    get_post(pool, post_id).await
}

pub async fn set_post_content_and_cover(
    pool: &DbPool,
    post_id: i32,
    content: &str,
    cover_image: Option<&str>,
) -> Result<Option<PostRead>, sqlx::Error> {
    let now = utcnow();
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query("UPDATE posts SET content = ?, cover_image = ?, updated_at = ? WHERE id = ?")
                .bind(content)
                .bind(cover_image)
                .bind(now)
                .bind(post_id)
                .execute(p)
                .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query(
                "UPDATE posts SET content = $1, cover_image = $2, updated_at = $3 WHERE id = $4",
            )
            .persistent(false)
            .bind(content)
            .bind(cover_image)
            .bind(now)
            .bind(post_id)
            .execute(p)
            .await?;
        }
    }
    get_post(pool, post_id).await
}

pub async fn set_post_category_id(
    pool: &DbPool,
    post_id: i32,
    category_id: i32,
) -> Result<(), sqlx::Error> {
    let now = utcnow();
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query("UPDATE posts SET category_id = ?, updated_at = ? WHERE id = ?")
                .bind(category_id)
                .bind(now)
                .bind(post_id)
                .execute(p)
                .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query("UPDATE posts SET category_id = $1, updated_at = $2 WHERE id = $3")
                .persistent(false)
                .bind(category_id)
                .bind(now)
                .bind(post_id)
                .execute(p)
                .await?;
        }
    }
    Ok(())
}

pub async fn set_post_travel_meta(
    pool: &DbPool,
    post_id: i32,
    travel_meta: &crate::schemas::TravelMeta,
) -> Result<(), sqlx::Error> {
    let now = utcnow();
    let travel_json = serde_json::to_string(travel_meta).unwrap_or_else(|_| "{}".to_string());
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query("UPDATE posts SET travel_meta = ?, updated_at = ? WHERE id = ?")
                .bind(&travel_json)
                .bind(now)
                .bind(post_id)
                .execute(p)
                .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query("UPDATE posts SET travel_meta = $1, updated_at = $2 WHERE id = $3")
                .persistent(false)
                .bind(&travel_json)
                .bind(now)
                .bind(post_id)
                .execute(p)
                .await?;
        }
    }
    Ok(())
}

pub async fn set_post_related_id(
    pool: &DbPool,
    post_id: i32,
    related_post_id: Option<i32>,
) -> Result<(), sqlx::Error> {
    let now = utcnow();
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query("UPDATE posts SET related_post_id = ?, updated_at = ? WHERE id = ?")
                .bind(related_post_id)
                .bind(now)
                .bind(post_id)
                .execute(p)
                .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query("UPDATE posts SET related_post_id = $1, updated_at = $2 WHERE id = $3")
                .persistent(false)
                .bind(related_post_id)
                .bind(now)
                .bind(post_id)
                .execute(p)
                .await?;
        }
    }
    Ok(())
}

pub async fn set_post_created_at(
    pool: &DbPool,
    post_id: i32,
    created_at: NaiveDateTime,
) -> Result<(), sqlx::Error> {
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query("UPDATE posts SET created_at = ? WHERE id = ?")
                .bind(created_at)
                .bind(post_id)
                .execute(p)
                .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query("UPDATE posts SET created_at = $1 WHERE id = $2")
                .persistent(false)
                .bind(created_at)
                .bind(post_id)
                .execute(p)
                .await?;
        }
    }
    Ok(())
}

#[derive(Debug, Default)]
pub struct ListPostsFilter<'a> {
    pub status: Option<&'a str>,
    pub category: Option<&'a str>,
    pub tag: Option<&'a str>,
    pub q: Option<&'a str>,
    pub compact: bool,
    pub minimal: bool,
    pub limit: i64,
    pub offset: i64,
}

pub async fn list_posts(
    pool: &DbPool,
    filter: ListPostsFilter<'_>,
) -> Result<Vec<PostRead>, sqlx::Error> {
    if let Some(st) = filter.status {
        if !matches!(st, "draft" | "scheduled" | "published") {
            return Ok(Vec::new());
        }
    }
    // Tag filtering happens in SQL (with LIMIT/OFFSET below), never by
    // loading all matching posts and filtering in memory.
    let tag_target = match filter.tag {
        Some(tag) => {
            let target = norm_tag(tag);
            if target.is_empty() {
                return Ok(Vec::new());
            }
            Some(target)
        }
        None => None,
    };
    let limit = filter.limit.max(0);
    let offset = filter.offset.max(0);
    let select_cols = if filter.minimal {
        POST_SELECT_MINIMAL
    } else if filter.compact {
        POST_SELECT_COMPACT
    } else {
        POST_SELECT_FULL
    };
    let order_clause = match filter.status {
        Some("published") => " ORDER BY p.published_at DESC NULLS LAST, p.id DESC",
        Some("scheduled") => " ORDER BY p.scheduled_at ASC NULLS LAST, p.id DESC",
        _ => " ORDER BY p.created_at DESC, p.id DESC",
    };

    let rows: Vec<PostJoinedRow> = match pool {
        DbPool::Sqlite(p) => {
            let mut qb: QueryBuilder<Sqlite> =
                QueryBuilder::new(format!("SELECT {select_cols} {POST_FROM_JOINS} WHERE 1=1"));
            if let Some(st) = filter.status {
                qb.push(" AND p.status = ").push_bind(st);
            }
            if let Some(cat) = filter.category.filter(|s| !s.trim().is_empty()) {
                qb.push(" AND c.slug = ").push_bind(cat.trim());
            }
            if let Some(target) = &tag_target {
                qb.push(" AND (");
                for (i, pattern) in sqlite_tag_glob_patterns(target).into_iter().enumerate() {
                    if i > 0 {
                        qb.push(" OR ");
                    }
                    qb.push("p.tags GLOB ").push_bind(pattern);
                }
                qb.push(")");
            }
            if let Some(q) = filter.q.map(str::trim).filter(|s| !s.is_empty()) {
                let term = format!("%{}%", q.to_lowercase());
                qb.push(" AND (LOWER(p.title) LIKE ")
                    .push_bind(term.clone())
                    .push(" OR LOWER(p.summary) LIKE ")
                    .push_bind(term.clone())
                    .push(" OR LOWER(p.tags) LIKE ")
                    .push_bind(term.clone())
                    .push(" OR LOWER(p.keywords) LIKE ")
                    .push_bind(term)
                    .push(")");
            }
            qb.push(order_clause);
            qb.push(" LIMIT ")
                .push_bind(limit)
                .push(" OFFSET ")
                .push_bind(offset);
            qb.build_query_as::<PostJoinedRow>().fetch_all(p).await?
        }
        DbPool::Postgres(p) => {
            let mut qb: QueryBuilder<Postgres> =
                QueryBuilder::new(format!("SELECT {select_cols} {POST_FROM_JOINS} WHERE 1=1"));
            if let Some(st) = filter.status {
                qb.push(" AND p.status = ").push_bind(st);
            }
            if let Some(cat) = filter.category.filter(|s| !s.trim().is_empty()) {
                qb.push(" AND c.slug = ").push_bind(cat.trim());
            }
            if let Some(target) = &tag_target {
                qb.push(format!(
                    " AND (',' || {} || ',') LIKE ",
                    canonical_tags_expr_pg()
                ))
                .push_bind(tag_like_pattern(target))
                .push(" ESCAPE '\\'");
            }
            if let Some(q) = filter.q.map(str::trim).filter(|s| !s.is_empty()) {
                let term = format!("%{q}%");
                qb.push(" AND (p.title ILIKE ")
                    .push_bind(term.clone())
                    .push(" OR p.summary ILIKE ")
                    .push_bind(term.clone())
                    .push(" OR p.tags ILIKE ")
                    .push_bind(term.clone())
                    .push(" OR p.keywords ILIKE ")
                    .push_bind(term)
                    .push(")");
            }
            qb.push(order_clause);
            qb.push(" LIMIT ")
                .push_bind(limit)
                .push(" OFFSET ")
                .push_bind(offset);
            qb.build_query_as::<PostJoinedRow>()
                .persistent(false)
                .fetch_all(p)
                .await?
        }
    };

    Ok(rows.into_iter().map(PostRead::from).collect())
}

pub async fn get_post(pool: &DbPool, post_id: i32) -> Result<Option<PostRead>, sqlx::Error> {
    let sql = format!("SELECT {POST_SELECT_FULL} {POST_FROM_JOINS} WHERE p.id = ");
    let row: Option<PostJoinedRow> = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(&format!("{sql}?"))
                .bind(post_id)
                .fetch_optional(p)
                .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(&format!("{sql}$1"))
                .persistent(false)
                .bind(post_id)
                .fetch_optional(p)
                .await?
        }
    };
    Ok(row.map(PostRead::from))
}

pub async fn get_post_by_slug(pool: &DbPool, slug: &str) -> Result<Option<PostRead>, sqlx::Error> {
    let sql = format!("SELECT {POST_SELECT_FULL} {POST_FROM_JOINS} WHERE p.slug = ");
    let row: Option<PostJoinedRow> = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(&format!("{sql}?"))
                .bind(slug)
                .fetch_optional(p)
                .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(&format!("{sql}$1"))
                .persistent(false)
                .bind(slug)
                .fetch_optional(p)
                .await?
        }
    };
    Ok(row.map(PostRead::from))
}

pub async fn get_post_by_slug_or_redirect(
    pool: &DbPool,
    slug: &str,
) -> Result<(Option<PostRead>, bool), sqlx::Error> {
    if let Some(post) = get_post_by_slug(pool, slug).await? {
        return Ok((Some(post), false));
    }
    let redir_post_id: Option<i32> = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_scalar("SELECT post_id FROM post_redirects WHERE old_slug = ?")
                .bind(slug)
                .fetch_optional(p)
                .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_scalar("SELECT post_id FROM post_redirects WHERE old_slug = $1")
                .persistent(false)
                .bind(slug)
                .fetch_optional(p)
                .await?
        }
    };
    if let Some(pid) = redir_post_id {
        if let Some(post) = get_post(pool, pid).await? {
            return Ok((Some(post), true));
        }
    }
    Ok((None, false))
}

pub async fn publish_post(pool: &DbPool, post_id: i32) -> Result<Option<PostRead>, sqlx::Error> {
    let Some(post) = get_post_raw(pool, post_id).await? else {
        return Ok(None);
    };
    let now = utcnow();
    let published_at = post.published_at.unwrap_or(now);
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query(
                "UPDATE posts SET status = 'published', published_at = ?, updated_at = ? WHERE id = ?",
            )
            .bind(published_at)
            .bind(now)
            .bind(post_id)
            .execute(p)
            .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query(
                "UPDATE posts SET status = 'published', published_at = $1, updated_at = $2 WHERE id = $3",
            )
            .persistent(false)
            .bind(published_at)
            .bind(now)
            .bind(post_id)
            .execute(p)
            .await?;
        }
    }
    get_post(pool, post_id).await
}

pub async fn publish_due_posts(pool: &DbPool, now: NaiveDateTime) -> Result<u64, sqlx::Error> {
    let affected = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query(
                "UPDATE posts SET status = 'published', published_at = ?, updated_at = ? \
                 WHERE status = 'scheduled' AND scheduled_at IS NOT NULL AND scheduled_at <= ?",
            )
            .bind(now)
            .bind(now)
            .bind(now)
            .execute(p)
            .await?
            .rows_affected()
        }
        DbPool::Postgres(p) => {
            sqlx::query(
                "UPDATE posts SET status = 'published', published_at = $1, updated_at = $2 \
                 WHERE status = 'scheduled' AND scheduled_at IS NOT NULL AND scheduled_at <= $3",
            )
            .persistent(false)
            .bind(now)
            .bind(now)
            .bind(now)
            .execute(p)
            .await?
            .rows_affected()
        }
    };
    Ok(affected)
}

pub async fn update_post(
    pool: &DbPool,
    post_id: i32,
    data: &PostUpdate,
) -> Result<Option<PostRead>, sqlx::Error> {
    let Some(mut post) = get_post_raw(pool, post_id).await? else {
        return Ok(None);
    };

    let old_slug = post.slug.clone();
    if let Some(ref new_slug) = data.slug {
        if !new_slug.is_empty() && new_slug != &old_slug && post.published_at.is_some() {
            let now = utcnow();
            match pool {
                DbPool::Sqlite(p) => {
                    sqlx::query("DELETE FROM post_redirects WHERE old_slug = ?")
                        .bind(new_slug)
                        .execute(p)
                        .await?;
                    sqlx::query(
                        "INSERT INTO post_redirects (old_slug, post_id, created_at) VALUES (?, ?, ?) \
                         ON CONFLICT(old_slug) DO UPDATE SET post_id = excluded.post_id",
                    )
                    .bind(&old_slug)
                    .bind(post_id)
                    .bind(now)
                    .execute(p)
                    .await?;
                }
                DbPool::Postgres(p) => {
                    sqlx::query("DELETE FROM post_redirects WHERE old_slug = $1")
                        .persistent(false)
                        .bind(new_slug)
                        .execute(p)
                        .await?;
                    sqlx::query(
                        "INSERT INTO post_redirects (old_slug, post_id, created_at) VALUES ($1, $2, $3) \
                         ON CONFLICT(old_slug) DO UPDATE SET post_id = EXCLUDED.post_id",
                    )
                    .persistent(false)
                    .bind(&old_slug)
                    .bind(post_id)
                    .bind(now)
                    .execute(p)
                    .await?;
                }
            }
        }
        post.slug = new_slug.clone();
    }

    if let Some(ref v) = data.title {
        post.title = v.clone();
    }
    if let Some(ref v) = data.summary {
        post.summary = v.clone();
    }
    if let Some(ref v) = data.content {
        post.content = v.clone();
    }
    if let Some(ref v) = data.cover_image {
        post.cover_image = v.clone();
    }
    if let Some(v) = data.status {
        post.status = v.as_str().to_string();
    }
    if let Some(ref v) = data.scheduled_at {
        post.scheduled_at = *v;
    }
    if let Some(ref v) = data.keywords {
        post.keywords = serde_json::to_string(v).unwrap_or_else(|_| "[]".to_string());
    }
    if let Some(ref v) = data.tags {
        post.tags = serde_json::to_string(&dedupe_tags(v)).unwrap_or_else(|_| "[]".to_string());
    }
    if let Some(ref v) = data.kit_recommendations {
        post.kit_recommendations = serde_json::to_string(v).unwrap_or_else(|_| "[]".to_string());
    }
    if let Some(ref v) = data.travel_meta {
        post.travel_meta = serde_json::to_string(v).unwrap_or_else(|_| "{}".to_string());
    }
    if let Some(ref v) = data.structured_meta {
        post.structured_meta = serde_json::to_string(v).unwrap_or_else(|_| "{}".to_string());
    }
    if let Some(ref v) = data.meta_title {
        post.meta_title = v.clone();
    }
    if let Some(ref v) = data.meta_description {
        post.meta_description = v.clone();
    }
    if let Some(ref v) = data.category_id {
        post.category_id = *v;
    }
    if let Some(ref v) = data.related_post_id {
        post.related_post_id = if *v == Some(post_id) { None } else { *v };
    }

    let now = utcnow();
    if post.status == "published" && post.published_at.is_none() {
        post.published_at = Some(now);
    }

    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query(
                "UPDATE posts SET
                    title = ?, slug = ?, summary = ?, content = ?, cover_image = ?,
                    status = ?, scheduled_at = ?, published_at = ?, keywords = ?, tags = ?,
                    kit_recommendations = ?, travel_meta = ?, structured_meta = ?,
                    meta_title = ?, meta_description = ?, category_id = ?,
                    related_post_id = ?, updated_at = ?
                 WHERE id = ?",
            )
            .bind(&post.title)
            .bind(&post.slug)
            .bind(&post.summary)
            .bind(&post.content)
            .bind(&post.cover_image)
            .bind(&post.status)
            .bind(post.scheduled_at)
            .bind(post.published_at)
            .bind(&post.keywords)
            .bind(&post.tags)
            .bind(&post.kit_recommendations)
            .bind(&post.travel_meta)
            .bind(&post.structured_meta)
            .bind(&post.meta_title)
            .bind(&post.meta_description)
            .bind(post.category_id)
            .bind(post.related_post_id)
            .bind(now)
            .bind(post_id)
            .execute(p)
            .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query(
                "UPDATE posts SET
                    title = $1, slug = $2, summary = $3, content = $4, cover_image = $5,
                    status = $6, scheduled_at = $7, published_at = $8, keywords = $9, tags = $10,
                    kit_recommendations = $11, travel_meta = $12, structured_meta = $13,
                    meta_title = $14, meta_description = $15, category_id = $16,
                    related_post_id = $17, updated_at = $18
                 WHERE id = $19",
            )
            .persistent(false)
            .bind(&post.title)
            .bind(&post.slug)
            .bind(&post.summary)
            .bind(&post.content)
            .bind(&post.cover_image)
            .bind(&post.status)
            .bind(post.scheduled_at)
            .bind(post.published_at)
            .bind(&post.keywords)
            .bind(&post.tags)
            .bind(&post.kit_recommendations)
            .bind(&post.travel_meta)
            .bind(&post.structured_meta)
            .bind(&post.meta_title)
            .bind(&post.meta_description)
            .bind(post.category_id)
            .bind(post.related_post_id)
            .bind(now)
            .bind(post_id)
            .execute(p)
            .await?;
        }
    }

    get_post(pool, post_id).await
}

pub async fn delete_post(pool: &DbPool, post_id: i32) -> Result<bool, sqlx::Error> {
    let deleted = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query("UPDATE posts SET related_post_id = NULL WHERE related_post_id = ?")
                .bind(post_id)
                .execute(p)
                .await?;
            sqlx::query("DELETE FROM post_redirects WHERE post_id = ?")
                .bind(post_id)
                .execute(p)
                .await?;
            sqlx::query("DELETE FROM posts WHERE id = ?")
                .bind(post_id)
                .execute(p)
                .await?
                .rows_affected()
        }
        DbPool::Postgres(p) => {
            sqlx::query("UPDATE posts SET related_post_id = NULL WHERE related_post_id = $1")
                .persistent(false)
                .bind(post_id)
                .execute(p)
                .await?;
            sqlx::query("DELETE FROM post_redirects WHERE post_id = $1")
                .persistent(false)
                .bind(post_id)
                .execute(p)
                .await?;
            sqlx::query("DELETE FROM posts WHERE id = $1")
                .persistent(false)
                .bind(post_id)
                .execute(p)
                .await?
                .rows_affected()
        }
    };
    Ok(deleted > 0)
}

pub async fn backfill_related_posts(pool: &DbPool) -> Result<u64, sqlx::Error> {
    let posts = fetch_post_light_all(pool).await?;
    if posts.len() < 2 {
        return Ok(0);
    }

    let words_map: HashMap<i32, HashSet<String>> = posts
        .iter()
        .map(|p| {
            (
                p.id,
                post_words(&p.title, &p.keywords, &p.tags, &p.structured_meta),
            )
        })
        .collect();
    let states_map: HashMap<i32, String> = posts
        .iter()
        .map(|p| (p.id, post_state_from_raw(&p.structured_meta)))
        .collect();

    let mut changed = 0u64;
    for post in &posts {
        let p_words = &words_map[&post.id];
        let p_state = &states_map[&post.id];
        let mut best: Option<((i64, i32, i32, i32), i32)> = None;

        for c in posts.iter().rev() {
            if c.id == post.id || c.status != "published" {
                continue;
            }
            let c_words = &words_map[&c.id];
            let c_state = &states_map[&c.id];
            let score = (if post.category_id.is_some() && post.category_id == c.category_id {
                10i64
            } else {
                0
            }) + (if !p_state.is_empty() && p_state == c_state {
                8
            } else {
                0
            }) + (p_words.intersection(c_words).count() as i64);

            if score <= 0 {
                continue;
            }
            let k = (
                -score,
                if c.status == "published" { 0 } else { 1 },
                if c.related_post_id == Some(post.id) {
                    1
                } else {
                    0
                },
                c.id,
            );
            if best.is_none_or(|(bk, _)| k < bk) {
                best = Some((k, c.id));
            }
        }

        if let Some((_, best_id)) = best {
            if post.related_post_id != Some(best_id) {
                set_post_related_id(pool, post.id, Some(best_id)).await?;
                changed += 1;
            }
        }
    }
    Ok(changed)
}

pub async fn cleanup_stale_drafts(pool: &DbPool, older_than_days: i64) -> Result<u64, sqlx::Error> {
    let cutoff = utcnow() - chrono::Duration::days(older_than_days);
    let ids: Vec<i32> = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_scalar("SELECT id FROM posts WHERE status = 'draft' AND published_at IS NULL AND created_at < ?")
                .bind(cutoff)
                .fetch_all(p)
                .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_scalar("SELECT id FROM posts WHERE status = 'draft' AND published_at IS NULL AND created_at < $1")
                .persistent(false)
                .bind(cutoff)
                .fetch_all(p)
                .await?
        }
    };
    let mut count = 0u64;
    for id in ids {
        if delete_post(pool, id).await? {
            count += 1;
        }
    }
    Ok(count)
}

pub async fn cleanup_orphaned_redirects(pool: &DbPool) -> Result<u64, sqlx::Error> {
    let affected = match pool {
        DbPool::Sqlite(p) => sqlx::query(
            "DELETE FROM post_redirects WHERE post_id NOT IN (SELECT id FROM posts)",
        )
        .execute(p)
        .await?
        .rows_affected(),
        DbPool::Postgres(p) => sqlx::query(
            "DELETE FROM post_redirects WHERE post_id NOT IN (SELECT id FROM posts)",
        )
        .persistent(false)
        .execute(p)
        .await?
        .rows_affected(),
    };
    Ok(affected)
}

// ---------- Stats & Health Queries ----------

pub async fn count_posts_by_status(pool: &DbPool) -> Result<HashMap<String, i64>, sqlx::Error> {
    let rows: Vec<(String, i64)> = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as("SELECT status, COUNT(*) FROM posts GROUP BY status")
                .fetch_all(p)
                .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_as("SELECT status, COUNT(*)::BIGINT FROM posts GROUP BY status")
                .persistent(false)
                .fetch_all(p)
                .await?
        }
    };
    Ok(rows.into_iter().collect())
}

/// Drafts que nunca foram publicados (falha de geracao). Post arquivado
/// (draft com published_at, ex.: redundante removido com 301) nao conta:
/// nao e problema de saude do blog.
pub async fn count_never_published_drafts(pool: &DbPool) -> Result<i64, sqlx::Error> {
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_scalar(
                "SELECT COUNT(*) FROM posts WHERE status = 'draft' AND published_at IS NULL",
            )
            .fetch_one(p)
            .await
        }
        DbPool::Postgres(p) => {
            sqlx::query_scalar(
                "SELECT COUNT(*)::BIGINT FROM posts WHERE status = 'draft' AND published_at IS NULL",
            )
            .persistent(false)
            .fetch_one(p)
            .await
        }
    }
}

pub async fn count_queue_by_status(pool: &DbPool) -> Result<HashMap<String, i64>, sqlx::Error> {
    let rows: Vec<(String, i64)> = match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as("SELECT status, COUNT(*) FROM topic_queue GROUP BY status")
                .fetch_all(p)
                .await?
        }
        DbPool::Postgres(p) => {
            sqlx::query_as("SELECT status, COUNT(*)::BIGINT FROM topic_queue GROUP BY status")
                .persistent(false)
                .fetch_all(p)
                .await?
        }
    };
    Ok(rows.into_iter().collect())
}

pub async fn latest_published_post_summary(
    pool: &DbPool,
) -> Result<Option<(String, Option<NaiveDateTime>)>, sqlx::Error> {
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_as(
                "SELECT slug, published_at FROM posts WHERE status = 'published' \
                 ORDER BY published_at DESC NULLS LAST, id DESC LIMIT 1",
            )
            .fetch_optional(p)
            .await
        }
        DbPool::Postgres(p) => {
            sqlx::query_as(
                "SELECT slug, published_at FROM posts WHERE status = 'published' \
                 ORDER BY published_at DESC NULLS LAST, id DESC LIMIT 1",
            )
            .persistent(false)
            .fetch_optional(p)
            .await
        }
    }
}

pub async fn count_total_posts(pool: &DbPool) -> Result<i64, sqlx::Error> {
    match pool {
        DbPool::Sqlite(p) => sqlx::query_scalar("SELECT COUNT(*) FROM posts").fetch_one(p).await,
        DbPool::Postgres(p) => {
            sqlx::query_scalar("SELECT COUNT(*)::BIGINT FROM posts")
                .persistent(false)
                .fetch_one(p)
                .await
        }
    }
}

pub async fn add_redirect(
    pool: &DbPool,
    old_slug: &str,
    post_id: i32,
) -> Result<(), sqlx::Error> {
    let now = utcnow();
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query(
                "INSERT INTO post_redirects (old_slug, post_id, created_at) VALUES (?, ?, ?) \
                 ON CONFLICT(old_slug) DO UPDATE SET post_id = excluded.post_id",
            )
            .bind(old_slug)
            .bind(post_id)
            .bind(now)
            .execute(p)
            .await?;
        }
        DbPool::Postgres(p) => {
            sqlx::query(
                "INSERT INTO post_redirects (old_slug, post_id, created_at) VALUES ($1, $2, $3) \
                 ON CONFLICT(old_slug) DO UPDATE SET post_id = EXCLUDED.post_id",
            )
            .persistent(false)
            .bind(old_slug)
            .bind(post_id)
            .bind(now)
            .execute(p)
            .await?;
        }
    }
    Ok(())
}

pub async fn list_redirect_slugs(pool: &DbPool) -> Result<Vec<String>, sqlx::Error> {
    match pool {
        DbPool::Sqlite(p) => {
            sqlx::query_scalar("SELECT old_slug FROM post_redirects")
                .fetch_all(p)
                .await
        }
        DbPool::Postgres(p) => {
            sqlx::query_scalar("SELECT old_slug FROM post_redirects")
                .persistent(false)
                .fetch_all(p)
                .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_pattern_matches_whole_tag_and_escapes_wildcards() {
        assert_eq!(tag_like_pattern("mato grosso do sul"), "%,mato grosso do sul,%");
        assert_eq!(tag_like_pattern("100%_x\\y"), "%,100\\%\\_x\\\\y,%");
        // GLOB metacharacters in the searched tag stay literal.
        assert!(tag_glob("a*b?c").contains("[*]"));
        assert!(tag_glob("a*b?c").contains("[?]"));
    }

    #[tokio::test]
    async fn sqlite_tag_glob_matches_json_csv_and_accents() {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:")
            .await
            .expect("sqlite memory");
        let cases: &[(&str, &str, i64)] = &[
            // JSON array, hyphenated query normalized to spaces.
            (r#"["Mato Grosso do Sul","Bonito"]"#, "mato-grosso-do-sul", 1),
            // Whole-tag only: "sul" is not a tag of its own here.
            (r#"["Mato Grosso do Sul","Bonito"]"#, "sul", 0),
            // Accents/case in stored tag vs plain query.
            (r#"["São Paulo","praia"]"#, "sao paulo", 1),
            (r#"["praia","SÃO PAULO"]"#, "sao-paulo", 1),
            (r#"["mato-grosso-do-sul"]"#, "mato grosso do sul", 1),
            // Legacy CSV, with and without spaces.
            ("bonito, mato grosso do sul", "mato grosso do sul", 1),
            ("bonito,maragogi", "maragogi", 1),
            ("bonito,maragogi", "bento", 0),
            ("bonito", "bonito", 1),
            ("sul de minas,bonito", "sul", 0),
        ];
        for (tags, query, expected) in cases {
            let patterns = sqlite_tag_glob_patterns(&norm_tag(query));
            let sql = format!(
                "SELECT COUNT(*) FROM (SELECT ? AS tags) p WHERE {}",
                patterns
                    .iter()
                    .map(|_| "p.tags GLOB ?")
                    .collect::<Vec<_>>()
                    .join(" OR ")
            );
            let mut q = sqlx::query_scalar::<sqlx::Sqlite, i64>(&sql).bind(tags);
            for pattern in &patterns {
                q = q.bind(pattern);
            }
            let count: i64 = q.fetch_one(&pool).await.expect("tag glob query");
            assert_eq!(count, *expected, "tags={tags} query={query}");
        }
    }
}
