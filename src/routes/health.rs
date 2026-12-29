use std::time::Instant;

use axum::{extract::State, Json};
use chrono::Duration;
use serde_json::{json, Value};

use crate::{
    crud,
    error::AppError,
    state::AppState,
    timeutil::utcnow,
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

/// Public summary of the stored `last_generation` payload: only whether it
/// succeeded and when. The stored `detalhe` (raw provider/parse error) and
/// any other internal field never leave the server.
fn summarize_last_generation(raw: Option<&str>) -> Value {
    let Some(parsed) = raw.and_then(|s| serde_json::from_str::<Value>(s).ok()) else {
        return Value::Null;
    };
    let Some(ok) = parsed.get("ok").and_then(Value::as_bool) else {
        return Value::Null;
    };
    let em = parsed
        .get("em")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty());
    match em {
        Some(em) => json!({ "ok": ok, "em": em }),
        None => json!({ "ok": ok }),
    }
}

/// Public, reduced blog health: overall status, published/scheduled post
/// counts, pending topic-queue count, and a summary of the last generation.
/// Internal details (AI configuration, draft counts, problem descriptions,
/// raw provider errors, latest post slug) are used only to compute `status`
/// and are not exposed.
pub async fn health_blog(State(state): State<AppState>) -> Result<Json<Value>, AppError> {
    let posts = crud::count_posts_by_status(&state.db).await?;
    let fila = crud::count_queue_by_status(&state.db).await?;
    let ultimo = crud::latest_published_post_summary(&state.db).await?;
    let ultima_geracao_raw = crud::get_setting(&state.db, "last_generation").await?;
    let ultima_geracao = summarize_last_generation(ultima_geracao_raw.as_deref());

    let pending = fila.get("pending").copied().unwrap_or(0)
        + fila.get("processing").copied().unwrap_or(0);
    let drafts = crud::count_never_published_drafts(&state.db).await?;
    let last_generation_failed = ultima_geracao.get("ok").and_then(Value::as_bool) == Some(false);
    let stale_last_post = matches!(
        ultimo,
        Some((_, Some(published_at))) if utcnow() - published_at > Duration::hours(30)
    );

    let problema = !state.ai.available()
        || pending == 0
        || drafts > 3
        || stale_last_post
        || last_generation_failed;

    Ok(Json(json!({
        "status": if problema { "problema" } else { "ok" },
        "posts": {
            "published": posts.get("published").copied().unwrap_or(0),
            "scheduled": posts.get("scheduled").copied().unwrap_or(0),
        },
        "fila_temas": {
            "pending": pending,
        },
        "ultima_geracao": ultima_geracao,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_generation_summary_never_exposes_raw_detail() {
        let raw = r#"{"ok": false, "em": "2026-12-25T10:00:00Z", "detalhe": "provider 429: quota exceeded for key abc"}"#;
        let summary = summarize_last_generation(Some(raw));
        assert_eq!(summary["ok"], false);
        assert_eq!(summary["em"], "2026-12-25T10:00:00Z");
        assert!(summary.get("detalhe").is_none());
        assert!(!summary.to_string().contains("quota"));
    }

    #[test]
    fn last_generation_summary_handles_missing_or_garbage() {
        assert_eq!(summarize_last_generation(None), Value::Null);
        assert_eq!(summarize_last_generation(Some("not json")), Value::Null);
        assert_eq!(
            summarize_last_generation(Some(r#"{"detalhe": "x"}"#)),
            Value::Null
        );
        assert_eq!(
            summarize_last_generation(Some(r#"{"ok": true}"#)),
            json!({ "ok": true })
        );
    }
}
