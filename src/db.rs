use std::str::FromStr;
use std::time::Duration;

use sqlx::{
    postgres::{PgConnectOptions, PgPoolOptions},
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
    PgPool, SqlitePool,
};
use url::Url;

#[derive(Clone)]
pub enum DbPool {
    Sqlite(SqlitePool),
    Postgres(PgPool),
}

impl DbPool {
    pub fn is_postgres(&self) -> bool {
        matches!(self, Self::Postgres(_))
    }

    pub fn backend_name(&self) -> &'static str {
        match self {
            Self::Sqlite(_) => "SQLite",
            Self::Postgres(_) => "PostgreSQL",
        }
    }

    pub async fn ping(&self) -> Result<(), sqlx::Error> {
        match self {
            Self::Sqlite(p) => {
                sqlx::query("SELECT 1").execute(p).await?;
            }
            Self::Postgres(p) => {
                sqlx::query("SELECT 1").execute(p).await?;
            }
        }
        Ok(())
    }

    pub async fn close(&self) {
        match self {
            Self::Sqlite(p) => p.close().await,
            Self::Postgres(p) => p.close().await,
        }
    }
}

/// Normalizes Python/SQLAlchemy-style database URLs into sqlx-compatible connection strings.
pub fn normalize_database_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "sqlite://./blog.db?mode=rwc".to_string();
    }
    if let Some(rest) = trimmed.strip_prefix("postgresql+psycopg2://") {
        return format!("postgresql://{rest}");
    }
    if let Some(rest) = trimmed.strip_prefix("postgres://") {
        return format!("postgresql://{rest}");
    }
    if let Some(rest) = trimmed.strip_prefix("sqlite:///") {
        if rest == ":memory:" {
            return "sqlite::memory:".to_string();
        }
        return format!("sqlite://{rest}");
    }
    trimmed.to_string()
}

/// Strips non-libpq query params (`pgbouncer`, `connection_limit`, `pool_timeout`)
/// that Prisma/Supabase connection strings sometimes include so `PgConnectOptions` parses cleanly.
pub fn clean_postgres_url(raw: &str) -> String {
    let Ok(mut parsed) = Url::parse(raw) else {
        return raw.to_string();
    };
    let kept: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| {
            !matches!(
                k.as_ref(),
                "pgbouncer" | "connection_limit" | "pool_timeout"
            )
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if kept.len() == parsed.query_pairs().count() {
        return raw.to_string();
    }
    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        parsed.query_pairs_mut().clear().extend_pairs(kept);
    }
    parsed.to_string()
}

pub async fn connect(raw_url: &str) -> Result<DbPool, sqlx::Error> {
    let url = normalize_database_url(raw_url);
    if url.starts_with("postgresql://") {
        let cleaned = clean_postgres_url(&url);
        let pg_opts = PgConnectOptions::from_str(&cleaned)?.statement_cache_capacity(0);
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .acquire_timeout(Duration::from_secs(15))
            .idle_timeout(Duration::from_secs(300))
            .max_lifetime(Duration::from_secs(1800))
            .test_before_acquire(true)
            .connect_with(pg_opts)
            .await?;
        Ok(DbPool::Postgres(pool))
    } else {
        let is_memory = url == "sqlite::memory:" || url.contains(":memory:");
        let opts = SqliteConnectOptions::from_str(&url)?
            .create_if_missing(true)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(30));
        let opts = if is_memory {
            opts
        } else {
            opts.journal_mode(SqliteJournalMode::Wal)
        };
        let pool = SqlitePoolOptions::new()
            .max_connections(if is_memory { 1 } else { 5 })
            .connect_with(opts)
            .await?;
        Ok(DbPool::Sqlite(pool))
    }
}

/// Idempotent schema creation, column additions, indexes, and PostgreSQL RLS enablement.
pub async fn migrate(pool: &DbPool) -> Result<(), sqlx::Error> {
    match pool {
        DbPool::Sqlite(p) => migrate_sqlite(p).await,
        DbPool::Postgres(p) => migrate_postgres(p).await,
    }
}

