use axum::{
    extract::{Path, Query, State},
    Json,
};
use chrono::{DateTime, Utc};
use jellyrust_core::{ItemsResponse, MediaItemDto, MediaKind, SubtitleTrackDto};
use serde::Deserialize;
use sqlx::{FromRow, SqlitePool};

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct ItemsQuery {
    pub library_id: Option<String>,
    pub series_id: Option<String>,
    pub season_number: Option<i32>,
    pub search: Option<String>,
}

#[derive(Debug, FromRow)]
struct MediaRow {
    id: String,
    library_id: String,
    title: String,
    kind: String,
    container: String,
    size_bytes: i64,
    duration_secs: Option<f64>,
    width: Option<i32>,
    height: Option<i32>,
    video_codec: Option<String>,
    audio_codec: Option<String>,
    bitrate: Option<i64>,
    updated_at: String,
    series_id: Option<String>,
    series_name: Option<String>,
    season_number: Option<i32>,
    episode_number: Option<i32>,
    episode_title: Option<String>,
    overview: Option<String>,
    poster_path: Option<String>,
    remote_poster_url: Option<String>,
    playback_position_secs: f64,
    played: i64,
    preferred_subtitle: Option<String>,
    series_updated_at: Option<String>,
}

const SELECT_MEDIA_COLUMNS: &str = r#"
    SELECT m.id, m.library_id, m.title, m.kind, m.container, m.size_bytes,
           m.duration_secs, m.width, m.height, m.video_codec, m.audio_codec, m.bitrate, m.updated_at,
           m.series_id, m.series_name, m.season_number, m.episode_number, m.episode_title,
           m.overview, m.poster_path, m.remote_poster_url,
           COALESCE(p.position_secs, 0.0) AS playback_position_secs,
           COALESCE(p.played, 0) AS played,
           p.preferred_subtitle AS preferred_subtitle,
           s.updated_at AS series_updated_at
    FROM media_items m
    LEFT JOIN playback_progress p ON p.item_id = m.id AND p.user_id = ?
    LEFT JOIN series s ON s.id = m.series_id
"#;

async fn load_subtitles(pool: &SqlitePool, item_id: &str) -> AppResult<Vec<SubtitleTrackDto>> {
    let rows = sqlx::query_as::<_, (String, String, String, String, String, i64, Option<i32>)>(
        r#"
        SELECT id, item_id, language, title, format, is_external, stream_index
        FROM subtitles
        WHERE item_id = ?
        ORDER BY is_external DESC, language ASC
        "#,
    )
    .bind(item_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(
            |(id, item_id, language, title, format, is_external, stream_index)| SubtitleTrackDto {
                id,
                item_id,
                language,
                title,
                format,
                is_external: is_external != 0,
                stream_index,
            },
        )
        .collect())
}

async fn map_media_row(pool: &SqlitePool, row: MediaRow) -> AppResult<MediaItemDto> {
    let subtitles = load_subtitles(pool, &row.id).await?;
    let updated_at = DateTime::parse_from_rfc3339(&row.updated_at)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());
    let ver = updated_at.timestamp();

    let has_poster = row.poster_path.is_some() || row.remote_poster_url.is_some();
    let poster_url = if has_poster {
        Some(format!("/Items/{}/Images/Primary?v={ver}", row.id))
    } else if let Some(sid) = &row.series_id {
        let s_ver = row
            .series_updated_at
            .as_deref()
            .and_then(|ts| DateTime::parse_from_rfc3339(ts).ok())
            .map(|d| d.timestamp())
            .unwrap_or(ver);
        Some(format!("/Shows/{sid}/Images/Primary?v={s_ver}"))
    } else {
        None
    };

    Ok(MediaItemDto {
        id: row.id,
        library_id: row.library_id,
        title: row.title,
        kind: MediaKind::from_str_lossy(&row.kind),
        container: row.container,
        size_bytes: row.size_bytes,
        duration_secs: row.duration_secs,
        width: row.width,
        height: row.height,
        video_codec: row.video_codec,
        audio_codec: row.audio_codec,
        bitrate: row.bitrate,
        subtitles,
        playback_position_secs: row.playback_position_secs,
        played: row.played != 0,
        updated_at,
        series_id: row.series_id,
        series_name: row.series_name,
        season_number: row.season_number,
        episode_number: row.episode_number,
        episode_title: row.episode_title,
        overview: row.overview,
        has_poster,
        poster_url,
        preferred_subtitle: row.preferred_subtitle,
    })
}

