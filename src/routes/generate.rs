use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{Duration, NaiveDateTime};
use serde::Deserialize;
use serde_json::json;

use crate::{
    auth::require_admin,
    crud,
    error::{ApiJson, ApiQuery, AppError},
    schemas::{GenerateRequest, GenerateResponse, PostCreate, PostRead, PostStatus, TravelMeta},
    services::{
        ai::{
            get_reflexion_rules, is_fallback_content, record_reflexion_feedback, TravelPostRequest,
        },
        cannibalization::{
            find_cannibalizing_in_topics, find_cannibalizing_post, find_duplicate_topic,
        },
        destinations::{
            mark_topic_generated, mark_topic_skipped, pick_next_topic, record_topic_failure,
            seed_topic_queue,
        },
        images::{add_attribution, image_urls, insert_images},
        memory,
        trends::{daily_candidates, SEED_TOPICS},
        validator::{
            autofix_and_validate_post, autofix_content, classify_category_name, is_publishable,
            publish_blocking_issues, truncate_title, validate_candidate,
        },
    },
    state::AppState,
    timeutil::{format_iso, utcnow},
};

pub async fn register_generation(state: &AppState, ok: bool, detail: &str) {
    let clipped: String = detail.chars().take(300).collect();
    let payload = json!({
        "ok": ok,
        "em": format_iso(&utcnow()),
        "detalhe": clipped
    })
    .to_string();
    let _ = crud::set_setting(&state.db, "last_generation", &payload).await;
}

pub struct PersistPostOptions<'a> {
    pub topic: &'a str,
    pub category_name: Option<&'a str>,
    pub scheduled_at: Option<NaiveDateTime>,
    pub provider: &'a str,
    pub language: Option<&'a str>,
    pub target_audience: Option<&'a str>,
    pub travel_meta_override: Option<TravelMeta>,
    /// Owner override (manual route `force=true` / CLI `--force`): skip the
    /// duplicate guard. Automatic routes always pass `false`.
    pub force: bool,
    /// Set when the topic came from the queue, so the guard does not compare
    /// it against the queue itself (see `find_duplicate_topic`).
    pub queue_id: Option<i32>,
}

/// Duplicate guard shared by every generation route: a near-duplicate topic
/// (or generated title) is held with a 409 naming the existing item instead
/// of becoming another published post.
async fn ensure_not_duplicate(
    state: &AppState,
    topic: &str,
    queue_id: Option<i32>,
) -> Result<(), AppError> {
    if let Some(existing) = find_duplicate_topic(&state.db, topic, queue_id).await? {
        tracing::warn!(topic = topic, existing = %existing, "Geracao segurada: tema repetido");
        return Err(AppError::conflict(format!(
            "Tema repetido segurado: '{topic}' e quase igual a {existing}."
        )));
    }
    Ok(())
}

