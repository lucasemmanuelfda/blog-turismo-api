use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use std::time::Instant;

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
            catalog_travel_meta, mark_topic_generated, mark_topic_skipped, pick_next_topic,
            record_topic_failure, seed_topic_queue,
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

    // Post novo já nasce com os programas padrão verificados (Aviasales
    // com aeroporto-âncora, Airalo internacional); sem isso a geração
    // publicava sem link de afiliado e só a ativação manual resolvia.
    let mut travel_meta = opts.travel_meta_override.unwrap_or_default();
    travel_meta.fill_default_programs(&utcnow().format("%Y-%m-%d").to_string());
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

/// Teto por janela de geração: tenta tema após tema até publicar, mas sem
/// loop infinito nem custo de IA sem limite. 6 temas e não começar uma nova
/// tentativa depois de 8 min (o workflow espera 600s por chamada).
pub const MAX_GENERATION_ATTEMPTS: usize = 6;
pub const GENERATION_BUDGET_SECS: u64 = 480;

fn budget_exhausted(start: Instant, attempts: usize) -> bool {
    attempts >= MAX_GENERATION_ATTEMPTS
        || (attempts > 0 && start.elapsed().as_secs() >= GENERATION_BUDGET_SECS)
}

/// Gera 1 post da fila tentando até publicar (publish=true) ou gerar
/// rascunho válido (publish=false) DENTRO da mesma janela: tema repetido,
/// fallback genérico, rascunho barrado no validador e falha transitória de
/// IA não encerram a janela — o próximo tema da fila é tentado na hora.
/// Só desiste no teto de tentativas/tempo, com erro visível (nunca sucesso
/// silencioso sem post). Temas já tentados são excluídos da janela para a
/// falha transitória (que volta a 'pending') não ser repescada em loop.
pub async fn generate_from_queue(state: &AppState, publish: bool) -> Result<PostRead, AppError> {
    generate_from_queue_budget(state, publish, Instant::now(), 0).await
}

