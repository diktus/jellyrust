use std::path::PathBuf;

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    media::{stream, subtitle},
    state::AppState,
};

async fn resolve_item_path(state: &AppState, item_id: &str) -> AppResult<PathBuf> {
    let row = sqlx::query_as::<_, (String,)>("SELECT file_path FROM media_items WHERE id = ?")
        .bind(item_id)
        .fetch_optional(&state.pool)
        .await?;

    let Some((file_path,)) = row else {
        return Err(AppError::NotFound("Media item not found".into()));
    };

    Ok(PathBuf::from(file_path))
}

pub async fn direct_stream(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let _permit = state.stream_semaphore.try_acquire().map_err(|_| {
        AppError::ServiceUnavailable("Maximum concurrent Direct Play streams reached".into())
    })?;
    let path = resolve_item_path(&state, &id).await?;
    stream::stream_file_with_range(&path, &headers, state.config.stream_chunk_bytes).await
}

#[cfg(feature = "transcoding")]
pub async fn hls_master(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    if !state.config.transcoding_enabled {
        return Err(AppError::TranscodingDisabled(
            "HLS transcoding is disabled on this server; use Direct Play (/Videos/:id/stream)."
                .into(),
        ));
    }
    let path = resolve_item_path(&state, &id).await?;
    let playlist = state
        .transcode
        .ensure_hls_playlist(&id, &path, Some(&auth.raw_token))
        .await?;

    Ok((
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/vnd.apple.mpegurl"),
        )],
        playlist,
    )
        .into_response())
}

#[cfg(not(feature = "transcoding"))]
pub async fn hls_master(
    State(_state): State<AppState>,
    _auth: AuthUser,
    Path(_id): Path<String>,
) -> AppResult<Response> {
    Err(AppError::TranscodingDisabled(
        "Transcoding is disabled in this low-RAM build (Direct Play only). Use /Videos/:id/stream."
            .into(),
    ))
}

#[cfg(feature = "transcoding")]
pub async fn hls_segment(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path((id, segment)): Path<(String, String)>,
) -> AppResult<Response> {
    if !state.config.transcoding_enabled {
        return Err(AppError::TranscodingDisabled(
            "HLS transcoding is disabled on this server.".into(),
        ));
    }
    let seg_path = state.transcode.resolve_segment_path(&id, &segment)?;
    let bytes = tokio::fs::read(&seg_path)
        .await
        .map_err(|_| AppError::NotFound("HLS segment not ready or not found".into()))?;

    let content_type = if segment.ends_with(".m3u8") {
        "application/vnd.apple.mpegurl"
    } else if segment.ends_with(".m4s") {
        "video/iso.segment"
    } else {
        "video/mp2t"
    };

    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, HeaderValue::from_static(content_type))],
        bytes,
    )
        .into_response())
}

#[cfg(not(feature = "transcoding"))]
pub async fn hls_segment(
    State(_state): State<AppState>,
    _auth: AuthUser,
    Path((_id, _segment)): Path<(String, String)>,
) -> AppResult<Response> {
    Err(AppError::TranscodingDisabled(
        "Transcoding is disabled in this low-RAM build (Direct Play only).".into(),
    ))
}

pub async fn subtitle_vtt(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path((item_id, sub_id)): Path<(String, String)>,
) -> AppResult<Response> {
    let row = sqlx::query_as::<_, (Option<String>, Option<i32>, i64)>(
        "SELECT file_path, stream_index, is_external FROM subtitles WHERE id = ? AND item_id = ?",
    )
    .bind(&sub_id)
    .bind(&item_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((file_path, stream_index, is_external)) = row else {
        return Err(AppError::NotFound("Subtitle track not found".into()));
    };

    let vtt = if is_external != 0 {
        let Some(p) = file_path else {
            return Err(AppError::NotFound("External subtitle file missing".into()));
        };
        subtitle::load_external_subtitle_as_vtt(&PathBuf::from(p)).await?
    } else {
        if !state.config.transcoding_enabled {
            return Err(AppError::TranscodingDisabled(
                "Embedded subtitle extraction requires FFmpeg transcoding; place an external .srt or .vtt sidecar next to the video."
                    .into(),
            ));
        }
        let media_path = resolve_item_path(&state, &item_id).await?;
        let idx = stream_index.unwrap_or(0);
        subtitle::extract_embedded_subtitle_vtt(&state.config.ffmpeg_bin, &media_path, idx).await?
    };

    Ok((
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/vtt; charset=utf-8"),
        )],
        vtt,
    )
        .into_response())
}