async fn migrate_sqlite(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    let ddl = [
        r#"CREATE TABLE IF NOT EXISTS app_settings (
            key VARCHAR(64) PRIMARY KEY,
            value TEXT NOT NULL DEFAULT ''
        )"#,
        r#"CREATE TABLE IF NOT EXISTS categories (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name VARCHAR(100) NOT NULL UNIQUE,
            slug VARCHAR(120) NOT NULL UNIQUE,
            description TEXT,
            created_at DATETIME NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS posts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title VARCHAR(200) NOT NULL,
            slug VARCHAR(240) NOT NULL UNIQUE,
            summary TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL DEFAULT '',
            cover_image VARCHAR(500),
            image_prompt TEXT,
            status VARCHAR(20) NOT NULL DEFAULT 'draft',
            scheduled_at DATETIME,
            published_at DATETIME,
            keywords TEXT NOT NULL DEFAULT '',
            tags TEXT NOT NULL DEFAULT '',
            kit_recommendations TEXT NOT NULL DEFAULT '[]',
            travel_meta TEXT NOT NULL DEFAULT '{}',
            structured_meta TEXT NOT NULL DEFAULT '{}',
            meta_title VARCHAR(200) NOT NULL DEFAULT '',
            meta_description TEXT NOT NULL DEFAULT '',
            is_ai_generated BOOLEAN NOT NULL DEFAULT 0,
            created_at DATETIME NOT NULL,
            updated_at DATETIME NOT NULL,
            category_id INTEGER REFERENCES categories(id),
            related_post_id INTEGER REFERENCES posts(id)
        )"#,
        r#"CREATE TABLE IF NOT EXISTS post_redirects (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            old_slug VARCHAR(255) NOT NULL UNIQUE,
            post_id INTEGER NOT NULL REFERENCES posts(id) ON DELETE CASCADE,
            created_at DATETIME NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS topic_queue (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            topic VARCHAR(200) NOT NULL,
            canonical_key VARCHAR(200) NOT NULL UNIQUE,
            destination VARCHAR(120) NOT NULL,
            country VARCHAR(80) NOT NULL,
            region VARCHAR(40) NOT NULL,
            is_international BOOLEAN NOT NULL DEFAULT 1,
            iata_code VARCHAR(8) NOT NULL DEFAULT '',
            status VARCHAR(20) NOT NULL DEFAULT 'pending',
            post_id INTEGER REFERENCES posts(id) ON DELETE SET NULL,
            created_at DATETIME NOT NULL,
            used_at DATETIME
        )"#,
    ];
    for stmt in ddl {
        sqlx::query(stmt).execute(pool).await?;
    }

    let existing_cols: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('posts')")
        .fetch_all(pool)
        .await?;

    let migrations = [
        (
            "kit_recommendations",
            "ALTER TABLE posts ADD COLUMN kit_recommendations TEXT NOT NULL DEFAULT '[]'",
        ),
        (
            "travel_meta",
            "ALTER TABLE posts ADD COLUMN travel_meta TEXT NOT NULL DEFAULT '{}'",
        ),
        (
            "structured_meta",
            "ALTER TABLE posts ADD COLUMN structured_meta TEXT NOT NULL DEFAULT '{}'",
        ),
        (
            "related_post_id",
            "ALTER TABLE posts ADD COLUMN related_post_id INTEGER REFERENCES posts(id)",
        ),
    ];
    for (col, alter_sql) in migrations {
        if !existing_cols.iter().any(|c| c == col) {
            sqlx::query(alter_sql).execute(pool).await?;
        }
    }

    for idx_sql in INDEX_SQL {
        sqlx::query(idx_sql).execute(pool).await?;
    }
    Ok(())
}

async fn migrate_postgres(pool: &PgPool) -> Result<(), sqlx::Error> {
    let ddl = [
        r#"CREATE TABLE IF NOT EXISTS app_settings (
            key VARCHAR(64) PRIMARY KEY,
            value TEXT NOT NULL DEFAULT ''
        )"#,
        r#"CREATE TABLE IF NOT EXISTS categories (
            id SERIAL PRIMARY KEY,
            name VARCHAR(100) NOT NULL UNIQUE,
            slug VARCHAR(120) NOT NULL UNIQUE,
            description TEXT,
            created_at TIMESTAMP WITHOUT TIME ZONE NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS posts (
            id SERIAL PRIMARY KEY,
            title VARCHAR(200) NOT NULL,
            slug VARCHAR(240) NOT NULL UNIQUE,
            summary TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL DEFAULT '',
            cover_image VARCHAR(500),
            image_prompt TEXT,
            status VARCHAR(20) NOT NULL DEFAULT 'draft',
            scheduled_at TIMESTAMP WITHOUT TIME ZONE,
            published_at TIMESTAMP WITHOUT TIME ZONE,
            keywords TEXT NOT NULL DEFAULT '',
            tags TEXT NOT NULL DEFAULT '',
            kit_recommendations TEXT NOT NULL DEFAULT '[]',
            travel_meta TEXT NOT NULL DEFAULT '{}',
            structured_meta TEXT NOT NULL DEFAULT '{}',
            meta_title VARCHAR(200) NOT NULL DEFAULT '',
            meta_description TEXT NOT NULL DEFAULT '',
            is_ai_generated BOOLEAN NOT NULL DEFAULT FALSE,
            created_at TIMESTAMP WITHOUT TIME ZONE NOT NULL,
            updated_at TIMESTAMP WITHOUT TIME ZONE NOT NULL,
            category_id INTEGER REFERENCES categories(id),
            related_post_id INTEGER REFERENCES posts(id)
        )"#,
        r#"CREATE TABLE IF NOT EXISTS post_redirects (
            id SERIAL PRIMARY KEY,
            old_slug VARCHAR(255) NOT NULL UNIQUE,
            post_id INTEGER NOT NULL REFERENCES posts(id) ON DELETE CASCADE,
            created_at TIMESTAMP WITHOUT TIME ZONE NOT NULL
        )"#,
        r#"CREATE TABLE IF NOT EXISTS topic_queue (
            id SERIAL PRIMARY KEY,
            topic VARCHAR(200) NOT NULL,
            canonical_key VARCHAR(200) NOT NULL UNIQUE,
            destination VARCHAR(120) NOT NULL,
            country VARCHAR(80) NOT NULL,
            region VARCHAR(40) NOT NULL,
            is_international BOOLEAN NOT NULL DEFAULT TRUE,
            iata_code VARCHAR(8) NOT NULL DEFAULT '',
            status VARCHAR(20) NOT NULL DEFAULT 'pending',
            post_id INTEGER REFERENCES posts(id) ON DELETE SET NULL,
            created_at TIMESTAMP WITHOUT TIME ZONE NOT NULL,
            used_at TIMESTAMP WITHOUT TIME ZONE
        )"#,
    ];
    for stmt in ddl {
        sqlx::query(stmt).execute(pool).await?;
    }

    let existing_cols: Vec<String> = sqlx::query_scalar(
        "SELECT column_name FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'posts'",
    )
    .fetch_all(pool)
    .await?;

    let migrations = [
        (
            "kit_recommendations",
            "ALTER TABLE posts ADD COLUMN kit_recommendations TEXT NOT NULL DEFAULT '[]'",
        ),
        (
            "travel_meta",
            "ALTER TABLE posts ADD COLUMN travel_meta TEXT NOT NULL DEFAULT '{}'",
        ),
        (
            "structured_meta",
            "ALTER TABLE posts ADD COLUMN structured_meta TEXT NOT NULL DEFAULT '{}'",
        ),
        (
            "related_post_id",
            "ALTER TABLE posts ADD COLUMN related_post_id INTEGER REFERENCES posts(id)",
        ),
    ];
    for (col, alter_sql) in migrations {
        if !existing_cols.iter().any(|c| c == col) {
            sqlx::query(alter_sql).execute(pool).await?;
        }
    }

    for idx_sql in INDEX_SQL {
        sqlx::query(idx_sql).execute(pool).await?;
    }

    for table in [
        "app_settings",
        "categories",
        "posts",
        "post_redirects",
        "topic_queue",
    ] {
        let rls_sql = format!(r#"ALTER TABLE public."{table}" ENABLE ROW LEVEL SECURITY"#);
        sqlx::query(&rls_sql).execute(pool).await?;
    }
    Ok(())
}

