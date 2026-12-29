use std::collections::BTreeMap;

use axum::{
    extract::{Path, Query, State},
    Json,
};
use chrono::{DateTime, Utc};
use jellyrust_core::{
    ItemsResponse, SeasonDto, SeriesDetailDto, SeriesDto, SeriesListResponse,
};
use serde::Deserialize;

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    routes::items::{fetch_items_for_series, fetch_items_for_season},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct ShowsQuery {
    pub library_id: Option<String>,
    pub search: Option<String>,
}

type SeriesRow = (
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
    i64,
    i64,
);

fn map_series_row(row: SeriesRow) -> SeriesDto {
    let (
        id,
        library_id,
        name,
        overview,
        poster_path,
        remote_poster_url,
        updated_at_str,
        season_count,
        episode_count,
    ) = row;
    let updated_at = DateTime::parse_from_rfc3339(&updated_at_str)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());
    let has_poster = poster_path.is_some() || remote_poster_url.is_some();
    let poster_url = if has_poster {
        Some(format!("/Shows/{id}/Images/Primary?v={}", updated_at.timestamp()))
    } else {
        None
    };

    SeriesDto {
        id,
        library_id,
        name,
        overview,
        has_poster,
        poster_url,
        season_count: season_count.max(0) as usize,
        episode_count: episode_count.max(0) as usize,
        updated_at,
    }
}

pub async fn list_shows(
    State(state): State<AppState>,
    _auth: AuthUser,
    Query(query): Query<ShowsQuery>,
) -> AppResult<Json<SeriesListResponse>> {
    let search_pattern = query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    let rows: Vec<SeriesRow> = match (&query.library_id, &search_pattern) {
        (Some(lib_id), Some(pattern)) => {
            sqlx::query_as::<_, SeriesRow>(
                r#"
                SELECT s.id, s.library_id, s.name, s.overview, s.poster_path, s.remote_poster_url, s.updated_at,
                       COUNT(DISTINCT m.season_number) AS season_count,
                       COUNT(m.id) AS episode_count
                FROM series s
                LEFT JOIN media_items m ON m.series_id = s.id
                WHERE s.library_id = ? AND s.name LIKE ?
                GROUP BY s.id
                ORDER BY s.name ASC
                "#,
            )
            .bind(lib_id)
            .bind(pattern)
            .fetch_all(&state.pool)
            .await?
        }
        (Some(lib_id), None) => {
            sqlx::query_as::<_, SeriesRow>(
                r#"
                SELECT s.id, s.library_id, s.name, s.overview, s.poster_path, s.remote_poster_url, s.updated_at,
                       COUNT(DISTINCT m.season_number) AS season_count,
                       COUNT(m.id) AS episode_count
                FROM series s
                LEFT JOIN media_items m ON m.series_id = s.id
                WHERE s.library_id = ?
                GROUP BY s.id
                ORDER BY s.name ASC
                "#,
            )
            .bind(lib_id)
            .fetch_all(&state.pool)
            .await?
        }
        (None, Some(pattern)) => {
            sqlx::query_as::<_, SeriesRow>(
                r#"
                SELECT s.id, s.library_id, s.name, s.overview, s.poster_path, s.remote_poster_url, s.updated_at,
                       COUNT(DISTINCT m.season_number) AS season_count,
                       COUNT(m.id) AS episode_count
                FROM series s
                LEFT JOIN media_items m ON m.series_id = s.id
                WHERE s.name LIKE ?
                GROUP BY s.id
                ORDER BY s.name ASC
                "#,
            )
            .bind(pattern)
            .fetch_all(&state.pool)
            .await?
        }
        (None, None) => {
            sqlx::query_as::<_, SeriesRow>(
                r#"
                SELECT s.id, s.library_id, s.name, s.overview, s.poster_path, s.remote_poster_url, s.updated_at,
                       COUNT(DISTINCT m.season_number) AS season_count,
                       COUNT(m.id) AS episode_count
                FROM series s
                LEFT JOIN media_items m ON m.series_id = s.id
                GROUP BY s.id
                ORDER BY s.name ASC
                "#,
            )
            .fetch_all(&state.pool)
            .await?
        }
    };

    let series: Vec<SeriesDto> = rows.into_iter().map(map_series_row).collect();
    let total_record_count = series.len();
    Ok(Json(SeriesListResponse {
        series,
        total_record_count,
    }))
}

async fn load_series_by_id(state: &AppState, series_id: &str) -> AppResult<SeriesDto> {
    let row = sqlx::query_as::<_, SeriesRow>(
        r#"
        SELECT s.id, s.library_id, s.name, s.overview, s.poster_path, s.remote_poster_url, s.updated_at,
               COUNT(DISTINCT m.season_number) AS season_count,
               COUNT(m.id) AS episode_count
        FROM series s
        LEFT JOIN media_items m ON m.series_id = s.id
        WHERE s.id = ?
        GROUP BY s.id
        "#,
    )
    .bind(series_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some(row) = row else {
        return Err(AppError::NotFound("Series not found".into()));
    };
    Ok(map_series_row(row))
}

fn build_seasons(series: &SeriesDto, episodes: Vec<jellyrust_core::MediaItemDto>) -> Vec<SeasonDto> {
    let mut grouped: BTreeMap<i32, Vec<jellyrust_core::MediaItemDto>> = BTreeMap::new();
    for ep in episodes {
        let season_num = ep.season_number.unwrap_or(1);
        grouped.entry(season_num).or_default().push(ep);
    }

    grouped
        .into_iter()
        .map(|(season_num, mut eps)| {
            eps.sort_by_key(|e| e.episode_number.unwrap_or(i32::MAX));
            let name = if season_num == 0 {
                "Specials".to_string()
            } else {
                format!("Season {season_num}")
            };
            let poster_url = eps
                .iter()
                .find_map(|e| e.poster_url.clone())
                .or_else(|| series.poster_url.clone());
            let episode_count = eps.len();
            SeasonDto {
                series_id: series.id.clone(),
                series_name: series.name.clone(),
                season_number: season_num,
                name,
                episode_count,
                poster_url,
                episodes: eps,
            }
        })
        .collect()
}

pub async fn get_show_detail(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(series_id): Path<String>,
) -> AppResult<Json<SeriesDetailDto>> {
    let series = load_series_by_id(&state, &series_id).await?;
    let episodes = fetch_items_for_series(&state.pool, &auth.user_id, &series_id).await?;
    let seasons = build_seasons(&series, episodes);
    Ok(Json(SeriesDetailDto { series, seasons }))
}

pub async fn get_show_seasons(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(series_id): Path<String>,
) -> AppResult<Json<Vec<SeasonDto>>> {
    let series = load_series_by_id(&state, &series_id).await?;
    let episodes = fetch_items_for_series(&state.pool, &auth.user_id, &series_id).await?;
    Ok(Json(build_seasons(&series, episodes)))
}

pub async fn get_season_episodes(
    State(state): State<AppState>,
    auth: AuthUser,
    Path((series_id, season_number)): Path<(String, i32)>,
) -> AppResult<Json<ItemsResponse>> {
    let _ = load_series_by_id(&state, &series_id).await?;
    let items =
        fetch_items_for_season(&state.pool, &auth.user_id, &series_id, season_number).await?;
    let total_record_count = items.len();
    Ok(Json(ItemsResponse {
        items,
        total_record_count,
    }))
}
