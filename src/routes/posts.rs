use axum::{
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    auth::{is_admin, require_admin},
    crud::{self, ListPostsFilter},
    error::{ApiJson, ApiQuery, AppError},
    schemas::{PostCreate, PostRead, PostUpdate},
    services::{
        images::{add_attribution, extract_clean_keyword, image_urls, insert_images, strip_markdown_images},
        validator::{run_self_audit, SelfAuditReport},
    },
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct ListPostsQuery {
    pub status: Option<String>,
    pub category: Option<String>,
    pub tag: Option<String>,
    pub q: Option<String>,
    #[serde(default)]
    pub compact: bool,
    #[serde(default)]
    pub minimal: bool,
    #[serde(default = "default_limit")]
    pub limit: i64,
    #[serde(default)]
    pub offset: i64,
}

fn default_limit() -> i64 {
    20
}

pub async fn list_posts(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<ListPostsQuery>,
) -> Result<Json<Vec<PostRead>>, AppError> {
    if !(1..=200).contains(&query.limit) {
        return Err(AppError::unprocessable("limit deve estar entre 1 e 200"));
    }
    if !(0..=100_000).contains(&query.offset) {
        return Err(AppError::unprocessable(
            "offset deve estar entre 0 e 100000",
        ));
    }
    if query.q.as_deref().is_some_and(|q| q.chars().count() > 200)
        || query
            .category
            .as_deref()
            .is_some_and(|c| c.chars().count() > 100)
        || query.tag.as_deref().is_some_and(|t| t.chars().count() > 100)
    {
        return Err(AppError::unprocessable(
            "q deve ter até 200 caracteres; category/tag até 100",
        ));
    }
    if let Some(ref st) = query.status {
        if !matches!(st.as_str(), "draft" | "scheduled" | "published") {
            return Err(AppError::unprocessable(
                "status inválido: use draft, scheduled ou published",
            ));
        }
    }

    let admin = is_admin(&headers, &state.settings);
    let effective_status: Option<&str> = if admin {
        query.status.as_deref()
    } else {
        if let Some(ref st) = query.status {
            if st != "published" {
                return Err(AppError::unauthorized(
                    "Autenticação necessária para listar posts não publicados",
                ));
            }
        }
        Some("published")
    };

    let mut posts = crud::list_posts(
        &state.db,
        ListPostsFilter {
            status: effective_status,
            category: query.category.as_deref(),
            tag: query.tag.as_deref(),
            q: query.q.as_deref(),
            compact: query.compact,
            minimal: query.minimal,
            limit: query.limit,
            offset: query.offset,
        },
    )
    .await?;
    if !admin {
        for post in &mut posts {
            strip_internal_fields(post);
        }
    }
    Ok(Json(posts))
}

/// Internal editorial fields never go to anonymous readers: the image
/// generation prompt and any author name/bio the AI may have filled in
/// (the site does not publish an author name). Admin keeps full access.
fn strip_internal_fields(post: &mut PostRead) {
    post.image_prompt = None;
    post.structured_meta.author_name.clear();
    post.structured_meta.author_bio.clear();
}

pub async fn publish_due(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    require_admin(&headers, &state.settings)?;
    let count = crud::publish_due_posts(&state.db, crate::timeutil::utcnow()).await?;
    Ok(Json(json!({ "published": count })))
}

pub async fn relink_posts(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    require_admin(&headers, &state.settings)?;
    let changed = crud::backfill_related_posts(&state.db).await?;
    Ok(Json(json!({ "related": changed })))
}

#[derive(Debug, Deserialize)]
pub struct CleanupQuery {
    #[serde(default = "default_days")]
    pub days: i64,
}

fn default_days() -> i64 {
    30
}

pub async fn cleanup_posts(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<CleanupQuery>,
) -> Result<Json<Value>, AppError> {
    require_admin(&headers, &state.settings)?;
    if !(1..=365).contains(&query.days) {
        return Err(AppError::unprocessable("days deve estar entre 1 e 365"));
    }
    let stale_drafts = crud::cleanup_stale_drafts(&state.db, query.days).await?;
    let orphaned_redirects = crud::cleanup_orphaned_redirects(&state.db).await?;
    Ok(Json(json!({
        "stale_drafts": stale_drafts,
        "orphaned_redirects": orphaned_redirects
    })))
}

#[derive(Debug, Deserialize)]
pub struct SelfAuditQuery {
    #[serde(default)]
    pub fix: bool,
    #[serde(default)]
    pub check_media: bool,
    #[serde(default = "default_audit_limit")]
    pub limit: i64,
    #[serde(default = "default_max_fixes")]
    pub max_fixes: usize,
}

fn default_audit_limit() -> i64 {
    200
}
fn default_max_fixes() -> usize {
    20
}

pub async fn self_audit_posts(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<SelfAuditQuery>,
) -> Result<Json<SelfAuditReport>, AppError> {
    require_admin(&headers, &state.settings)?;
    if !(1..=500).contains(&query.limit) {
        return Err(AppError::unprocessable("limit deve estar entre 1 e 500"));
    }
    if !(1..=100).contains(&query.max_fixes) {
        return Err(AppError::unprocessable("max_fixes deve estar entre 1 e 100"));
    }
    let report = run_self_audit(
        &state.db,
        Some(&state.http),
        query.fix,
        query.check_media,
        query.limit,
        query.max_fixes,
    )
    .await?;
    Ok(Json(report))
}

#[derive(Debug, Deserialize)]
pub struct RefreshAllQuery {
    #[serde(default = "default_audit_limit")]
    pub limit: i64,
    #[serde(default)]
    pub offset: i64,
}

pub async fn refresh_all_images(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<RefreshAllQuery>,
) -> Result<Json<Value>, AppError> {
    require_admin(&headers, &state.settings)?;
    let posts = crud::list_posts(
        &state.db,
        ListPostsFilter {
            status: Some("published"),
            limit: query.limit.clamp(1, 500),
            offset: query.offset.max(0),
            ..Default::default()
        },
    )
    .await?;
    let total = posts.len();
    let mut updated = 0usize;

    for post in posts {
        let topic = extract_clean_keyword(&post.title, &post.tags);
        let urls = image_urls(&state.http, &state.settings, Some(&state.db), &topic, &post.tags, 3).await;
        if !urls.is_empty() {
            let cleaned = strip_markdown_images(&post.content);
            let (with_imgs, _) = insert_images(&cleaned, &urls, &post.title);
            let final_content = add_attribution(&with_imgs, &urls);
            if crud::set_post_content_and_cover(
                &state.db,
                post.id,
                &final_content,
                Some(&urls[0]),
            )
            .await
            .is_ok()
            {
                updated += 1;
            }
        }
    }

    Ok(Json(json!({
        "total": total,
        "updated": updated,
        "offset": query.offset,
        "limit": query.limit
    })))
}

pub async fn get_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(slug_or_id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let (post_opt, is_redirect) = if !slug_or_id.is_empty() && slug_or_id.chars().all(|c| c.is_ascii_digit()) {
        let id = slug_or_id
            .parse::<i32>()
            .map_err(|_| AppError::not_found("Post não encontrado"))?;
        (crud::get_post(&state.db, id).await?, false)
    } else {
        crud::get_post_by_slug_or_redirect(&state.db, &slug_or_id).await?
    };

    let Some(mut post) = post_opt else {
        return Err(AppError::not_found("Post não encontrado"));
    };
    let admin = is_admin(&headers, &state.settings);
    if post.status != crate::schemas::PostStatus::Published && !admin {
        return Err(AppError::not_found("Post não encontrado"));
    }
    if !admin {
        strip_internal_fields(&mut post);
    }

    let mut resp_headers = HeaderMap::new();
    if is_redirect {
        if let Ok(val) = HeaderValue::from_str(&post.slug) {
            resp_headers.insert("X-Canonical-Slug", val);
        }
    }
    Ok((resp_headers, Json(post)))
}

pub async fn create_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(data): ApiJson<PostCreate>,
) -> Result<(StatusCode, Json<PostRead>), AppError> {
    require_admin(&headers, &state.settings)?;
    data.validate()?;
    let post = crud::create_post(&state.db, &data).await?;
    Ok((StatusCode::CREATED, Json(post)))
}

