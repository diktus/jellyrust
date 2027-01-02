use std::path::PathBuf;

use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use jellyrust_core::SubtitleTrackDto;
use serde::Deserialize;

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

    // Native Google Drive HTTP 206 Range passthrough + transparent AES-256-CTR Vault decryption
    if let Some(drive_file_id) = gdrive::extract_gdrive_file_id(&file_path) {
        return gdrive::stream::stream_gdrive_with_range(
            &state.gdrive,
            &state.vault,
            drive_file_id,
            &container,
            &headers,
            None,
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

#[derive(Debug, Deserialize, Default)]
pub struct SubtitleStreamQuery {
    /// Timing shift in seconds: positive = later/slower, negative = earlier/faster.
    pub offset: Option<f64>,
}

pub async fn subtitle_vtt(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path((item_id, sub_id)): Path<(String, String)>,
    Query(query): Query<SubtitleStreamQuery>,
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

    let raw_vtt = if is_external != 0 {
        let Some(p) = file_path else {
            return Err(AppError::NotFound("External subtitle file missing".into()));
        };
        if let Some(sub_drive_id) = gdrive::extract_gdrive_file_id(&p) {
            let (raw_bytes, _) = state
                .gdrive
                .download_bytes(sub_drive_id, 2 * 1024 * 1024)
                .await?;
            let plain_bytes = state.vault.decrypt_bytes_if_encrypted(raw_bytes).await;
            let raw = subtitle::decode_subtitle_bytes(&plain_bytes);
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

    let offset_secs = query.offset.unwrap_or(0.0);
    let vtt = if offset_secs.is_finite() && offset_secs.abs() >= 0.0005 {
        subtitle::shift_webvtt_timestamps(&raw_vtt, offset_secs)
    } else {
        raw_vtt
    };

    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/vtt; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        vtt,
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
pub struct UploadSubtitleRequest {
    pub filename: String,
    pub content: String,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

/// Uploads an external `.srt` / `.vtt` subtitle file to the STB server so it immediately
/// syncs across macOS, Android, WebUI, and Windows clients (survives Google Drive re-scans).
pub async fn upload_item_subtitle(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(item_id): Path<String>,
    Json(req): Json<UploadSubtitleRequest>,
) -> AppResult<Json<SubtitleTrackDto>> {
    let exists: Option<(String,)> = sqlx::query_as("SELECT id FROM media_items WHERE id = ?")
        .bind(&item_id)
        .fetch_optional(&state.pool)
        .await?;
    if exists.is_none() {
        return Err(AppError::NotFound("Media item not found".into()));
    }

    let trimmed = req.content.trim();
    if trimmed.is_empty() {
        return Err(AppError::BadRequest("Subtitle file content is empty".into()));
    }
    if req.content.len() > 2 * 1024 * 1024 {
        return Err(AppError::BadRequest(
            "Subtitle file exceeds 2 MiB maximum size".into(),
        ));
    }

    let filename = req.filename.trim();
    let raw_ext = std::path::Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_else(|| "srt".to_string());
    let format = match raw_ext.as_str() {
        "vtt" => "vtt".to_string(),
        _ => "srt".to_string(),
    };

    let detected_lang = req
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
        .unwrap_or_else(|| detect_uploaded_sub_lang(filename));

    let clean_title = req
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let base = std::path::Path::new(filename)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Subtitle");
            format!("Upload · {base}")
        });

    let subs_dir = state.config.artwork_dir.join("uploaded_subtitles");
    tokio::fs::create_dir_all(&subs_dir).await?;

    // Replace existing uploaded track with identical title on the same item to avoid duplicates.
    let old_rows = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT id, file_path FROM subtitles WHERE item_id = ? AND title = ? AND file_path LIKE '%uploaded_subtitles%'",
    )
    .bind(&item_id)
    .bind(&clean_title)
    .fetch_all(&state.pool)
    .await?;
    for (old_id, old_path) in old_rows {
        let _ = sqlx::query("DELETE FROM subtitles WHERE id = ?")
            .bind(&old_id)
            .execute(&state.pool)
            .await;
        if let Some(p) = old_path {
            let _ = tokio::fs::remove_file(p).await;
        }
    }

    let sub_id = uuid::Uuid::new_v4().to_string();
    let dest_path = subs_dir.join(format!("{item_id}_{sub_id}.{format}"));
    tokio::fs::write(&dest_path, req.content.as_bytes()).await?;
    let dest_str = dest_path.to_string_lossy().to_string();

    sqlx::query(
        r#"
        INSERT INTO subtitles (id, item_id, language, title, format, file_path, stream_index, is_external)
        VALUES (?, ?, ?, ?, ?, ?, NULL, 1)
        "#,
    )
    .bind(&sub_id)
    .bind(&item_id)
    .bind(&detected_lang)
    .bind(&clean_title)
    .bind(&format)
    .bind(&dest_str)
    .execute(&state.pool)
    .await?;

    // Automatically make the newly uploaded subtitle the user's saved default for this item.
    let pref_val = format!("ext:{sub_id}");
    let now = chrono::Utc::now().to_rfc3339();
    let _ = sqlx::query(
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
    .bind(&pref_val)
    .execute(&state.pool)
    .await;

    Ok(Json(SubtitleTrackDto {
        id: sub_id,
        item_id,
        language: detected_lang,
        title: clean_title,
        format,
        is_external: true,
        stream_index: None,
    }))
}

pub async fn delete_item_subtitle(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path((item_id, sub_id)): Path<(String, String)>,
) -> AppResult<Json<serde_json::Value>> {
    let row = sqlx::query_as::<_, (Option<String>,)>(
        "SELECT file_path FROM subtitles WHERE id = ? AND item_id = ?",
    )
    .bind(&sub_id)
    .bind(&item_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((file_path,)) = row else {
        return Err(AppError::NotFound("Subtitle track not found".into()));
    };

    sqlx::query("DELETE FROM subtitles WHERE id = ? AND item_id = ?")
        .bind(&sub_id)
        .bind(&item_id)
        .execute(&state.pool)
        .await?;

    let pref_key = format!("ext:{sub_id}");
    let _ = sqlx::query(
        "UPDATE playback_progress SET preferred_subtitle = NULL WHERE item_id = ? AND preferred_subtitle = ?",
    )
    .bind(&item_id)
    .bind(&pref_key)
    .execute(&state.pool)
    .await;

    if let Some(p) = file_path {
        if p.contains("uploaded_subtitles") {
            let _ = tokio::fs::remove_file(p).await;
        }
    }

    Ok(Json(serde_json::json!({ "deleted": true, "id": sub_id })))
}

fn detect_uploaded_sub_lang(filename: &str) -> String {
    filename
        .split(|c: char| !c.is_alphanumeric())
        .find_map(|tok| match tok.to_lowercase().as_str() {
            "id" | "ind" | "indo" | "indonesian" | "bahasa" => Some("id".to_string()),
            "en" | "eng" | "english" => Some("en".to_string()),
            "ms" | "may" | "malay" => Some("ms".to_string()),
            "jp" | "jpn" | "japanese" => Some("jp".to_string()),
            "ko" | "kor" | "korean" => Some("ko".to_string()),
            "zh" | "chi" | "chinese" => Some("zh".to_string()),
            _ => None,
        })
        .unwrap_or_else(|| "id".to_string())
}