const INDEX_SQL: &[&str] = &[
    "CREATE INDEX IF NOT EXISTS ix_categories_name ON categories (name)",
    "CREATE INDEX IF NOT EXISTS ix_categories_slug ON categories (slug)",
    "CREATE INDEX IF NOT EXISTS ix_posts_slug ON posts (slug)",
    "CREATE INDEX IF NOT EXISTS ix_posts_status ON posts (status)",
    "CREATE INDEX IF NOT EXISTS ix_posts_scheduled_at ON posts (scheduled_at)",
    "CREATE INDEX IF NOT EXISTS ix_posts_category_id ON posts (category_id)",
    "CREATE INDEX IF NOT EXISTS ix_posts_related_post_id ON posts (related_post_id)",
    "CREATE INDEX IF NOT EXISTS ix_posts_created_at ON posts (created_at)",
    "CREATE INDEX IF NOT EXISTS ix_posts_status_published_at ON posts (status, published_at)",
    "CREATE INDEX IF NOT EXISTS ix_post_redirects_old_slug ON post_redirects (old_slug)",
    "CREATE INDEX IF NOT EXISTS ix_topic_queue_canonical_key ON topic_queue (canonical_key)",
    "CREATE INDEX IF NOT EXISTS ix_topic_queue_region ON topic_queue (region)",
    "CREATE INDEX IF NOT EXISTS ix_topic_queue_status ON topic_queue (status)",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_database_urls() {
        assert_eq!(normalize_database_url(""), "sqlite://./blog.db?mode=rwc");
        assert_eq!(
            normalize_database_url("sqlite:///./test_blog.db"),
            "sqlite://./test_blog.db"
        );
        assert_eq!(
            normalize_database_url("sqlite:///:memory:"),
            "sqlite::memory:"
        );
        assert_eq!(
            normalize_database_url("postgres://u:p@h:5432/db"),
            "postgresql://u:p@h:5432/db"
        );
        assert_eq!(
            normalize_database_url("postgresql+psycopg2://u:p@h:5432/db"),
            "postgresql://u:p@h:5432/db"
        );
    }

    #[test]
    fn cleans_postgres_pooler_query_params() {
        assert_eq!(
            clean_postgres_url(
                "postgresql://u:p@h:6543/postgres?pgbouncer=true&sslmode=require&connection_limit=5&pool_timeout=10"
            ),
            "postgresql://u:p@h:6543/postgres?sslmode=require"
        );
        assert_eq!(
            clean_postgres_url("postgresql://u:p@h:6543/postgres?pgbouncer=true"),
            "postgresql://u:p@h:6543/postgres"
        );
        assert_eq!(
            clean_postgres_url("postgresql://u:p@h:5432/postgres?sslmode=require"),
            "postgresql://u:p@h:5432/postgres?sslmode=require"
        );
    }
}
