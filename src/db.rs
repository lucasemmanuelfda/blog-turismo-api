use std::str::FromStr;
use std::time::Duration;

use sqlx::{
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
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
                sqlx::query("SELECT 1").persistent(false).execute(p).await?;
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

/// Encodes RFC 3986 reserved characters inside a userinfo component while preserving
/// existing valid `%XX` percent-escapes (so already-encoded passwords are never double-encoded).
fn encode_userinfo_component(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len() + 8);
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            out.push('%');
            out.push(bytes[i + 1] as char);
            out.push(bytes[i + 2] as char);
            i += 3;
            continue;
        }
        let is_unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~');
        if is_unreserved {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        i += 1;
    }
    out
}

/// Repairs PostgreSQL URIs whose password contains unescaped special characters (`@`, `:`, `#`,
/// `?`, `/`, `[`, `]`, `%`, spaces) and strips non-libpq pooler query params (`pgbouncer`,
/// `connection_limit`, `pool_timeout`) so `PgConnectOptions::from_str` parses cleanly.
pub fn clean_postgres_url(raw: &str) -> String {
    let candidate = if Url::parse(raw).is_ok() {
        raw.to_string()
    } else if let Some((scheme, rest)) = raw.split_once("://") {
        // Use the last `@` as the userinfo/host separator because Postgres hostnames never contain `@`.
        if let Some((userinfo, host_and_rest)) = rest.rsplit_once('@') {
            let encoded_userinfo = match userinfo.split_once(':') {
                Some((user, pass)) => format!(
                    "{}:{}",
                    encode_userinfo_component(user),
                    encode_userinfo_component(pass)
                ),
                None => encode_userinfo_component(userinfo),
            };
            format!("{scheme}://{encoded_userinfo}@{host_and_rest}")
        } else {
            raw.to_string()
        }
    } else {
        raw.to_string()
    };

    let Ok(mut parsed) = Url::parse(&candidate) else {
        return candidate;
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
        return candidate;
    }
    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        parsed.query_pairs_mut().clear().extend_pairs(kept);
    }
    parsed.to_string()
}

/// Parses `raw_url` into `PgConnectOptions` with `statement_cache_capacity(0)` for PgBouncer/Supavisor.
/// Host remoto sempre exige SSL (o banco em produção também passou a exigir);
/// só localhost/socket local (dev e CI) mantém o modo da URL.
pub fn parse_postgres_options(raw_url: &str) -> Result<PgConnectOptions, sqlx::Error> {
    let cleaned = clean_postgres_url(raw_url);
    match PgConnectOptions::from_str(&cleaned) {
        Ok(opts) => {
            let local = matches!(opts.get_host(), "" | "localhost" | "127.0.0.1" | "::1");
            let opts = if local {
                opts
            } else {
                opts.ssl_mode(PgSslMode::Require)
            };
            Ok(opts.statement_cache_capacity(0))
        }
        Err(e) => {
            // Safe structural diagnostic — NEVER log raw URL, user, password, or host.
            let url_parse_ok = Url::parse(&cleaned).is_ok();
            let has_at = cleaned.contains('@');
            let has_port_sep = cleaned
                .rsplit_once('@')
                .and_then(|(_, after)| after.split('/').next())
                .is_some_and(|hp| hp.contains(':'));
            let port_segment_len = cleaned
                .rsplit_once('@')
                .and_then(|(_, after)| after.split('/').next())
                .and_then(|hp| hp.rsplit_once(':').map(|(_, p)| p.len()));
            Err(sqlx::Error::Configuration(
                format!(
                    "{e} (url_parse_ok={url_parse_ok}, has_at={has_at}, has_port_sep={has_port_sep}, port_len={port_segment_len:?})"
                )
                .into(),
            ))
        }
    }
}

pub async fn connect(raw_url: &str) -> Result<DbPool, sqlx::Error> {
    let url = normalize_database_url(raw_url);
    if url.starts_with("postgresql://") {
        let pg_opts = parse_postgres_options(&url)?;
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
            attempts INTEGER NOT NULL DEFAULT 0,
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

    // topic_queue.attempts (retry counter) for databases created before it existed.
    let queue_cols: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_table_info('topic_queue')")
            .fetch_all(pool)
            .await?;
    if !queue_cols.iter().any(|c| c == "attempts") {
        sqlx::query("ALTER TABLE topic_queue ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0")
            .execute(pool)
            .await?;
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
            attempts INTEGER NOT NULL DEFAULT 0,
            post_id INTEGER REFERENCES posts(id) ON DELETE SET NULL,
            created_at TIMESTAMP WITHOUT TIME ZONE NOT NULL,
            used_at TIMESTAMP WITHOUT TIME ZONE
        )"#,
    ];
    for stmt in ddl {
        sqlx::query(stmt).persistent(false).execute(pool).await?;
    }

    let existing_cols: Vec<String> = sqlx::query_scalar(
        "SELECT column_name FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'posts'",
    )
    .persistent(false)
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
            sqlx::query(alter_sql).persistent(false).execute(pool).await?;
        }
    }

    // topic_queue.attempts (retry counter) for databases created before it existed.
    sqlx::query(
        "ALTER TABLE topic_queue ADD COLUMN IF NOT EXISTS attempts INTEGER NOT NULL DEFAULT 0",
    )
    .persistent(false)
    .execute(pool)
    .await?;

    for idx_sql in INDEX_SQL {
        sqlx::query(idx_sql).persistent(false).execute(pool).await?;
    }

    for table in [
        "app_settings",
        "categories",
        "posts",
        "post_redirects",
        "topic_queue",
    ] {
        let rls_sql = format!(r#"ALTER TABLE public."{table}" ENABLE ROW LEVEL SECURITY"#);
        sqlx::query(&rls_sql).persistent(false).execute(pool).await?;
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
    fn cleans_postgres_pooler_query_params_and_repairs_passwords() {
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

        // Unescaped special characters in password (matches psycopg2 / SQLAlchemy lenient parsing)
        let tricky = "postgresql://postgres.ref:p@ss:w#rd?1/2[3]%ok@aws-0-sa-east-1.pooler.supabase.com:6543/postgres?pgbouncer=true&sslmode=require";
        let repaired = clean_postgres_url(tricky);
        assert_eq!(
            repaired,
            "postgresql://postgres.ref:p%40ss%3Aw%23rd%3F1%2F2%5B3%5D%25ok@aws-0-sa-east-1.pooler.supabase.com:6543/postgres?sslmode=require"
        );
        assert!(parse_postgres_options(tricky).is_ok());

        // Already-encoded percent escape is NOT double-encoded
        let already = "postgresql://u:p%40ss@h:6543/postgres";
        assert_eq!(clean_postgres_url(already), already);
        assert!(parse_postgres_options(already).is_ok());
    }

    #[test]
    fn host_remoto_exige_ssl_e_local_nao() {
        // Sem sslmode na URL e até com sslmode=disable: remoto vira Require.
        for url in [
            "postgresql://u:p@db.exemplo.com:5432/postgres",
            "postgresql://u:p@db.exemplo.com:5432/postgres?sslmode=disable",
        ] {
            let opts = parse_postgres_options(url).unwrap();
            assert!(matches!(opts.get_ssl_mode(), PgSslMode::Require), "{url}");
        }
        // Local (dev/CI) mantém o padrão da URL.
        let local = parse_postgres_options("postgresql://u:p@127.0.0.1:5432/db").unwrap();
        assert!(matches!(local.get_ssl_mode(), PgSslMode::Prefer));
    }
}
