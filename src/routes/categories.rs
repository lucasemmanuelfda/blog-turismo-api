use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};

use crate::{
    auth::require_admin,
    crud,
    error::{ApiJson, AppError},
    schemas::{CategoryCreate, CategoryRead},
    state::AppState,
};

pub async fn list_categories(State(state): State<AppState>) -> Result<Json<Vec<CategoryRead>>, AppError> {
    let cats = crud::list_categories(&state.db).await?;
    Ok(Json(cats))
}

pub async fn create_category(
    State(state): State<AppState>,
    headers: HeaderMap,
    ApiJson(data): ApiJson<CategoryCreate>,
) -> Result<(StatusCode, Json<CategoryRead>), AppError> {
    require_admin(&headers, &state.settings)?;
    data.validate()?;
    let cat = crud::get_or_create_category(&state.db, data.name.trim(), data.description.as_deref())
        .await?;
    Ok((StatusCode::CREATED, Json(cat)))
}
