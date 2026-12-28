use axum::{
    extract::{Path, State},
    Json,
};
use chrono::{DateTime, Utc};
use jellyrust_core::{PlaybackProgressDto, PlaybackProgressRequest};

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    state::AppState,
};

pub async fn report_progress(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<PlaybackProgressRequest>,
) -> AppResult<Json<PlaybackProgressDto>> {
    let item_row = sqlx::query_as::<_, (Option<f64>,)>(
        "SELECT duration_secs FROM media_items WHERE id = ?",
    )
    .bind(&req.item_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((duration_secs,)) = item_row else {
        return Err(AppError::NotFound("Media item not found".into()));
    };

    let position = req.position_secs.max(0.0);
    let played = match req.played {
        Some(explicit) => explicit,
        None => match duration_secs {
            Some(dur) if dur > 0.0 => (position / dur) >= 0.90,
            _ => false,
        },
    };
    let now = Utc::now();

    sqlx::query(
        r#"
        INSERT INTO playback_progress (user_id, item_id, position_secs, played, last_played_at)
        VALUES (?, ?, ?, ?, ?)
        ON CONFLICT(user_id, item_id) DO UPDATE SET
            position_secs = excluded.position_secs,
            played = excluded.played,
            last_played_at = excluded.last_played_at
        "#,
    )
    .bind(&auth.user_id)
    .bind(&req.item_id)
    .bind(position)
    .bind(if played { 1 } else { 0 })
    .bind(now.to_rfc3339())
    .execute(&state.pool)
    .await?;

    Ok(Json(PlaybackProgressDto {
        item_id: req.item_id,
        user_id: auth.user_id,
        position_secs: position,
        played,
        last_played_at: now,
    }))
}

pub async fn get_progress(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(item_id): Path<String>,
) -> AppResult<Json<PlaybackProgressDto>> {
    let row = sqlx::query_as::<_, (f64, i64, String)>(
        "SELECT position_secs, played, last_played_at FROM playback_progress WHERE user_id = ? AND item_id = ?",
    )
    .bind(&auth.user_id)
    .bind(&item_id)
    .fetch_optional(&state.pool)
    .await?;

    let (position_secs, played, last_played_at) = match row {
        Some((pos, played_int, ts)) => (
            pos,
            played_int != 0,
            DateTime::parse_from_rfc3339(&ts)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now()),
        ),
        None => (0.0, false, Utc::now()),
    };

    Ok(Json(PlaybackProgressDto {
        item_id,
        user_id: auth.user_id,
        position_secs,
        played,
        last_played_at,
    }))
}

#[derive(Debug, serde::Deserialize)]
pub struct SubtitlePreferenceRequest {
    pub preferred_subtitle: Option<String>,
}

/// Saves the user's chosen default subtitle track for an item (`ext:<sub_id>`, `emb:<ordinal>`, `off`, or `null`).
pub async fn set_subtitle_preference(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(item_id): Path<String>,
    Json(req): Json<SubtitlePreferenceRequest>,
) -> AppResult<Json<serde_json::Value>> {
    let exists: Option<(String,)> = sqlx::query_as("SELECT id FROM media_items WHERE id = ?")
        .bind(&item_id)
        .fetch_optional(&state.pool)
        .await?;
    if exists.is_none() {
        return Err(AppError::NotFound("Media item not found".into()));
    }

    let cleaned = req
        .preferred_subtitle
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(160).collect::<String>());
    let now = Utc::now().to_rfc3339();

    sqlx::query(
        r#"
        INSERT INTO playback_progress (user_id, item_id, position_secs, played, last_played_at, preferred_subtitle)
        VALUES (?, ?, 0.0, 0, ?, ?)
        ON CONFLICT(user_id, item_id) DO UPDATE SET
            preferred_subtitle = excluded.preferred_subtitle
        "#,
    )
    .bind(&auth.user_id)
    .bind(&item_id)
    .bind(&now)
    .bind(&cleaned)
    .execute(&state.pool)
    .await?;

    Ok(Json(serde_json::json!({
        "item_id": item_id,
        "preferred_subtitle": cleaned,
    })))
}