pub async fn fetch_items_for_series(
    pool: &SqlitePool,
    user_id: &str,
    series_id: &str,
) -> AppResult<Vec<MediaItemDto>> {
    let sql = format!(
        "{SELECT_MEDIA_COLUMNS} WHERE m.series_id = ? ORDER BY m.season_number ASC, m.episode_number ASC, m.title ASC"
    );
    let rows = sqlx::query_as::<_, MediaRow>(&sql)
        .bind(user_id)
        .bind(series_id)
        .fetch_all(pool)
        .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        items.push(map_media_row(pool, row).await?);
    }
    Ok(items)
}

pub async fn fetch_items_for_season(
    pool: &SqlitePool,
    user_id: &str,
    series_id: &str,
    season_number: i32,
) -> AppResult<Vec<MediaItemDto>> {
    let sql = format!(
        "{SELECT_MEDIA_COLUMNS} WHERE m.series_id = ? AND m.season_number = ? ORDER BY m.episode_number ASC, m.title ASC"
    );
    let rows = sqlx::query_as::<_, MediaRow>(&sql)
        .bind(user_id)
        .bind(series_id)
        .bind(season_number)
        .fetch_all(pool)
        .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        items.push(map_media_row(pool, row).await?);
    }
    Ok(items)
}

pub async fn list_items(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(query): Query<ItemsQuery>,
) -> AppResult<Json<ItemsResponse>> {
    if let Some(series_id) = &query.series_id {
        let items = match query.season_number {
            Some(season) => {
                fetch_items_for_season(&state.pool, &auth.user_id, series_id, season).await?
            }
            None => fetch_items_for_series(&state.pool, &auth.user_id, series_id).await?,
        };
        let total_record_count = items.len();
        return Ok(Json(ItemsResponse {
            items,
            total_record_count,
        }));
    }

    let search_pattern = query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    let rows: Vec<MediaRow> = match (&query.library_id, &search_pattern) {
        (Some(lib_id), Some(pattern)) => {
            let sql = format!(
                "{SELECT_MEDIA_COLUMNS} WHERE m.library_id = ? AND m.title LIKE ? ORDER BY m.title ASC"
            );
            sqlx::query_as::<_, MediaRow>(&sql)
                .bind(&auth.user_id)
                .bind(lib_id)
                .bind(pattern)
                .fetch_all(&state.pool)
                .await?
        }
        (Some(lib_id), None) => {
            let sql = format!(
                "{SELECT_MEDIA_COLUMNS} WHERE m.library_id = ? ORDER BY m.title ASC"
            );
            sqlx::query_as::<_, MediaRow>(&sql)
                .bind(&auth.user_id)
                .bind(lib_id)
                .fetch_all(&state.pool)
                .await?
        }
        (None, Some(pattern)) => {
            let sql = format!(
                "{SELECT_MEDIA_COLUMNS} WHERE m.title LIKE ? ORDER BY m.title ASC"
            );
            sqlx::query_as::<_, MediaRow>(&sql)
                .bind(&auth.user_id)
                .bind(pattern)
                .fetch_all(&state.pool)
                .await?
        }
        (None, None) => {
            let sql = format!("{SELECT_MEDIA_COLUMNS} ORDER BY m.updated_at DESC");
            sqlx::query_as::<_, MediaRow>(&sql)
                .bind(&auth.user_id)
                .fetch_all(&state.pool)
                .await?
        }
    };

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        items.push(map_media_row(&state.pool, row).await?);
    }

    let total_record_count = items.len();
    Ok(Json(ItemsResponse {
        items,
        total_record_count,
    }))
}

pub async fn list_resume_items(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<ItemsResponse>> {
    let sql = format!(
        "{SELECT_MEDIA_COLUMNS} WHERE p.position_secs > 0 AND p.played = 0 ORDER BY p.last_played_at DESC LIMIT 24"
    );
    let rows = sqlx::query_as::<_, MediaRow>(&sql)
        .bind(&auth.user_id)
        .fetch_all(&state.pool)
        .await?;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        items.push(map_media_row(&state.pool, row).await?);
    }

    let total_record_count = items.len();
    Ok(Json(ItemsResponse {
        items,
        total_record_count,
    }))
}

pub async fn get_item(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<MediaItemDto>> {
    let sql = format!("{SELECT_MEDIA_COLUMNS} WHERE m.id = ?");
    let row = sqlx::query_as::<_, MediaRow>(&sql)
        .bind(&auth.user_id)
        .bind(&id)
        .fetch_optional(&state.pool)
        .await?;

    let Some(row) = row else {
        return Err(AppError::NotFound("Media item not found".into()));
    };

    Ok(Json(map_media_row(&state.pool, row).await?))
}
