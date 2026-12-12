from functools import lru_cache

from pydantic_settings import BaseSettings, SettingsConfigDict


class Settings(BaseSettings):
    model_config = SettingsConfigDict(
        env_file=".env",
        env_file_encoding="utf-8",
        extra="ignore",
    )

    environment: str = "development"

    admin_key: str = ""
    # Nome de usuário do painel (rota obscura no worker, ver worker/worker.js).
    admin_username: str = "admin"
    # Hash bcrypt da senha do painel admin, usado só como fallback quando ainda
    # não há senha salva no banco; se vazio, aceita o próprio ADMIN_KEY (legado).
    admin_password_hash: str = ""
    # Duração da sessão do painel admin (em horas); o token expirado exige novo login
    admin_session_hours: int = 24

    # Origins (separadas por vírgula) autorizadas no CORS.
    # O frontend (workers.dev/Pages/Netlify) além do dev local.
    cors_origins: str = (
        "https://blog-turismo-api.lucasemmanuel2005.workers.dev,"
        "http://localhost:8000,http://127.0.0.1:8000"
    )

    database_url: str = ""

    ai_base_url: str = ""
    ai_api_key: str = ""
    ai_model: str = ""
    ai_language: str = "pt-BR"

    # Provedor secundário opcional (OpenRouter/outro)
    ai_secondary_base_url: str = ""
    ai_secondary_api_key: str = ""
    ai_secondary_model: str = ""

    # Provedor reserva (ex.: Groq grátis) usado quando o principal falha
    ai_fallback_base_url: str = ""
    ai_fallback_api_key: str = ""
    ai_fallback_model: str = ""

    # Provedores gratuitos extras (fail-open): GitHub Models e Cloudflare Workers AI
    github_models_token: str = ""
    github_models_model: str = "gpt-4o-mini"
    cf_ai_account_id: str = ""
    cf_ai_api_token: str = ""
    cf_ai_model: str = "@cf/meta/llama-3.1-8b-instruct"

    publish_interval_minutes: int = 10
    max_posts_per_day: int = 2

    # Segundo cérebro: arquivo que acumula fatos de cada destino/tema
    memory_file: str = "blog-memory.json"
    # Temas usados na geração diária automática (separados por vírgula)
    daily_topics: str = ""
    # Lista de temas escolhida dinamicamente por tendências (cache diário)
    topics_cache_file: str = "trends-cache.json"
    # Google Trends: país usado na consulta (BR, US, PT, AR, ...)
    trends_country: str = "BR"
    # Reserva de tendências: chave grátis do NewsAPI.org (se Google Trends bloquear)
    news_api_key: str = ""
    # Valida as imagens antes de salvar (troca por fallback se não houver foto)
    validate_images: bool = True

    # Instagram Graph API (opcional; se vazio, publicação no IG é ignorada)
    ig_user_id: str = ""
    ig_access_token: str = ""
    site_url: str = "https://blog-turismo-api.lucasemmanuel2005.workers.dev"


@lru_cache
def get_settings() -> Settings:
    return Settings()