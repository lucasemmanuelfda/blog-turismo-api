use axum::{
    extract::{Path, State},
    http::{header, StatusCode},
    response::IntoResponse,
};

use crate::crud;
use crate::services::images::decode_base64_pub;
use crate::state::AppState;

/// Serves an AI-generated illustrative cover stored in app_settings by
/// the image fallback chain (see services::images::ai_generated_cover).
/// Content-addressed id, so it can be cached forever.
pub async fn ai_image(
    State(state): State<AppState>,
    Path(file): Path<String>,
) -> impl IntoResponse {
    let Some(id) = file.strip_suffix(".jpg") else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    let Ok(Some(b64)) = crud::get_setting(&state.db, &format!("ai_image:{id}")).await else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    let Some(jpeg) = decode_base64_pub(&b64) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    // Only ever serve a real JPEG of sane size, whatever is in the DB.
    if !(10_000..=5_000_000).contains(&jpeg.len())
        || jpeg.first() != Some(&0xFF)
        || jpeg.get(1) != Some(&0xD8)
    {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
            (
                header::CACHE_CONTROL,
                "public, max-age=31536000, immutable",
            ),
        ],
        jpeg,
    )
        .into_response()
}