pub async fn generate_and_persist_post(
    state: &AppState,
    opts: PersistPostOptions<'_>,
) -> Result<PostRead, AppError> {
    let topic = opts.topic;
    if !opts.force {
        ensure_not_duplicate(state, topic, opts.queue_id).await?;
    }
    let category_name = opts.category_name;
    let scheduled_at = opts.scheduled_at;
    let mut category = match category_name {
        Some(name) => Some(crud::get_or_create_category(&state.db, name, None).await?),
        None => None,
    };
    let cat_label = category.as_ref().map(|c| c.name.as_str()).unwrap_or("geral");

    let rules = get_reflexion_rules(&state.db).await;
    let mem_ctx = memory::context_block(&state.db, &state.settings.memory_file, topic).await;

    let data = state
        .ai
        .generate_travel_post(
            &state.settings,
            TravelPostRequest {
                topic,
                category: cat_label,
                language: opts.language,
                target_audience: opts.target_audience,
                provider: opts.provider,
                memory_context: &mem_ctx,
                reflexion_rules: &rules,
            },
        )
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, topic = topic, "Falha ao gerar conteúdo");
            // Keep the real provider/parse cause (clipped) so /health/blog
            // shows why generation failed instead of a generic message.
            let detail: String = e.chars().take(220).collect();
            AppError::bad_gateway(format!(
                "Falha ao gerar conteúdo. Tente novamente mais tarde. Causa: {detail}"
            ))
        })?;

    // Cross-model Reflexion loop (saves up to 5 short rules in app_settings)
    let review = state.ai.review_post_quality(&data.title, &data.content).await;
    if !review.issues.is_empty() {
        record_reflexion_feedback(&state.db, &review.issues).await;
    }

    // Title column is VARCHAR(200): truncate by chars before persisting.
    let title = {
        let t = truncate_title(&data.title);
        if t.is_empty() {
            truncate_title(topic)
        } else {
            t
        }
    };

    // The AI title can converge to an existing post even when the topic
    // passed the guard; hold it before spending on images/persistence.
    if !opts.force {
        ensure_not_duplicate(state, &title, opts.queue_id).await?;
    }

    // Auto-classify when the caller gave no category (validator flags
    // missing_category and the self-audit would have to fix it later).
    if category.is_none() {
        let cat_name = classify_category_name(&title, &data.tags);
        category = Some(crud::get_or_create_category(&state.db, cat_name, None).await?);
    }

    let urls = image_urls(&state.http, &state.settings, Some(&state.db), topic, &data.tags, 3).await;
    let (with_imgs, cover) = insert_images(&data.content, &urls, &title);
    let with_attribution = add_attribution(&with_imgs, &urls);
    // Deterministic autofix (H1, tables, blocked affiliates, alt, credit)
    // before validation/persistence, same fixer the self-audit uses.
    let (final_content, fix_actions) = autofix_content(&with_attribution, &title);
    if !fix_actions.is_empty() {
        tracing::info!(topic = topic, actions = ?fix_actions, "Autofix aplicado antes de persistir");
    }

    let travel_meta = opts.travel_meta_override.unwrap_or_default();
    let mut structured_meta = data.structured_meta.clone();
    // Only HTTPS official sources are publishable metadata.
    structured_meta
        .official_sources
        .retain(|src| src.trim().starts_with("https://"));

    // Validate before scheduling/publishing: blocking issues (fallback,
    // broken markdown/table, blocked affiliate, bad/missing cover, ...)
    // downgrade the post to draft for manual review instead of going live.
    let cover_ref = if cover.is_empty() { None } else { Some(cover.as_str()) };
    let validation = validate_candidate(
        &title,
        &final_content,
        cover_ref,
        category.as_ref().map(|c| c.id),
        &structured_meta,
        &travel_meta,
    )
    .await;
    let publishable = is_publishable(&validation);
    if !publishable {
        tracing::warn!(
            topic = topic,
            issues = ?publish_blocking_issues(&validation),
            "Post gerado com problemas bloqueantes; salvo como rascunho"
        );
    }

    // Never auto-schedule generic fallback or invalid content
    let (final_status, final_scheduled) =
        if is_fallback_content(&final_content) || !publishable {
            (PostStatus::Draft, None)
        } else if scheduled_at.is_some() {
            (PostStatus::Scheduled, scheduled_at)
        } else {
            (PostStatus::Draft, None)
        };

    let meta_title = truncate_title(if data.meta_title.is_empty() {
        &title
    } else {
        &data.meta_title
    });
    let meta_description = if data.meta_description.is_empty() {
        data.summary.chars().take(155).collect()
    } else {
        data.meta_description.clone()
    };

    let created = crud::create_post(
        &state.db,
        &PostCreate {
            title: title.clone(),
            summary: data.summary.clone(),
            content: final_content,
            cover_image: cover_ref.map(str::to_string),
            status: final_status,
            scheduled_at: final_scheduled,
            keywords: data.keywords.clone(),
            tags: data.tags.clone(),
            kit_recommendations: data.kit_recommendations.clone(),
            travel_meta,
            structured_meta,
            meta_title,
            meta_description,
            category_id: category.as_ref().map(|c| c.id),
            related_post_id: None,
        },
    )
    .await?;

    let cover_opt = if cover.is_empty() {
        None
    } else {
        Some(cover.as_str())
    };
    let prompt_opt = if data.image_prompt.is_empty() {
        None
    } else {
        Some(data.image_prompt.as_str())
    };
    let post = crud::set_post_ai_metadata(&state.db, created.id, cover_opt, prompt_opt, true)
        .await?
        .unwrap_or(created);

    memory::remember(
        &state.db,
        &state.settings.memory_file,
        topic,
        &data.facts,
        &post.title,
        &post.slug,
        category_name,
    )
    .await;

    Ok(post)
}

#[derive(Debug, Deserialize)]
pub struct GeneratePostQuery {
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default)]
    pub force: bool,
}

fn default_provider() -> String {
    "auto".to_string()
}

