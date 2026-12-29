use std::path::{Path, PathBuf};

use axum::{
    extract::{Path as AxumPath, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use jellyrust_core::ArtworkRefreshResult;

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    state::AppState,
};

fn image_content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    }
}

async fn serve_image_file(path: &Path) -> AppResult<Response> {
    let bytes = tokio::fs::read(path)
        .await
        .map_err(|_| AppError::NotFound("Cached artwork file not found".into()))?;
    let ct = image_content_type(path);
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(ct)),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=86400"),
            ),
        ],
        bytes,
    )
        .into_response())
}

pub async fn get_item_primary_image(
    State(state): State<AppState>,
    _auth: AuthUser,
    AxumPath(item_id): AxumPath<String>,
) -> AppResult<Response> {
    let row = sqlx::query_as::<_, (Option<String>, Option<String>, Option<String>)>(
        "SELECT poster_path, remote_poster_url, series_id FROM media_items WHERE id = ?",
    )
    .bind(&item_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((poster_path, remote_url, series_id)) = row else {
        return Err(AppError::NotFound("Media item not found".into()));
    };

    if let Some(local) = poster_path {
        let p = PathBuf::from(&local);
        if tokio::fs::try_exists(&p).await.unwrap_or(false) {
            return serve_image_file(&p).await;
        }
    }

    if let Some(url) = remote_url {
        if let Some(cached) = state
            .artwork
            .download_to_cache(&format!("item_{item_id}"), &url)
            .await
        {
            let _ = sqlx::query("UPDATE media_items SET poster_path = ? WHERE id = ?")
                .bind(cached.to_string_lossy().to_string())
                .bind(&item_id)
                .execute(&state.pool)
                .await;
            return serve_image_file(&cached).await;
        }
    }

    // Fallback to parent TV series poster for episodes without individual thumbnails.
    if let Some(sid) = series_id {
        if let Some((Some(sp),)) =
            sqlx::query_as::<_, (Option<String>,)>("SELECT poster_path FROM series WHERE id = ?")
                .bind(&sid)
                .fetch_optional(&state.pool)
                .await?
        {
            let p = PathBuf::from(&sp);
            if tokio::fs::try_exists(&p).await.unwrap_or(false) {
                return serve_image_file(&p).await;
            }
        }
    }

    Err(AppError::NotFound(
        "No thumbnail available for this item yet; call POST /Items/:id/Images/Refresh".into(),
    ))
}

pub async fn refresh_item_artwork(
    State(state): State<AppState>,
    _auth: AuthUser,
    AxumPath(item_id): AxumPath<String>,
) -> AppResult<Json<ArtworkRefreshResult>> {
    let row = sqlx::query_as::<
        _,
        (
            String,
            String,
            Option<f64>,
            Option<String>,
            Option<i32>,
            Option<i32>,
        ),
    >(
        r#"
        SELECT title, file_path, duration_secs, series_name, season_number, episode_number
        FROM media_items
        WHERE id = ?
        "#,
    )
    .bind(&item_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((title, file_path, duration_secs, series_name, season_number, episode_number)) = row
    else {
        return Err(AppError::NotFound("Media item not found".into()));
    };

    let fetched = state
        .artwork
        .fetch_for_item(
            &item_id,
            &title,
            &PathBuf::from(file_path),
            duration_secs,
            series_name.as_deref(),
            season_number,
            episode_number,
        )
        .await;

    let Some(art) = fetched else {
        return Ok(Json(ArtworkRefreshResult {
            target_id: item_id,
            source: "none".into(),
            poster_url: None,
            overview: None,
            cached_locally: false,
        }));
    };

    let local_str = art
        .local_path
        .as_ref()
        .map(|p| p.to_string_lossy().to_string());
    let cached_locally = local_str.is_some();

    let now = chrono::Utc::now();
    let now_str = now.to_rfc3339();
    sqlx::query(
        r#"
        UPDATE media_items
        SET poster_path = COALESCE(?, poster_path),
            remote_poster_url = COALESCE(?, remote_poster_url),
            overview = COALESCE(?, overview),
            updated_at = ?
        WHERE id = ?
        "#,
    )
    .bind(&local_str)
    .bind(&art.remote_url)
    .bind(&art.overview)
    .bind(&now_str)
    .bind(&item_id)
    .execute(&state.pool)
    .await?;

    Ok(Json(ArtworkRefreshResult {
        target_id: item_id.clone(),
        source: art.source,
        poster_url: Some(format!("/Items/{item_id}/Images/Primary?v={}", now.timestamp())),
        overview: art.overview,
        cached_locally,
    }))
}

pub async fn get_series_primary_image(
    State(state): State<AppState>,
    _auth: AuthUser,
    AxumPath(series_id): AxumPath<String>,
) -> AppResult<Response> {
    let row = sqlx::query_as::<_, (Option<String>, Option<String>)>(
        "SELECT poster_path, remote_poster_url FROM series WHERE id = ?",
    )
    .bind(&series_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((poster_path, remote_url)) = row else {
        return Err(AppError::NotFound("Series not found".into()));
    };

    if let Some(local) = poster_path {
        let p = PathBuf::from(&local);
        if tokio::fs::try_exists(&p).await.unwrap_or(false) {
            return serve_image_file(&p).await;
        }
    }

    if let Some(url) = remote_url {
        if let Some(cached) = state
            .artwork
            .download_to_cache(&format!("series_{series_id}"), &url)
            .await
        {
            let _ = sqlx::query("UPDATE series SET poster_path = ? WHERE id = ?")
                .bind(cached.to_string_lossy().to_string())
                .bind(&series_id)
                .execute(&state.pool)
                .await;
            return serve_image_file(&cached).await;
        }
    }

    Err(AppError::NotFound(
        "No poster available for this series yet; call POST /Shows/:id/Images/Refresh".into(),
    ))
}

pub async fn refresh_series_artwork(
    State(state): State<AppState>,
    _auth: AuthUser,
    AxumPath(series_id): AxumPath<String>,
) -> AppResult<Json<ArtworkRefreshResult>> {
    let row = sqlx::query_as::<_, (String,)>("SELECT name FROM series WHERE id = ?")
        .bind(&series_id)
        .fetch_optional(&state.pool)
        .await?;

    let Some((series_name,)) = row else {
        return Err(AppError::NotFound("Series not found".into()));
    };

    let sample_path = sqlx::query_as::<_, (String,)>(
        "SELECT file_path FROM media_items WHERE series_id = ? LIMIT 1",
    )
    .bind(&series_id)
    .fetch_optional(&state.pool)
    .await?
    .map(|(p,)| PathBuf::from(p));

    let fetched = state
        .artwork
        .fetch_for_series(&series_id, &series_name, sample_path.as_deref())
        .await;

    let Some(art) = fetched else {
        return Ok(Json(ArtworkRefreshResult {
            target_id: series_id,
            source: "none".into(),
            poster_url: None,
            overview: None,
            cached_locally: false,
        }));
    };

    let local_str = art
        .local_path
        .as_ref()
        .map(|p| p.to_string_lossy().to_string());
    let cached_locally = local_str.is_some();

    let now = chrono::Utc::now();
    let now_str = now.to_rfc3339();
    sqlx::query(
        r#"
        UPDATE series
        SET poster_path = COALESCE(?, poster_path),
            remote_poster_url = COALESCE(?, remote_poster_url),
            overview = COALESCE(?, overview),
            updated_at = ?
        WHERE id = ?
        "#,
    )
    .bind(&local_str)
    .bind(&art.remote_url)
    .bind(&art.overview)
    .bind(&now_str)
    .bind(&series_id)
    .execute(&state.pool)
    .await?;

    Ok(Json(ArtworkRefreshResult {
        target_id: series_id.clone(),
        source: art.source,
        poster_url: Some(format!("/Shows/{series_id}/Images/Primary?v={}", now.timestamp())),
        overview: art.overview,
        cached_locally,
    }))
}
