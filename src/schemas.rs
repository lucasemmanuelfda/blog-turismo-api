use std::collections::HashMap;

use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use serde_with::rust::double_option;

use crate::{
    error::AppError,
    models::{CategoryRow, PostJoinedRow},
    timeutil::{double_opt_naive_iso, naive_iso, opt_naive_iso},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PostStatus {
    #[default]
    Draft,
    Scheduled,
    Published,
}

impl PostStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Scheduled => "scheduled",
            Self::Published => "published",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "draft" => Some(Self::Draft),
            "scheduled" => Some(Self::Scheduled),
            "published" => Some(Self::Published),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KitItem {
    pub name: String,
    #[serde(default)]
    pub note: String,
    pub query: String,
}

impl KitItem {
    pub fn validate(&self) -> Result<(), AppError> {
        let name_len = self.name.chars().count();
        let query_len = self.query.chars().count();
        if !(1..=120).contains(&name_len) {
            return Err(AppError::unprocessable(
                "kit_recommendations.name deve ter entre 1 e 120 caracteres",
            ));
        }
        if !(1..=120).contains(&query_len) {
            return Err(AppError::unprocessable(
                "kit_recommendations.query deve ter entre 1 e 120 caracteres",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TravelMeta {
    #[serde(default)]
    pub is_international: bool,
    #[serde(default)]
    pub iata_code: String,
    #[serde(default)]
    pub verified_programs: Vec<String>,
    #[serde(default)]
    pub verified_at: Option<String>,
    #[serde(default)]
    pub offer_links: HashMap<String, String>,
}

impl TravelMeta {
    /// Programas padrão já verificados na conta (ativação de 28/12/2026):
    /// Aviasales quando há aeroporto-âncora e Airalo em destino
    /// internacional. Klook/Yesim/Compensair são curadoria por post e
    /// nunca entram aqui; hotel segue desligado. Sem âncora (sem IATA e
    /// nacional) o post fica sem programa, como na ativação original.
    /// Retorna true se preencheu algo (não sobrescreve lista existente).
    pub fn fill_default_programs(&mut self, verified_at: &str) -> bool {
        if !self.verified_programs.is_empty() {
            return false;
        }
        let mut programs = Vec::new();
        if !self.iata_code.trim().is_empty() {
            programs.push("aviasales".to_string());
        }
        if self.is_international {
            programs.push("airalo".to_string());
        }
        if programs.is_empty() {
            return false;
        }
        self.verified_programs = programs;
        if self.verified_at.is_none() {
            self.verified_at = Some(verified_at.to_string());
        }
        true
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredMeta {
    #[serde(default)]
    pub destination: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub coordinates: String,
    #[serde(default)]
    pub best_season: String,
    #[serde(default)]
    pub duration: String,
    #[serde(default)]
    pub budget_estimate: String,
    #[serde(default)]
    pub budget_collected_at: String,
    #[serde(default)]
    pub bases: Vec<String>,
    #[serde(default)]
    pub needs_car: Option<bool>,
    #[serde(default)]
    pub where_to_stay: Vec<String>,
    #[serde(default)]
    pub where_to_eat: Vec<String>,
    #[serde(default)]
    pub tours: Vec<String>,
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub author_name: String,
    #[serde(default)]
    pub author_bio: String,
    #[serde(default)]
    pub reviewer_name: String,
    #[serde(default)]
    pub official_sources: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CategoryCreate {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

impl CategoryCreate {
    pub fn validate(&self) -> Result<(), AppError> {
        let len = self.name.trim().chars().count();
        if !(1..=100).contains(&len) {
            return Err(AppError::unprocessable(
                "name deve ter entre 1 e 100 caracteres",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryRead {
    pub id: i32,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    #[serde(with = "naive_iso")]
    pub created_at: NaiveDateTime,
}

impl From<CategoryRow> for CategoryRead {
    fn from(r: CategoryRow) -> Self {
        Self {
            id: r.id,
            name: r.name,
            slug: r.slug,
            description: r.description,
            created_at: r.created_at,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct PostCreate {
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub cover_image: Option<String>,
    #[serde(default)]
    pub status: PostStatus,
    #[serde(default, with = "opt_naive_iso")]
    pub scheduled_at: Option<NaiveDateTime>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub kit_recommendations: Vec<KitItem>,
    #[serde(default)]
    pub travel_meta: TravelMeta,
    #[serde(default)]
    pub structured_meta: StructuredMeta,
    #[serde(default)]
    pub meta_title: String,
    #[serde(default)]
    pub meta_description: String,
    #[serde(default)]
    pub category_id: Option<i32>,
    #[serde(default)]
    pub related_post_id: Option<i32>,
}

impl PostCreate {
    pub fn validate(&self) -> Result<(), AppError> {
        let len = self.title.chars().count();
        if !(3..=200).contains(&len) {
            return Err(AppError::unprocessable(
                "title deve ter entre 3 e 200 caracteres",
            ));
        }
        for k in &self.kit_recommendations {
            k.validate()?;
        }
        Ok(())
    }
}

/// Partial update payload using double-option semantics:
/// - omitted field -> `None` (leave unchanged in DB)
/// - explicit `null` -> `Some(None)` (clear DB column to NULL)
/// - value -> `Some(Some(val))` (update DB column)
#[derive(Debug, Clone, Default, Deserialize)]
pub struct PostUpdate {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default, with = "double_option")]
    pub cover_image: Option<Option<String>>,
    #[serde(default)]
    pub status: Option<PostStatus>,
    #[serde(default, with = "double_opt_naive_iso")]
    pub scheduled_at: Option<Option<NaiveDateTime>>,
    #[serde(default)]
    pub keywords: Option<Vec<String>>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub kit_recommendations: Option<Vec<KitItem>>,
    #[serde(default)]
    pub travel_meta: Option<TravelMeta>,
    #[serde(default)]
    pub structured_meta: Option<StructuredMeta>,
    #[serde(default)]
    pub meta_title: Option<String>,
    #[serde(default)]
    pub meta_description: Option<String>,
    #[serde(default, with = "double_option")]
    pub category_id: Option<Option<i32>>,
    #[serde(default, with = "double_option")]
    pub related_post_id: Option<Option<i32>>,
}

impl PostUpdate {
    pub fn validate(&self) -> Result<(), AppError> {
        if let Some(ref items) = self.kit_recommendations {
            for k in items {
                k.validate()?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelatedPostRead {
    pub id: i32,
    pub title: String,
    pub slug: String,
    pub summary: String,
    pub cover_image: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostRead {
    pub id: i32,
    pub title: String,
    pub slug: String,
    pub summary: String,
    pub content: String,
    pub cover_image: Option<String>,
    pub image_prompt: Option<String>,
    pub status: PostStatus,
    #[serde(with = "opt_naive_iso")]
    pub scheduled_at: Option<NaiveDateTime>,
    #[serde(with = "opt_naive_iso")]
    pub published_at: Option<NaiveDateTime>,
    pub keywords: Vec<String>,
    pub tags: Vec<String>,
    pub kit_recommendations: Vec<KitItem>,
    pub travel_meta: TravelMeta,
    pub structured_meta: StructuredMeta,
    pub meta_title: String,
    pub meta_description: String,
    pub is_ai_generated: bool,
    #[serde(with = "naive_iso")]
    pub created_at: NaiveDateTime,
    #[serde(with = "naive_iso")]
    pub updated_at: NaiveDateTime,
    pub category_id: Option<i32>,
    /// Included so Cloudflare Worker SSR can render `{destination} · {category.name}` badges.
    pub category: Option<CategoryRead>,
    pub related_post: Option<RelatedPostRead>,
}

impl From<PostJoinedRow> for PostRead {
    fn from(r: PostJoinedRow) -> Self {
        let category = match (r.cat_id, r.cat_name, r.cat_slug, r.cat_created_at) {
            (Some(id), Some(name), Some(slug), Some(created_at)) => Some(CategoryRead {
                id,
                name,
                slug,
                description: r.cat_description,
                created_at,
            }),
            _ => None,
        };

        let related_post = match (r.rel_id, r.rel_title, r.rel_slug, r.rel_summary) {
            (Some(id), Some(title), Some(slug), Some(summary)) => Some(RelatedPostRead {
                id,
                title,
                slug,
                summary,
                cover_image: r.rel_cover_image,
            }),
            _ => None,
        };

        Self {
            id: r.id,
            title: r.title,
            slug: r.slug,
            summary: r.summary,
            content: r.content,
            cover_image: r.cover_image,
            image_prompt: r.image_prompt,
            status: PostStatus::parse(&r.status).unwrap_or(PostStatus::Draft),
            scheduled_at: r.scheduled_at,
            published_at: r.published_at,
            keywords: parse_json_string_vec(&r.keywords),
            tags: parse_json_string_vec(&r.tags),
            kit_recommendations: parse_json_kit_vec(&r.kit_recommendations),
            travel_meta: parse_json_or_default(&r.travel_meta),
            structured_meta: parse_json_or_default(&r.structured_meta),
            meta_title: r.meta_title,
            meta_description: r.meta_description,
            is_ai_generated: r.is_ai_generated,
            created_at: r.created_at,
            updated_at: r.updated_at,
            category_id: r.category_id,
            category,
            related_post,
        }
    }
}

pub fn parse_json_string_vec(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if let Ok(serde_json::Value::Array(arr)) = serde_json::from_str::<serde_json::Value>(trimmed) {
        return arr
            .into_iter()
            .filter_map(|v| match v {
                serde_json::Value::String(s) => Some(s),
                other if !other.is_null() => Some(other.to_string().trim_matches('"').to_string()),
                _ => None,
            })
            .collect();
    }
    Vec::new()
}

pub fn parse_json_string_vec_or_csv(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if let Ok(serde_json::Value::Array(arr)) = serde_json::from_str::<serde_json::Value>(trimmed) {
        return arr
            .into_iter()
            .filter_map(|v| {
                let s = match v {
                    serde_json::Value::String(s) => s,
                    serde_json::Value::Null => return None,
                    other => other.to_string().trim_matches('"').to_string(),
                };
                let c = s.trim().to_string();
                if c.is_empty() {
                    None
                } else {
                    Some(c)
                }
            })
            .collect();
    }
    trimmed
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn parse_json_kit_vec(raw: &str) -> Vec<KitItem> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    serde_json::from_str::<Vec<KitItem>>(trimmed).unwrap_or_default()
}

pub fn parse_json_or_default<T: for<'de> Deserialize<'de> + Default>(raw: &str) -> T {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return T::default();
    }
    serde_json::from_str::<T>(trimmed).unwrap_or_default()
}

#[derive(Debug, Clone, Deserialize)]
pub struct GenerateRequest {
    pub topic: String,
    #[serde(default)]
    pub category_id: Option<i32>,
    #[serde(default, with = "opt_naive_iso")]
    pub scheduled_at: Option<NaiveDateTime>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub target_audience: Option<String>,
}

impl GenerateRequest {
    pub fn validate(&self) -> Result<(), AppError> {
        let len = self.topic.chars().count();
        if !(3..=200).contains(&len) {
            return Err(AppError::unprocessable(
                "topic deve ter entre 3 e 200 caracteres",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerateResponse {
    pub post: PostRead,
    pub message: String,
}