pub async fn generate_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<GeneratePostQuery>,
    ApiJson(request): ApiJson<GenerateRequest>,
) -> Result<(StatusCode, Json<GenerateResponse>), AppError> {
    require_admin(&headers, &state.settings)?;
    request.validate()?;
    if !matches!(query.provider.as_str(), "auto" | "primary" | "fallback") {
        return Err(AppError::unprocessable(
            "provider inválido: use auto, primary ou fallback",
        ));
    }
    if !state.ai.available() {
        return Err(AppError::service_unavailable(
            "Geração de conteúdo não configurada. Defina AI_API_KEY e AI_MODEL no ambiente.",
        ));
    }
    if query.provider == "fallback" && !state.ai.fallback_available() {
        return Err(AppError::service_unavailable(
            "Provedor reserva (Groq) não configurado no ambiente.",
        ));
    }

    if !query.force {
        if let Some(cannibal) = find_cannibalizing_post(&state.db, &request.topic, 0.60).await? {
            return Err(AppError::conflict(format!(
                "Possível canibalização de palavras-chave com o post existente '{}'. Use force=true para prosseguir.",
                cannibal.title
            )));
        }
    }

    let category_name = match request.category_id {
        Some(cid) => {
            let cat = crud::get_category(&state.db, cid)
                .await?
                .ok_or_else(|| AppError::not_found("Categoria não encontrada"))?;
            Some(cat.name)
        }
        None => None,
    };

    let post = generate_and_persist_post(
        &state,
        PersistPostOptions {
            topic: &request.topic,
            category_name: category_name.as_deref(),
            scheduled_at: request.scheduled_at,
            provider: &query.provider,
            language: request.language.as_deref(),
            target_audience: request.target_audience.as_deref(),
            travel_meta_override: None,
            force: query.force,
            queue_id: None,
        },
    )
    .await?;

    Ok((
        StatusCode::CREATED,
        Json(GenerateResponse {
            post,
            message: "Artigo gerado. Revise antes de publicar.".to_string(),
        }),
    ))
}

pub async fn topics_of_the_day(state: &AppState) -> Vec<String> {
    let queued = memory::queue_topics(
        &state.db,
        &state.settings.memory_file,
        &state.settings.daily_topics,
    )
    .await;
    if !queued.is_empty() {
        return queued;
    }

    let candidates = daily_candidates(&state.http, &state.db, &state.settings).await;
    let evergreen = state
        .ai
        .to_evergreen_topics(&candidates, state.settings.max_posts_per_day + 3)
        .await;
    let mem = memory::load_memory(&state.db, &state.settings.memory_file).await;
    let fresh: Vec<String> = evergreen
        .iter()
        .filter(|t| !mem.topics.contains_key(&memory::topic_key(t)))
        .cloned()
        .collect();
    if !fresh.is_empty() {
        fresh
    } else if !evergreen.is_empty() {
        evergreen
    } else {
        SEED_TOPICS.iter().map(|s| (*s).to_string()).collect()
    }
}

