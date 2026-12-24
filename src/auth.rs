use axum::http::{header::AUTHORIZATION, HeaderMap};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::{config::Settings, error::AppError};

/// Extracts the Bearer token from the `Authorization` header (case-insensitive scheme).
pub fn extract_bearer(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = raw.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("bearer") {
        let tok = token.trim();
        if !tok.is_empty() {
            return Some(tok);
        }
    }
    None
}

/// Constant-time comparison hashing both sides with SHA-256 first to prevent length-leak side channels.
pub fn constant_time_eq_secret(a: &str, b: &str) -> bool {
    let ha = Sha256::digest(a.as_bytes());
    let hb = Sha256::digest(b.as_bytes());
    bool::from(ha.ct_eq(&hb))
}

pub fn is_admin(headers: &HeaderMap, settings: &Settings) -> bool {
    if settings.admin_key.is_empty() {
        return false;
    }
    match extract_bearer(headers) {
        Some(token) => constant_time_eq_secret(token, &settings.admin_key),
        None => false,
    }
}

/// Fail-closed in production when `ADMIN_KEY` is empty; open only in non-production without key.
pub fn require_admin(headers: &HeaderMap, settings: &Settings) -> Result<(), AppError> {
    if settings.admin_key.is_empty() {
        if settings.environment.eq_ignore_ascii_case("production") {
            return Err(AppError::unauthorized(
                "ADMIN_KEY não configurada em produção",
            ));
        }
        return Ok(());
    }
    if is_admin(headers, settings) {
        return Ok(());
    }
    Err(AppError::unauthorized(
        "Credenciais de administrador inválidas",
    ))
}
