use std::env;

pub const DEFAULT_CORS_ORIGINS: &str =
    "https://blog-turismo-api.lucasemmanuel2005.workers.dev,http://localhost:8000,http://127.0.0.1:8000";
pub const DEFAULT_SITE_URL: &str = "https://blog-turismo-api.lucasemmanuel2005.workers.dev";

#[derive(Clone)]
pub struct Settings {
    pub environment: String,
    pub host: String,
    pub port: u16,
    pub admin_key: String,
    pub cors_origins: String,
    pub database_url: String,

    pub ai_base_url: String,
    pub ai_api_key: String,
    pub ai_model: String,
    pub ai_language: String,

    pub ai_secondary_base_url: String,
    pub ai_secondary_api_key: String,
    pub ai_secondary_model: String,

    pub ai_fallback_base_url: String,
    pub ai_fallback_api_key: String,
    pub ai_fallback_model: String,

    pub github_models_token: String,
    pub github_models_model: String,
    pub github_models_base_url: String,

    pub cf_ai_account_id: String,
    pub cf_ai_api_token: String,
    pub cf_ai_model: String,
    pub cf_ai_base_url: String,

    pub publish_interval_minutes: u64,
    pub max_posts_per_day: usize,

    pub memory_file: String,
    pub daily_topics: String,
    pub topics_cache_file: String,
    pub trends_country: String,
    pub news_api_key: String,
    pub validate_images: bool,
    pub wikimedia_api_url: String,
    pub openverse_api_url: String,
    pub pexels_api_key: String,
    pub pexels_api_url: String,
    pub pixabay_api_key: String,
    pub pixabay_api_url: String,
    pub cf_ai_image_model: String,
    pub cf_ai_image_api_url: String,
    pub public_api_url: String,
    pub site_url: String,
}

/// Manual Debug: secrets (keys/tokens/database URL) are never printed,
/// so a stray `{:?}` in a log line cannot leak credentials.
impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("environment", &self.environment)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("admin_key", &"<redacted>")
            .field("cors_origins", &self.cors_origins)
            .field("database_url", &"<redacted>")
            .field("ai_base_url", &self.ai_base_url)
            .field("ai_api_key", &"<redacted>")
            .field("ai_model", &self.ai_model)
            .field("ai_secondary_api_key", &"<redacted>")
            .field("ai_fallback_api_key", &"<redacted>")
            .field("github_models_token", &"<redacted>")
            .field("cf_ai_api_token", &"<redacted>")
            .field("news_api_key", &"<redacted>")
            .field("pexels_api_key", &"<redacted>")
            .field("pixabay_api_key", &"<redacted>")
            .field("site_url", &self.site_url)
            .finish_non_exhaustive()
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            environment: String::new(),
            host: "0.0.0.0".to_string(),
            port: 8000,
            admin_key: String::new(),
            cors_origins: DEFAULT_CORS_ORIGINS.to_string(),
            database_url: String::new(),

            ai_base_url: String::new(),
            ai_api_key: String::new(),
            ai_model: String::new(),
            ai_language: "pt-BR".to_string(),

            ai_secondary_base_url: String::new(),
            ai_secondary_api_key: String::new(),
            ai_secondary_model: String::new(),

            ai_fallback_base_url: String::new(),
            ai_fallback_api_key: String::new(),
            ai_fallback_model: String::new(),

            github_models_token: String::new(),
            github_models_model: "gpt-4o-mini".to_string(),
            github_models_base_url: "https://models.inference.ai.azure.com".to_string(),

            cf_ai_account_id: String::new(),
            cf_ai_api_token: String::new(),
            cf_ai_model: "@cf/meta/llama-3.1-8b-instruct".to_string(),
            cf_ai_base_url: String::new(),

            publish_interval_minutes: 10,
            max_posts_per_day: 4,

            memory_file: "blog-memory.json".to_string(),
            daily_topics: String::new(),
            topics_cache_file: "trends-cache.json".to_string(),
            trends_country: "BR".to_string(),
            news_api_key: String::new(),
            validate_images: true,
            wikimedia_api_url: "https://commons.wikimedia.org/w/api.php".to_string(),
            openverse_api_url: "https://api.openverse.org/v1/images/".to_string(),
            pexels_api_key: String::new(),
            pexels_api_url: "https://api.pexels.com/v1/search".to_string(),
            pixabay_api_key: String::new(),
            pixabay_api_url: "https://pixabay.com/api/".to_string(),
            cf_ai_image_model: "@cf/black-forest-labs/flux-1-schnell".to_string(),
            cf_ai_image_api_url: String::new(),
            public_api_url: "https://blog-turismo-api.onrender.com".to_string(),
            site_url: DEFAULT_SITE_URL.to_string(),
        }
    }
}

impl Settings {
    /// True only when ENVIRONMENT was explicitly set to a dev-like value.
    /// Unset environment is NOT dev (fail-closed defaults).
    pub fn is_explicit_dev(&self) -> bool {
        matches!(
            self.environment.trim().to_ascii_lowercase().as_str(),
            "development" | "dev" | "test" | "local"
        )
    }