async fn generate_from_queue_budget(
    state: &AppState,
    publish: bool,
    start: Instant,
    attempts_start: usize,
) -> Result<PostRead, AppError> {
    let mut attempts = attempts_start;
    let mut tried_ids: Vec<i32> = Vec::new();
    let mut last_reason = String::from("nenhum tema tentado");

    loop {
        if budget_exhausted(start, attempts) {
            let msg = format!(
                "Janela de geração esgotou {attempts} tentativas sem publicar. Último motivo: {last_reason}"
            );
            register_generation(state, false, &msg).await;
            return Err(AppError::bad_gateway(msg));
        }
        let mut item = pick_next_topic(&state.db, true, &tried_ids).await?;
        if item.is_none() {
            seed_topic_queue(&state.db).await?;
            item = pick_next_topic(&state.db, true, &tried_ids).await?;
        }
        let Some(item) = item else {
            let msg = format!(
                "Fila de temas sem candidato válido nesta janela ({attempts} tentativas). Último motivo: {last_reason}"
            );
            register_generation(state, false, &msg).await;
            return Err(AppError::service_unavailable(msg));
        };
        attempts += 1;
        tried_ids.push(item.id);

        // Catálogo atual vence a linha antiga da fila (IATA corrigido
        // depois do seed, ex.: Auckland SYD -> AKL, Cairo DOH -> CAI).
        let (is_international, iata_code) =
            match catalog_travel_meta(&item.destination, &item.country) {
                Some((intl, iata)) => (intl, iata.to_string()),
                None => (item.is_international, item.iata_code.clone()),
            };
        let tmeta = TravelMeta {
            is_international,
            iata_code,
            ..Default::default()
        };

        match generate_and_persist_post(
            state,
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
                    let _ = crud::delete_post(&state.db, post.id).await;
                    let outcome = record_topic_failure(&state.db, item.id).await?;
                    last_reason = match outcome {
                        Some((n, true)) => format!(
                            "IA caiu no conteúdo genérico; tema '{}' aposentado após {n} tentativas",
                            item.topic
                        ),
                        Some((n, false)) => format!(
                            "IA caiu no conteúdo genérico no tema '{}' (tentativa {n})",
                            item.topic
                        ),
                        None => format!("IA caiu no conteúdo genérico no tema '{}'", item.topic),
                    };
                    tracing::warn!(reason = %last_reason, attempts, "Tentando próximo tema na mesma janela");
                    continue;
                }
                let (_actions, validation) = autofix_and_validate_post(&state.db, &mut post).await?;
                if publish && !is_publishable(&validation) {
                    // Rascunho barrado não conta como post da janela: tema
                    // consumido, rascunho fica para revisão e o próximo
                    // tema é tentado agora, não no próximo horário.
                    let issues = publish_blocking_issues(&validation);
                    mark_topic_generated(&state.db, item.id, post.id).await?;
                    last_reason = format!(
                        "post '{}' barrado na validação: {}",
                        post.slug,
                        issues.join("; ")
                    );
                    tracing::warn!(reason = %last_reason, attempts, "Tentando próximo tema na mesma janela");
                    continue;
                }
                let final_post = if publish {
                    crud::publish_post(&state.db, post.id).await?.unwrap_or(post)
                } else {
                    post
                };
                mark_topic_generated(&state.db, item.id, final_post.id).await?;
                register_generation(
                    state,
                    true,
                    &format!(
                        "{} após {attempts} tentativa(s): {}",
                        if publish { "post publicado" } else { "post gerado (rascunho)" },
                        final_post.slug
                    ),
                )
                .await;
                return Ok(final_post);
            }
            Err(AppError::Conflict(reason)) => {
                mark_topic_skipped(&state.db, item.id).await?;
                last_reason = reason;
                tracing::warn!(topic = %item.topic, reason = %last_reason, attempts, "Tema repetido pulado; tentando próximo na mesma janela");
            }
            Err(err) => {
                let outcome = record_topic_failure(&state.db, item.id).await.ok().flatten();
                let suffix = match outcome {
                    Some((n, true)) => format!(" (tema aposentado após {n} tentativas)"),
                    Some((n, false)) => format!(" (tentativa {n})"),
                    None => String::new(),
                };
                last_reason = format!("{}: {err}{suffix}", item.topic);
                tracing::warn!(reason = %last_reason, attempts, "Falha transitória; tentando próximo tema na mesma janela");
            }
        }
    }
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
    Ok(Json(generate_from_queue(&state, query.publish).await?))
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
        .min(state.settings.max_posts_per_day)
        .max(1);
    let now = utcnow();
    let start = Instant::now();
    let mut attempts = 0usize;
    let mut last_reason = String::from("nenhum candidato tentado");
    let mut selected: Vec<String> = Vec::new();
    let mut posts = Vec::new();

    // Tenta candidato após candidato até completar o lote: repetido,
    // fallback, rascunho barrado e falha de IA não encerram a janela.
    for candidate in topics {
        if posts.len() >= limit || budget_exhausted(start, attempts) {
            break;
        }
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(existing) = find_duplicate_topic(&state.db, trimmed, None).await? {
            last_reason = format!("tema diário repetido '{trimmed}': já existe {existing}");
            tracing::info!(reason = %last_reason, "Pulando para o próximo candidato");
            continue;
        }
        if let Some(existing) = find_cannibalizing_in_topics(&selected, trimmed, 0.60) {
            last_reason = format!("tema diário repetido no lote '{trimmed}': já selecionado '{existing}'");
            continue;
        }
        selected.push(trimmed.to_string());
        attempts += 1;
        let scheduled_at = if query.publish {
            Some(now + Duration::hours(24 + (posts.len() as i64) * 6))
        } else {
            None
        };
        match generate_and_persist_post(
            &state,
            PersistPostOptions {
                topic: trimmed,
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
            Ok(post) => {
                if is_fallback_content(&post.content) {
                    let _ = crud::delete_post(&state.db, post.id).await;
                    last_reason = format!("IA caiu no conteúdo genérico no tema '{trimmed}'");
                    continue;
                }
                if query.publish && post.status != PostStatus::Scheduled {
                    last_reason = format!(
                        "post '{}' não ficou agendado (validação); tentando próximo tema",
                        post.slug
                    );
                    continue;
                }
                posts.push(post);
            }
            Err(e) => {
                last_reason = format!("{trimmed}: {e}");
                tracing::warn!(reason = %last_reason, attempts, "Tentando próximo candidato na mesma janela");
            }
        }
    }

    // Candidatos do dia esgotados sem completar: a fila global de destinos
    // é a rota segura que já existe — gera dela em vez de desistir.
    while posts.len() < limit && !budget_exhausted(start, attempts) {
        attempts += 1;
        match generate_from_queue_budget(&state, query.publish, start, attempts).await {
            Ok(post) => posts.push(post),
            Err(e) => {
                last_reason = e.to_string();
                break;
            }
        }
    }

    if posts.len() < limit {
        let msg = format!(
            "Geração diária não completou: {}/{} posts após {attempts} tentativas. Último motivo: {last_reason}",
            posts.len(),
            limit
        );
        register_generation(&state, false, &msg).await;
        return Err(AppError::bad_gateway(msg));
    }
    register_generation(
        &state,
        true,
        &format!("geração diária: {} post(s) após {attempts} tentativa(s)", posts.len()),
    )
    .await;
    Ok(Json(posts))
}
