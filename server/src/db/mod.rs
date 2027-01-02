use sqlx::{sqlite::SqlitePoolOptions, SqlitePool};

use crate::error::AppResult;

pub async fn init_pool(database_url: &str, max_connections: u32) -> AppResult<SqlitePool> {
    let pool = SqlitePoolOptions::new()
        .max_connections(max_connections.max(1))
        .connect(database_url)
        .await?;

    // Low-RAM & eMMC/SD-card friendly SQLite tuning (strict 4 MiB cache cap, no mmap RSS bloat).
    sqlx::query("PRAGMA journal_mode = WAL;").execute(&pool).await?;
    sqlx::query("PRAGMA synchronous = NORMAL;").execute(&pool).await?;
    sqlx::query("PRAGMA cache_size = -4000;").execute(&pool).await?;
    sqlx::query("PRAGMA temp_store = FILE;").execute(&pool).await?;
    sqlx::query("PRAGMA mmap_size = 0;").execute(&pool).await?;
    sqlx::query("PRAGMA busy_timeout = 5000;").execute(&pool).await?;

    run_migrations(&pool).await?;
    Ok(pool)
}

async fn ensure_column(
    pool: &SqlitePool,
    table: &str,
    column: &str,
    definition: &str,
) -> AppResult<()> {
    let existing: Vec<(String,)> =
        sqlx::query_as(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .fetch_all(pool)
            .await?;
    if !existing.iter().any(|(name,)| name == column) {
        sqlx::query(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition}"
        ))
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn run_migrations(pool: &SqlitePool) -> AppResult<()> {
    sqlx::query("PRAGMA foreign_keys = ON;")
        .execute(pool)
        .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS server_meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY,
            username TEXT NOT NULL UNIQUE,
            password_hash TEXT NOT NULL,
            is_admin INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS api_keys (
            id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            label TEXT NOT NULL,
            key_value TEXT NOT NULL UNIQUE,
            created_at TEXT NOT NULL,
            FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
        );
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS libraries (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            path TEXT NOT NULL UNIQUE,
            kind TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS series (
            id TEXT PRIMARY KEY,
            library_id TEXT NOT NULL,
            name TEXT NOT NULL,
            overview TEXT,
            poster_path TEXT,
            remote_poster_url TEXT,
            updated_at TEXT NOT NULL,
            UNIQUE(library_id, name),
            FOREIGN KEY (library_id) REFERENCES libraries(id) ON DELETE CASCADE
        );
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS media_items (
            id TEXT PRIMARY KEY,
            library_id TEXT NOT NULL,
            title TEXT NOT NULL,
            file_path TEXT NOT NULL UNIQUE,
            kind TEXT NOT NULL,
            container TEXT NOT NULL,
            size_bytes INTEGER NOT NULL,
            duration_secs REAL,
            width INTEGER,
            height INTEGER,
            video_codec TEXT,
            audio_codec TEXT,
            bitrate INTEGER,
            updated_at TEXT NOT NULL,
            series_id TEXT,
            series_name TEXT,
            season_number INTEGER,
            episode_number INTEGER,
            episode_title TEXT,
            overview TEXT,
            poster_path TEXT,
            remote_poster_url TEXT,
            FOREIGN KEY (library_id) REFERENCES libraries(id) ON DELETE CASCADE,
            FOREIGN KEY (series_id) REFERENCES series(id) ON DELETE SET NULL
        );
        "#,
    )
    .execute(pool)
    .await?;

    // Idempotent column upgrades for existing SQLite databases.
    ensure_column(pool, "media_items", "series_id", "TEXT").await?;
    ensure_column(pool, "media_items", "series_name", "TEXT").await?;
    ensure_column(pool, "media_items", "season_number", "INTEGER").await?;
    ensure_column(pool, "media_items", "episode_number", "INTEGER").await?;
    ensure_column(pool, "media_items", "episode_title", "TEXT").await?;
    ensure_column(pool, "media_items", "overview", "TEXT").await?;
    ensure_column(pool, "media_items", "poster_path", "TEXT").await?;
    ensure_column(pool, "media_items", "remote_poster_url", "TEXT").await?;
    ensure_column(pool, "media_items", "is_encrypted", "INTEGER NOT NULL DEFAULT 0").await?;
    ensure_column(pool, "media_items", "original_filename", "TEXT").await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS subtitles (
            id TEXT PRIMARY KEY,
            item_id TEXT NOT NULL,
            language TEXT NOT NULL,
            title TEXT NOT NULL,
            format TEXT NOT NULL,
            file_path TEXT,
            stream_index INTEGER,
            is_external INTEGER NOT NULL DEFAULT 1,
            FOREIGN KEY (item_id) REFERENCES media_items(id) ON DELETE CASCADE
        );
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS playback_progress (
            user_id TEXT NOT NULL,
            item_id TEXT NOT NULL,
            position_secs REAL NOT NULL DEFAULT 0,
            played INTEGER NOT NULL DEFAULT 0,
            last_played_at TEXT NOT NULL,
            preferred_subtitle TEXT,
            PRIMARY KEY (user_id, item_id),
            FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE,
            FOREIGN KEY (item_id) REFERENCES media_items(id) ON DELETE CASCADE
        );
        "#,
    )
    .execute(pool)
    .await?;

    ensure_column(pool, "playback_progress", "preferred_subtitle", "TEXT").await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS iptv_channels (
            id TEXT PRIMARY KEY,
            library_id TEXT NOT NULL,
            name TEXT NOT NULL,
            stream_url TEXT NOT NULL,
            category TEXT NOT NULL DEFAULT 'General',
            logo_url TEXT,
            tvg_id TEXT,
            country TEXT,
            language TEXT,
            http_referrer TEXT,
            http_user_agent TEXT,
            status TEXT,
            last_checked_at TEXT,
            updated_at TEXT NOT NULL,
            FOREIGN KEY (library_id) REFERENCES libraries(id) ON DELETE CASCADE
        );
        "#,
    )
    .execute(pool)
    .await?;

    ensure_column(pool, "iptv_channels", "http_referrer", "TEXT").await?;
    ensure_column(pool, "iptv_channels", "http_user_agent", "TEXT").await?;
    ensure_column(pool, "iptv_channels", "status", "TEXT").await?;
    ensure_column(pool, "iptv_channels", "last_checked_at", "TEXT").await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_iptv_channels_lib_cat ON iptv_channels(library_id, category, name);",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_iptv_channels_cat ON iptv_channels(category, name);",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_iptv_channels_country ON iptv_channels(country, name);",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS iptv_epg (
            tvg_id TEXT NOT NULL,
            start_ts INTEGER NOT NULL,
            stop_ts INTEGER NOT NULL,
            title TEXT NOT NULL,
            PRIMARY KEY (tvg_id, start_ts)
        );
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "CREATE INDEX IF NOT EXISTS idx_iptv_epg_lookup ON iptv_epg(tvg_id, start_ts, stop_ts);",
    )
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn get_or_create_server_id(pool: &SqlitePool) -> AppResult<String> {
    if let Some((value,)) =
        sqlx::query_as::<_, (String,)>("SELECT value FROM server_meta WHERE key = 'server_id'")
            .fetch_optional(pool)
            .await?
    {
        return Ok(value);
    }

    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO server_meta (key, value) VALUES ('server_id', ?)")
        .bind(&id)
        .execute(pool)
        .await?;
    Ok(id)
}
