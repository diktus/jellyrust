use std::path::PathBuf;

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    gdrive,
    media::{stream, subtitle},
    state::AppState,
};

async fn resolve_item_path_and_container(
    state: &AppState,
    item_id: &str,
) -> AppResult<(String, String)> {
    let row = sqlx::query_as::<_, (String, String)>(
        "SELECT file_path, container FROM media_items WHERE id = ?",
    )
    .bind(item_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some(res) = row else {
        return Err(AppError::NotFound("Media item not found".into()));
    };

    Ok(res)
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
    let (file_path, container) = resolve_item_path_and_container(&state, &id).await?;

    // Native Google Drive HTTP 206 Range passthrough (zero local disk cache!)
    if let Some(drive_file_id) = gdrive::extract_gdrive_file_id(&file_path) {
        return gdrive::stream::stream_gdrive_with_range(
            &state.gdrive,
            drive_file_id,
            &container,
            &headers,
        )
        .await;
    }

    stream::stream_file_with_range(
        &PathBuf::from(file_path),
        &headers,
        state.config.stream_chunk_bytes,
    )
    .await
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
    let (file_path, _) = resolve_item_path_and_container(&state, &id).await?;
    if gdrive::is_gdrive_path(&file_path) {
        return Err(AppError::TranscodingDisabled(
            "Google Drive libraries use native Direct Play passthrough without transcoding.".into(),
        ));
    }
    let playlist = state
        .transcode
        .ensure_hls_playlist(&id, &PathBuf::from(file_path), Some(&auth.raw_token))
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
    let row = sqlx::query_as::<_, (Option<String>, Option<i32>, i64, String)>(
        "SELECT file_path, stream_index, is_external, format FROM subtitles WHERE id = ? AND item_id = ?",
    )
    .bind(&sub_id)
    .bind(&item_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((file_path, stream_index, is_external, format)) = row else {
        return Err(AppError::NotFound("Subtitle track not found".into()));
    };

    let vtt = if is_external != 0 {
        let Some(p) = file_path else {
            return Err(AppError::NotFound("External subtitle file missing".into()));
        };
        if let Some(sub_drive_id) = gdrive::extract_gdrive_file_id(&p) {
            let raw = state
                .gdrive
                .download_text_file(sub_drive_id, 2 * 1024 * 1024)
                .await?;
            if format.eq_ignore_ascii_case("vtt") {
                if raw.trim_start_matches('\u{feff}').starts_with("WEBVTT") {
                    raw
                } else {
                    format!("WEBVTT\n\n{raw}")
                }
            } else {
                subtitle::srt_to_vtt(&raw)
            }
        } else {
            subtitle::load_external_subtitle_as_vtt(&PathBuf::from(p)).await?
        }
    } else {
        if !state.config.transcoding_enabled {
            return Err(AppError::TranscodingDisabled(
                "Embedded subtitle extraction requires FFmpeg transcoding; place an external .srt or .vtt sidecar next to the video."
                    .into(),
            ));
        }
        let (media_path, _) = resolve_item_path_and_container(&state, &item_id).await?;
        if gdrive::is_gdrive_path(&media_path) {
            return Err(AppError::TranscodingDisabled(
                "Embedded subtitle extraction is not supported for Google Drive streams; place a sidecar .srt/.vtt in the same Drive folder."
                    .into(),
            ));
        }
        let idx = stream_index.unwrap_or(0);
        subtitle::extract_embedded_subtitle_vtt(
            &state.config.ffmpeg_bin,
            &PathBuf::from(media_path),
            idx,
        )
        .await?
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