pub async fn topics_preview(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<String>>, AppError> {
    require_admin(&headers, &state.settings)?;
    Ok(Json(topics_of_the_day(&state).await))
}

#[derive(Debug, Deserialize)]
pub struct HourlyQuery {
    #[serde(default = "default_true")]
    pub publish: bool,
}

fn default_true() -> bool {
    true
}

pub async fn generate_hourly(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<HourlyQuery>,
) -> Result<Json<PostRead>, AppError> {
    require_admin(&headers, &state.settings)?;
    if !state.ai.available() {
        return Err(AppError::service_unavailable(
            "Geração de conteúdo não configurada.",
        ));
    }

    // A topic held by the duplicate guard is skipped (not failed) and the
    // next queued topic is tried in the same window, up to a small cap so a
    // run of duplicate titles cannot burn unbounded AI calls.
    let mut skipped_duplicates = 0usize;
    loop {
        let mut item = pick_next_topic(&state.db, true).await?;
        if item.is_none() {
            seed_topic_queue(&state.db).await?;
            item = pick_next_topic(&state.db, true).await?;
        }
        let Some(item) = item else {
            return Err(AppError::service_unavailable(
                "Fila de temas vazia: nenhum tema pendente para gerar.",
            ));
        };

        let tmeta = TravelMeta {
            is_international: item.is_international,
            iata_code: item.iata_code.clone(),
            ..Default::default()
        };

        match generate_and_persist_post(
            &state,
            PersistPostOptions {
                topic: &item.topic,
                category_name: None,
                scheduled_at: None,
                provider: "auto",
                language: None,
                target_audience: None,
                travel_meta_override: Some(tmeta),
                force: false,
                queue_id: Some(item.id),
            },
        )
        .await
        {
            Ok(mut post) => {
                if is_fallback_content(&post.content) {
                    // Clean up dead fallback draft so it doesn't accumulate and trip /health/blog.
                    let _ = crud::delete_post(&state.db, post.id).await;
                    // Count the attempt; after MAX_TOPIC_ATTEMPTS the topic is
                    // retired as 'failed' instead of blocking the queue forever.
                    let outcome = record_topic_failure(&state.db, item.id).await?;
                    let msg = match outcome {
                        Some((attempts, true)) => format!(
                            "IA caiu no conteúdo genérico (fallback); tema aposentado após {attempts} tentativas."
                        ),
                        Some((attempts, false)) => format!(
                            "IA caiu no conteúdo genérico (fallback); tema mantido na fila (tentativa {attempts})."
                        ),
                        None => "IA caiu no conteúdo genérico (fallback).".to_string(),
                    };
                    register_generation(&state, false, &msg).await;
                    return Err(AppError::bad_gateway(msg));
                }
                // Autofix + validate before publishing: blocking issues keep the
                // post as draft (topic still consumed, post awaits review).
                let (_actions, validation) =
                    autofix_and_validate_post(&state.db, &mut post).await?;
                if query.publish && !is_publishable(&validation) {
                    let issues = publish_blocking_issues(&validation);
                    mark_topic_generated(&state.db, item.id, post.id).await?;
                    register_generation(
                        &state,
                        false,
                        &format!(
                            "post salvo como rascunho (validação): {} — {}",
                            post.slug,
                            issues.join("; ")
                        ),
                    )
                    .await;
                    return Ok(Json(post));
                }
                let final_post = if query.publish {
                    crud::publish_post(&state.db, post.id)
                        .await?
                        .unwrap_or(post)
                } else {
                    post
                };
                mark_topic_generated(&state.db, item.id, final_post.id).await?;
                register_generation(
                    &state,
                    true,
                    &format!(
                        "{}: {}",
                        if query.publish {
                            "post publicado"
                        } else {
                            "post gerado (rascunho)"
                        },
                        final_post.slug
                    ),
                )
                .await;
                return Ok(Json(final_post));
            }
            Err(AppError::Conflict(reason)) => {
                // Duplicate topic/title: retire as 'skipped' with the reason
                // in the log/panel detail, then try the next queued topic.
                mark_topic_skipped(&state.db, item.id).await?;
                skipped_duplicates += 1;
                tracing::warn!(topic = %item.topic, reason = %reason, "Tema da fila pulado por repetido");
                if skipped_duplicates >= 3 {
                    register_generation(&state, false, &reason).await;
                    return Err(AppError::conflict(reason));
                }
            }
            Err(err) => {
                // Transient failure returns the claimed topic to 'pending' for
                // the next cron window, counting the attempt; after
                // MAX_TOPIC_ATTEMPTS it is retired as 'failed'.
                let outcome = record_topic_failure(&state.db, item.id).await.ok().flatten();
                let suffix = match outcome {
                    Some((attempts, true)) => {
                        format!(" (tema aposentado após {attempts} tentativas)")
                    }
                    Some((attempts, false)) => format!(" (tentativa {attempts})"),
                    None => String::new(),
                };
                register_generation(
                    &state,
                    false,
                    &format!("{}: {err}{suffix}", item.topic),
                )
                .await;
                return Err(AppError::bad_gateway("Falha ao gerar artigo horário."));
            }
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct DailyQuery {
    pub count: Option<usize>,
    #[serde(default)]
    pub publish: bool,
}

pub async fn generate_daily(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<DailyQuery>,
) -> Result<Json<Vec<PostRead>>, AppError> {
    require_admin(&headers, &state.settings)?;
    if !state.ai.available() {
        return Err(AppError::service_unavailable(
            "Geração de conteúdo não configurada.",
        ));
    }

    let topics = topics_of_the_day(&state).await;
    let limit = query
        .count
        .unwrap_or(state.settings.max_posts_per_day)
        .min(state.settings.max_posts_per_day);
    let now = utcnow();

    let mut valid_topics = Vec::new();
    for candidate in topics {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(existing) = find_duplicate_topic(&state.db, trimmed, None).await? {
            tracing::info!(
                topic = trimmed,
                existing = %existing,
                "Topico diario pulado por repetido"
            );
            continue;
        }
        // Two paraphrases in the same batch must not both be selected:
        // neither is in the DB yet when the batch is chosen.
        if let Some(existing) = find_cannibalizing_in_topics(&valid_topics, trimmed, 0.60) {
            tracing::info!(
                topic = trimmed,
                existing = %existing,
                "Topico diario pulado: repetido dentro do lote"
            );
            continue;
        }
        valid_topics.push(trimmed.to_string());
        if valid_topics.len() >= limit {
            break;
        }
    }

    let mut posts = Vec::new();
    for (i, topic) in valid_topics.into_iter().enumerate() {
        let scheduled_at = if query.publish {
            Some(now + Duration::hours(24 + (i as i64) * 6))
        } else {
            None
        };
        match generate_and_persist_post(
            &state,
            PersistPostOptions {
                topic: &topic,
                category_name: None,
                scheduled_at,
                provider: "auto",
                language: None,
                target_audience: None,
                travel_meta_override: None,
                force: false,
                queue_id: None,
            },
        )
        .await
        {
            Ok(p) => posts.push(p),
            Err(e) => tracing::warn!(topic = %topic, error = %e, "Falha ao gerar post diário"),
        }
    }
    Ok(Json(posts))
}
