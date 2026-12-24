use reqwest::Client;

use crate::{config::Settings, db::DbPool, services::ai::AiService};

#[derive(Clone)]
pub struct AppState {
    pub db: DbPool,
    pub settings: Settings,
    pub http: Client,
    pub ai: AiService,
}

impl AppState {
    pub fn new(db: DbPool, settings: Settings) -> Self {
        let http = Client::builder()
            .user_agent(crate::services::images::USER_AGENT)
            .build()
            .expect("failed to build reqwest client");
        let ai = AiService::from_settings(http.clone(), &settings);
        Self {
            db,
            settings,
            http,
            ai,
        }
    }

    pub fn with_ai(mut self, ai: AiService) -> Self {
        self.ai = ai;
        self
    }
}
