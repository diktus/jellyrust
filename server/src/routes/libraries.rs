use std::path::PathBuf;

use axum::{
    extract::{Path, State},
    Json,
};
use chrono::{DateTime, Utc};
use jellyrust_core::{CreateLibraryRequest, LibraryDto, LibraryKind, ScanReport};

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    gdrive::{self, GDRIVE_PREFIX},
    iptv,
    scanner,
    state::AppState,
};

pub async fn list_libraries(
    State(state): State<AppState>,
    _auth: AuthUser,
) -> AppResult<Json<Vec<LibraryDto>>> {
    let rows = sqlx::query_as::<_, (String, String, String, String, String, i64)>(
        r#"
        SELECT l.id, l.name, l.path, l.kind, l.created_at,
               CASE
                   WHEN LOWER(l.kind) = 'iptv'
                       THEN (SELECT COUNT(*) FROM iptv_channels c WHERE c.library_id = l.id)
                   ELSE COUNT(m.id)
               END AS item_count
        FROM libraries l
        LEFT JOIN media_items m ON m.library_id = l.id
        GROUP BY l.id
        ORDER BY l.name ASC
        "#,
    )
    .fetch_all(&state.pool)
    .await?;

    let libs = rows
        .into_iter()
        .map(|(id, name, path, kind, created_at_str, item_count)| {
            let created_at = DateTime::parse_from_rfc3339(&created_at_str)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            LibraryDto {
                id,
                name,
                path,
                kind: LibraryKind::from_str_lossy(&kind),
                item_count,
                created_at,
            }
        })
        .collect();

    Ok(Json(libs))
}

pub async fn create_library(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<CreateLibraryRequest>,
) -> AppResult<Json<LibraryDto>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can add libraries".into(),
        ));
    }

    let trimmed_path = req.path.trim();
    let mut effective_kind = req.kind;

    // Support native Google Drive libraries, IPTV M3U playlists (URL or local .m3u/.m3u8), or local directories
    let canonical = if let Some(folder_id) = gdrive::parse_gdrive_folder_id(trimmed_path) {
        format!("{GDRIVE_PREFIX}{folder_id}")
    } else if req.kind == LibraryKind::Iptv || iptv::is_iptv_source(trimmed_path) {
        effective_kind = LibraryKind::Iptv;
        let lower = trimmed_path.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            trimmed_path.to_string()
        } else {
            let path_buf = PathBuf::from(trimmed_path);
            if !path_buf.exists() || !path_buf.is_file() {
                return Err(AppError::BadRequest(format!(
                    "Playlist IPTV tidak ditemukan: {} (gunakan URL https://.../index.m3u atau path file .m3u lokal)",
                    path_buf.display()
                )));
            }
            path_buf
                .canonicalize()
                .unwrap_or(path_buf)
                .to_string_lossy()
                .to_string()
        }
    } else {
        let path_buf = PathBuf::from(trimmed_path);
        if !path_buf.exists() || !path_buf.is_dir() {
            return Err(AppError::BadRequest(format!(
                "Library path does not exist or is not a directory: {} (untuk Google Drive gunakan gdrive://<folder_id>, untuk IPTV gunakan URL .m3u)",
                path_buf.display()
            )));
        }
        path_buf
            .canonicalize()
            .unwrap_or(path_buf)
            .to_string_lossy()
            .to_string()
    };

    let id = uuid::Uuid::new_v4().to_string();
    let now = Utc::now();

    sqlx::query(
        "INSERT INTO libraries (id, name, path, kind, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(req.name.trim())
    .bind(&canonical)
    .bind(effective_kind.as_str())
    .bind(now.to_rfc3339())
    .execute(&state.pool)
    .await
    .map_err(|e| AppError::Conflict(format!("Could not create library (duplicate path?): {e}")))?;

    Ok(Json(LibraryDto {
        id,
        name: req.name.trim().to_string(),
        path: canonical,
        kind: effective_kind,
        item_count: 0,
        created_at: now,
    }))
}