    pub fn from_env() -> Self {
        let _ = dotenvy::dotenv();
        let mut s = Self::default();

        if let Some(v) = non_empty_env("ENVIRONMENT") {
            s.environment = v;
        }
        if let Some(v) = non_empty_env("HOST") {
            s.host = v;
        }
        if let Some(v) = non_empty_env("PORT").and_then(|p| p.parse::<u16>().ok()) {
            s.port = v;
        }
        s.admin_key = env_or_empty("ADMIN_KEY");
        if let Some(v) = non_empty_env("CORS_ORIGINS") {
            s.cors_origins = v;
        }
        s.database_url = env_or_empty("DATABASE_URL");

        s.ai_base_url = env_or_empty("AI_BASE_URL");
        s.ai_api_key = env_or_empty("AI_API_KEY");
        s.ai_model = env_or_empty("AI_MODEL");
        if let Some(v) = non_empty_env("AI_LANGUAGE") {
            s.ai_language = v;
        }

        s.ai_secondary_base_url = env_or_empty("AI_SECONDARY_BASE_URL");
        s.ai_secondary_api_key = env_or_empty("AI_SECONDARY_API_KEY");
        s.ai_secondary_model = env_or_empty("AI_SECONDARY_MODEL");

        s.ai_fallback_base_url = env_or_empty("AI_FALLBACK_BASE_URL");
        s.ai_fallback_api_key = env_or_empty("AI_FALLBACK_API_KEY");
        s.ai_fallback_model = env_or_empty("AI_FALLBACK_MODEL");

        s.github_models_token = env_or_empty("GITHUB_MODELS_TOKEN");
        if let Some(v) = non_empty_env("GITHUB_MODELS_MODEL") {
            s.github_models_model = v;
        }

        // Canonical names for the user: CLOUDFLARE_ACCOUNT_ID +
        // CLOUDFLARE_WORKERS_AI_TOKEN (Render env). CF_AI_* kept as alias.
        s.cf_ai_account_id = non_empty_env("CLOUDFLARE_ACCOUNT_ID")
            .unwrap_or_else(|| env_or_empty("CF_AI_ACCOUNT_ID"));
        s.cf_ai_api_token = non_empty_env("CLOUDFLARE_WORKERS_AI_TOKEN")
            .unwrap_or_else(|| env_or_empty("CF_AI_API_TOKEN"));
        if let Some(v) = non_empty_env("CF_AI_MODEL") {
            s.cf_ai_model = v;
        }

        if let Some(v) =
            non_empty_env("PUBLISH_INTERVAL_MINUTES").and_then(|n| n.parse::<u64>().ok())
        {
            s.publish_interval_minutes = v;
        }
        if let Some(v) = non_empty_env("MAX_POSTS_PER_DAY").and_then(|n| n.parse::<usize>().ok()) {
            s.max_posts_per_day = v;
        }

        if let Some(v) = non_empty_env("MEMORY_FILE") {
            s.memory_file = v;
        }
        s.daily_topics = env_or_empty("DAILY_TOPICS");
        if let Some(v) = non_empty_env("TOPICS_CACHE_FILE") {
            s.topics_cache_file = v;
        }
        if let Some(v) = non_empty_env("TRENDS_COUNTRY") {
            s.trends_country = v;
        }
        s.news_api_key = env_or_empty("NEWS_API_KEY");
        if let Some(v) = non_empty_env("VALIDATE_IMAGES") {
            s.validate_images = parse_bool(&v, true);
        }
        if let Some(v) = non_empty_env("WIKIMEDIA_API_URL") {
            s.wikimedia_api_url = v;
        }
        if let Some(v) = non_empty_env("OPENVERSE_API_URL") {
            s.openverse_api_url = v;
        }
        // Optional free stock-photo keys: without them those fallback
        // layers are skipped silently. Never hardcode keys here.
        s.pexels_api_key = env_or_empty("PEXELS_API_KEY");
        if let Some(v) = non_empty_env("PEXELS_API_URL") {
            s.pexels_api_url = v;
        }
        s.pixabay_api_key = env_or_empty("PIXABAY_API_KEY");
        if let Some(v) = non_empty_env("PIXABAY_API_URL") {
            s.pixabay_api_url = v;
        }
        // AI cover fallback uses CLOUDFLARE_ACCOUNT_ID +
        // CLOUDFLARE_WORKERS_AI_TOKEN (aliases CF_AI_ACCOUNT_ID/CF_AI_API_TOKEN).
        if let Some(v) = non_empty_env("CF_AI_IMAGE_MODEL") {
            s.cf_ai_image_model = v;
        }
        if let Some(v) = non_empty_env("CF_AI_IMAGE_API_URL") {
            s.cf_ai_image_api_url = v;
        }
        if let Some(v) = non_empty_env("PUBLIC_API_URL") {
            s.public_api_url = v.trim_end_matches('/').to_string();
        }
        if let Some(v) = non_empty_env("SITE_URL") {
            s.site_url = v;
        }

        s
    }

    pub fn cors_origin_list(&self) -> Vec<String> {
        self.cors_origins
            .split(',')
            .map(str::trim)
            .filter(|o| !o.is_empty())
            .map(ToString::to_string)
            .collect()
    }
}

fn env_or_empty(key: &str) -> String {
    env::var(key).unwrap_or_default().trim().to_string()
}

fn non_empty_env(key: &str) -> Option<String> {
    let val = env::var(key).ok()?;
    let trimmed = val.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn parse_bool(raw: &str, default: bool) -> bool {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => true,
        "0" | "false" | "no" | "off" => false,
        _ => default,
    }
}
