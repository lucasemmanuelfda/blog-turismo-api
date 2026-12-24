use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

/// Persisted runtime key-value setting (`app_settings` table).
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize)]
pub struct AppSettingRow {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct CategoryRow {
    pub id: i32,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub created_at: NaiveDateTime,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PostRow {
    pub id: i32,
    pub title: String,
    pub slug: String,
    pub summary: String,
    pub content: String,
    pub cover_image: Option<String>,
    pub image_prompt: Option<String>,
    pub status: String,
    pub scheduled_at: Option<NaiveDateTime>,
    pub published_at: Option<NaiveDateTime>,
    pub keywords: String,
    pub tags: String,
    pub kit_recommendations: String,
    pub travel_meta: String,
    pub structured_meta: String,
    pub meta_title: String,
    pub meta_description: String,
    pub is_ai_generated: bool,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    pub category_id: Option<i32>,
    pub related_post_id: Option<i32>,
}

/// Flat row returned by single-query LEFT JOIN on `posts`, `categories`, and `posts rp`.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PostJoinedRow {
    pub id: i32,
    pub title: String,
    pub slug: String,
    pub summary: String,
    pub content: String,
    pub cover_image: Option<String>,
    pub image_prompt: Option<String>,
    pub status: String,
    pub scheduled_at: Option<NaiveDateTime>,
    pub published_at: Option<NaiveDateTime>,
    pub keywords: String,
    pub tags: String,
    pub kit_recommendations: String,
    pub travel_meta: String,
    pub structured_meta: String,
    pub meta_title: String,
    pub meta_description: String,
    pub is_ai_generated: bool,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
    pub category_id: Option<i32>,
    pub related_post_id: Option<i32>,

    pub cat_id: Option<i32>,
    pub cat_name: Option<String>,
    pub cat_slug: Option<String>,
    pub cat_description: Option<String>,
    pub cat_created_at: Option<NaiveDateTime>,

    pub rel_id: Option<i32>,
    pub rel_title: Option<String>,
    pub rel_slug: Option<String>,
    pub rel_summary: Option<String>,
    pub rel_cover_image: Option<String>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PostLightRow {
    pub id: i32,
    pub title: String,
    pub slug: String,
    pub keywords: String,
    pub tags: String,
    pub structured_meta: String,
    pub category_id: Option<i32>,
    pub status: String,
    pub related_post_id: Option<i32>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PostRedirectRow {
    pub id: i32,
    pub old_slug: String,
    pub post_id: i32,
    pub created_at: NaiveDateTime,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize)]
pub struct TopicQueueRow {
    pub id: i32,
    pub topic: String,
    pub canonical_key: String,
    pub destination: String,
    pub country: String,
    pub region: String,
    pub is_international: bool,
    pub iata_code: String,
    pub status: String,
    pub post_id: Option<i32>,
    pub created_at: NaiveDateTime,
    pub used_at: Option<NaiveDateTime>,
}
