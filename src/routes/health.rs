use std::time::Instant;

use axum::{extract::State, Json};
use chrono::Duration;
use serde_json::{json, Value};

use crate::{
    crud,
    error::AppError,
    state::AppState,
    timeutil::{format_iso, utcnow},
};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub async fn root(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "app": "Blog Turismo",
        "docs": "/docs",
        "health": "/health",
        "environment": state.settings.environment,
        "runtime": "rust"
    }))
}

pub async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

pub async fn health_ready(State(state): State<AppState>) -> Result<Json<Value>, AppError> {
    let start = Instant::now();
    match state.db.ping().await {
        Ok(()) => {
            let latency_ms = (start.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;
            Ok(Json(json!({
                "status": "ready",
                "database": "connected",
                "latency_ms": latency_ms,
                "version": APP_VERSION,
            })))
        }
        Err(exc) => Err(AppError::service_unavailable(format!(
            "Database unreachable: {exc}"
        ))),
    }
}

pub async fn health_blog(State(state): State<AppState>) -> Result<Json<Value>, AppError> {
    let mut problemas: Vec<String> = Vec::new();
    let posts = crud::count_posts_by_status(&state.db).await?;
    let fila = crud::count_queue_by_status(&state.db).await?;
    let ultimo = crud::latest_published_post_summary(&state.db).await?;
    let ultima_geracao = crud::get_setting(&state.db, "last_generation").await?;

    if !state.ai.available() {
        problemas.push("IA principal não configurada (AI_API_KEY/AI_MODEL)".to_string());
    }
    if fila.get("pending").copied().unwrap_or(0) == 0 {
        problemas.push("Fila de temas sem nenhum tema pendente".to_string());
    }
    let drafts = posts.get("draft").copied().unwrap_or(0);
    if drafts > 3 {
        problemas.push(format!("{drafts} rascunhos acumulados sem publicar"));
    }
    let ultimo_post = match ultimo {
        Some((slug, Some(published_at))) => {
            if utcnow() - published_at > Duration::hours(30) {
                problemas.push(format!(
                    "Sem post novo há mais de 30h (último: {})",
                    format_iso(&published_at)
                ));
            }
            json!({
                "slug": slug,
                "published_at": format_iso(&published_at),
            })
        }
        _ => Value::Null,
    };
    if let Some(ref gen) = ultima_geracao {
        if gen.contains("\"ok\": false") || gen.contains("\"ok\":false") {
            problemas.push(format!("Última geração falhou: {gen}"));
        }
    }

    Ok(Json(json!({
        "status": if problemas.is_empty() { "ok" } else { "problema" },
        "problemas": problemas,
        "posts": posts,
        "fila_temas": fila,
        "ultimo_post": ultimo_post,
        "ultima_geracao": ultima_geracao,
        "ia_configurada": state.ai.available(),
        "ia_reserva_configurada": state.ai.fallback_available(),
    })))
}