pub async fn scan_library_route(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<ScanReport>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can trigger library scans".into(),
        ));
    }

    let row = sqlx::query_as::<_, (String, String)>("SELECT path, kind FROM libraries WHERE id = ?")
        .bind(&id)
        .fetch_optional(&state.pool)
        .await?;

    let Some((path, kind_str)) = row else {
        return Err(AppError::NotFound("Library not found".into()));
    };
    let lib_kind = LibraryKind::from_str_lossy(&kind_str);

    let scan_lock = state.scheduler.scan_lock();
    let _guard = scan_lock.lock().await;

    let report = if lib_kind == LibraryKind::Iptv || iptv::is_iptv_source(&path) {
        let (_changed, rep) =
            iptv::check_and_scan_iptv_library(&state.pool, &id, &path, true).await?;
        rep
    } else if let Some(folder_id) = gdrive::parse_gdrive_folder_id(&path) {
        gdrive::scanner::scan_gdrive_library(
            &state.pool,
            &state.gdrive,
            &state.vault,
            &state.artwork,
            &id,
            lib_kind,
            &folder_id,
        )
        .await?
    } else {
        scanner::scan_library(
            &state.pool,
            &state.config.ffprobe_bin,
            &state.artwork,
            &id,
            &PathBuf::from(path),
        )
        .await?
    };

    Ok(Json(report))
}

#[derive(Debug, serde::Deserialize)]
pub struct CheckNowQuery {
    #[serde(default)]
    pub force: bool,
}

pub async fn get_scheduler_status(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<crate::scheduler::SchedulerStatusDto>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can view auto-scan scheduler status".into(),
        ));
    }
    Ok(Json(state.scheduler.status().await))
}

pub async fn update_scheduler_config(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<crate::scheduler::UpdateSchedulerRequest>,
) -> AppResult<Json<crate::scheduler::SchedulerStatusDto>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can configure auto-scan scheduler".into(),
        ));
    }
    let status = state
        .scheduler
        .update_config(req.enabled, req.interval_secs)
        .await?;
    Ok(Json(status))
}

pub async fn trigger_scheduler_check(
    State(state): State<AppState>,
    auth: AuthUser,
    axum::extract::Query(query): axum::extract::Query<CheckNowQuery>,
) -> AppResult<Json<crate::scheduler::SchedulerStatusDto>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can trigger scheduler checks".into(),
        ));
    }
    let status = state
        .scheduler
        .check_and_scan_once(&state, query.force)
        .await?;
    Ok(Json(status))
}

pub async fn delete_library(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can delete libraries".into(),
        ));
    }

    let existing = sqlx::query_as::<_, (String, String)>(
        "SELECT name, path FROM libraries WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((name, path)) = existing else {
        return Err(AppError::NotFound("Library not found".into()));
    };

    let mut tx = state.pool.begin().await?;

    sqlx::query(
        "DELETE FROM subtitles WHERE item_id IN (SELECT id FROM media_items WHERE library_id = ?)",
    )
    .bind(&id)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "DELETE FROM playback_progress WHERE item_id IN (SELECT id FROM media_items WHERE library_id = ?)",
    )
    .bind(&id)
    .execute(&mut *tx)
    .await?;

    let removed_items = sqlx::query("DELETE FROM media_items WHERE library_id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?
        .rows_affected();

    let removed_series = sqlx::query("DELETE FROM series WHERE library_id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?
        .rows_affected();

    let removed_channels = sqlx::query("DELETE FROM iptv_channels WHERE library_id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?
        .rows_affected();

    let sync_key = format!("iptv_sync:{id}");
    sqlx::query("DELETE FROM server_meta WHERE key = ?")
        .bind(&sync_key)
        .execute(&mut *tx)
        .await?;

    sqlx::query("DELETE FROM libraries WHERE id = ?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;

    Ok(Json(serde_json::json!({
        "deleted": true,
        "id": id,
        "name": name,
        "path": path,
        "removed_items": removed_items,
        "removed_series": removed_series,
        "removed_channels": removed_channels,
    })))
}