pub async fn update_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(post_id): Path<i32>,
    ApiJson(data): ApiJson<PostUpdate>,
) -> Result<Json<PostRead>, AppError> {
    require_admin(&headers, &state.settings)?;
    data.validate()?;
    let post = crud::update_post(&state.db, post_id, &data)
        .await?
        .ok_or_else(|| AppError::not_found("Post não encontrado"))?;
    Ok(Json(post))
}

pub async fn publish_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(post_id): Path<i32>,
) -> Result<Json<PostRead>, AppError> {
    require_admin(&headers, &state.settings)?;
    let post = crud::publish_post(&state.db, post_id)
        .await?
        .ok_or_else(|| AppError::not_found("Post não encontrado"))?;
    Ok(Json(post))
}

#[derive(Debug, Deserialize)]
pub struct RefreshImagesQuery {
    pub keyword: Option<String>,
}

pub async fn refresh_images(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(post_id): Path<i32>,
    ApiQuery(query): ApiQuery<RefreshImagesQuery>,
) -> Result<Json<PostRead>, AppError> {
    require_admin(&headers, &state.settings)?;
    let post = crud::get_post(&state.db, post_id)
        .await?
        .ok_or_else(|| AppError::not_found("Post não encontrado"))?;

    let topic = query
        .keyword
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| extract_clean_keyword(&post.title, &post.tags));
    let urls = image_urls(&state.http, &state.settings, Some(&state.db), &topic, &post.tags, 3).await;
    let cleaned = strip_markdown_images(&post.content);
    let (with_imgs, _) = insert_images(&cleaned, &urls, &post.title);
    let final_content = add_attribution(&with_imgs, &urls);
    let new_cover = urls
        .first()
        .map(String::as_str)
        .or(post.cover_image.as_deref());

    let updated = crud::set_post_content_and_cover(&state.db, post_id, &final_content, new_cover)
        .await?
        .ok_or_else(|| AppError::not_found("Post não encontrado"))?;
    Ok(Json(updated))
}

pub async fn regenerate_kit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(post_id): Path<i32>,
) -> Result<Json<PostRead>, AppError> {
    require_admin(&headers, &state.settings)?;
    let post = crud::get_post(&state.db, post_id)
        .await?
        .ok_or_else(|| AppError::not_found("Post não encontrado"))?;
    let kit = state.ai.generate_kit(&post.title).await;
    let updated = crud::update_post(
        &state.db,
        post_id,
        &PostUpdate {
            kit_recommendations: Some(kit),
            ..Default::default()
        },
    )
    .await?
    .ok_or_else(|| AppError::not_found("Post não encontrado"))?;
    Ok(Json(updated))
}

pub async fn delete_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(post_id): Path<i32>,
) -> Result<StatusCode, AppError> {
    require_admin(&headers, &state.settings)?;
    if !crud::delete_post(&state.db, post_id).await? {
        return Err(AppError::not_found("Post não encontrado"));
    }
    Ok(StatusCode::NO_CONTENT)
}
