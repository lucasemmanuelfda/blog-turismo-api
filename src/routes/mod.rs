pub mod categories;
pub mod generate;
pub mod health;
pub mod images;
pub mod posts;

use axum::{
    http::{
        header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE},
        HeaderValue, Method,
    },
    routing::{get, post},
    Router,
};
use tower_http::{
    cors::{AllowOrigin, CorsLayer},
    trace::TraceLayer,
};

use crate::state::AppState;

pub fn build_router(state: AppState) -> Router {
    let origins: Vec<HeaderValue> = state
        .settings
        .cors_origin_list()
        .into_iter()
        .filter_map(|o| HeaderValue::from_str(&o).ok())
        .collect();

    // No cookies anywhere: admin auth is a Bearer header, so CORS
    // credentials stay off and only the headers the API actually
    // uses are allowed (no mirroring arbitrary requested headers).
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([
            Method::GET,
            Method::HEAD,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([AUTHORIZATION, CONTENT_TYPE, ACCEPT]);

    Router::new()
        .route("/", get(health::root).head(health::root))
        .route("/health", get(health::health).head(health::health))
        .route(
            "/health/ready",
            get(health::health_ready).head(health::health_ready),
        )
        .route("/health/blog", get(health::health_blog))
        .route("/images/ai/{file}", get(images::ai_image))
        // Categories
        .route(
            "/categories",
            get(categories::list_categories).post(categories::create_category),
        )
        // Posts (static routes before dynamic /{slug_or_id})
        .route(
            "/posts",
            get(posts::list_posts).post(posts::create_post),
        )
        .route("/posts/publish-due", post(posts::publish_due))
        .route("/posts/relink", post(posts::relink_posts))
        .route("/posts/cleanup", post(posts::cleanup_posts))
        .route("/posts/self-audit", post(posts::self_audit_posts))
        .route(
            "/posts/refresh-all-images",
            post(posts::refresh_all_images),
        )
        .route(
            "/posts/{id}",
            get(posts::get_post)
                .patch(posts::update_post)
                .delete(posts::delete_post),
        )
        .route("/posts/{id}/publish", post(posts::publish_post))
        .route("/posts/{id}/refresh-images", post(posts::refresh_images))
        .route("/posts/{id}/kit", post(posts::regenerate_kit))
        // Generate
        .route("/generate/post", post(generate::generate_post))
        .route("/generate/topics", get(generate::topics_preview))
        .route("/generate/hourly", post(generate::generate_hourly))
        .route("/generate/daily", post(generate::generate_daily))
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
