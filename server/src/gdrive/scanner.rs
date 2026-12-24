use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
};

use chrono::Utc;
use jellyrust_core::{MediaKind, ScanReport};
use sqlx::SqlitePool;

use crate::{
    error::AppResult,
    gdrive::{DriveFile, GoogleDriveService, GDRIVE_FOLDER_MIME, GDRIVE_PREFIX},
    media::artwork::PublicArtworkFetcher,
    scanner::episode,
};

const VIDEO_EXTS: &[&str] = &["mp4", "m4v", "mkv", "webm", "mov", "avi", "ts"];
const AUDIO_EXTS: &[&str] = &["mp3", "flac", "m4a", "ogg", "opus", "wav"];
const SUBTITLE_EXTS: &[&str] = &["srt", "vtt"];

fn classify_drive_file(name: &str, mime_type: &str) -> Option<(MediaKind, String)> {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    if VIDEO_EXTS.contains(&ext.as_str()) {
        Some((MediaKind::Video, ext))
    } else if AUDIO_EXTS.contains(&ext.as_str()) {
        Some((MediaKind::Audio, ext))
    } else if mime_type.starts_with("video/") {
        Some((MediaKind::Video, if ext.is_empty() { "mp4".into() } else { ext }))
    } else if mime_type.starts_with("audio/") {
        Some((MediaKind::Audio, if ext.is_empty() { "mp3".into() } else { ext }))
    } else {
        None
    }
}

fn is_subtitle_file(name: &str) -> Option<String> {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())?;
    if SUBTITLE_EXTS.contains(&ext.as_str()) {
        Some(ext)
    } else {
        None
    }
}

async fn upsert_series(
    pool: &SqlitePool,
    library_id: &str,
    series_name: &str,
    now: &str,
) -> AppResult<(String, bool)> {
    if let Some((id,)) = sqlx::query_as::<_, (String,)>(
        "SELECT id FROM series WHERE library_id = ? AND name = ?",
    )
    .bind(library_id)
    .bind(series_name)
    .fetch_optional(pool)
    .await?
    {
        sqlx::query("UPDATE series SET updated_at = ? WHERE id = ?")
            .bind(now)
            .bind(&id)
            .execute(pool)
            .await?;
        return Ok((id, false));
    }

    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO series (id, library_id, name, updated_at) VALUES (?, ?, ?, ?)")
        .bind(&id)
        .bind(library_id)
        .bind(series_name)
        .bind(now)
        .execute(pool)
        .await?;
    Ok((id, true))
}

/// Recursively scans a Google Drive folder using Drive API v3 (`files.list`).
/// Extracts video width/height/duration directly from Google Drive metadata (zero ffprobe, zero FUSE),
/// detects TV Series/Season/Episode hierarchy, indexes sidecar .srt/.vtt subtitles, and fetches artwork.
pub async fn scan_gdrive_library(
    pool: &SqlitePool,
    gdrive: &GoogleDriveService,
    artwork: &PublicArtworkFetcher,
    library_id: &str,
    root_folder_id: &str,
) -> AppResult<ScanReport> {
    let mut scanned_files = 0usize;
    let mut added_items = 0usize;
    let mut updated_items = 0usize;
    let mut subtitles_indexed = 0usize;
    let mut series_seen: HashSet<String> = HashSet::new();
    let mut artwork_fetched = 0usize;

    let virtual_root = PathBuf::from("/gdrive");
    let mut queue: VecDeque<(String, PathBuf)> = VecDeque::new();
    let mut visited_folders: HashSet<String> = HashSet::new();

    queue.push_back((root_folder_id.to_string(), virtual_root.clone()));

    while let Some((folder_id, rel_dir)) = queue.pop_front() {
        if !visited_folders.insert(folder_id.clone()) {
            continue;
        }

        let children = gdrive.list_children(&folder_id).await?;

        // Partition children in this Drive folder into subfolders, media files, and sidecar subtitles.
        let mut media_files: Vec<(DriveFile, MediaKind, String)> = Vec::new();
        let mut subtitle_files: Vec<(DriveFile, String)> = Vec::new();

        for file in children {
            if file.mime_type == GDRIVE_FOLDER_MIME {
                let next_dir = rel_dir.join(&file.name);
                queue.push_back((file.id, next_dir));
            } else if let Some(sub_ext) = is_subtitle_file(&file.name) {
                subtitle_files.push((file, sub_ext));
            } else if let Some((kind, container)) = classify_drive_file(&file.name, &file.mime_type)
            {
                media_files.push((file, kind, container));
            }
        }

        // Index subtitle stems for fast matching in this folder
        let mut subs_by_stem: HashMap<String, Vec<(String, String, String, String)>> =
            HashMap::new();
        for (sub_file, sub_ext) in &subtitle_files {
            if let Some(sub_stem) = Path::new(&sub_file.name)
                .file_stem()
                .and_then(|s| s.to_str())
            {
                // Store under full stem and base stem before language code (e.g. Movie.id.srt -> Movie)
                subs_by_stem
                    .entry(sub_stem.to_string())
                    .or_default()
                    .push((
                        sub_file.id.clone(),
                        "und".into(),
                        format!("Drive ({sub_ext})"),
                        sub_ext.clone(),
                    ));
                if let Some((base, lang_part)) = sub_stem.rsplit_once('.') {
                    if lang_part.len() <= 5 {
                        let lang = lang_part.to_lowercase();
                        subs_by_stem
                            .entry(base.to_string())
                            .or_default()
                            .push((
                                sub_file.id.clone(),
                                lang.clone(),
                                format!("Drive {} ({sub_ext})", lang.to_uppercase()),
                                sub_ext.clone(),
                            ));
                    }
                }
            }
        }

        for (file, kind, container) in media_files {
            scanned_files += 1;
            let file_uri = format!("{GDRIVE_PREFIX}{}", file.id);
            let virtual_path = rel_dir.join(&file.name);
            let size_bytes = file
                .size
                .as_deref()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);

            // Free metadata straight from Google Drive API (no ffprobe / no download needed!)
            let width = file.video_media_metadata.as_ref().and_then(|m| m.width);
            let height = file.video_media_metadata.as_ref().and_then(|m| m.height);
            let duration_secs = file
                .video_media_metadata
                .as_ref()
                .and_then(|m| m.duration_millis.as_deref())
                .and_then(|ms| ms.parse::<f64>().ok())
                .map(|ms| ms / 1000.0);

            let now = Utc::now().to_rfc3339();

            let parsed_ep = if kind == MediaKind::Video {
                episode::parse_episode_info(&virtual_path, &virtual_root)
            } else {
                None
            };

            let (series_id, series_name, season_number, episode_number, episode_title, title) =
                if let Some(ep) = parsed_ep {
                    let (sid, is_new_series) =
                        upsert_series(pool, library_id, &ep.series_name, &now).await?;
                    if is_new_series || !series_seen.contains(&sid) {
                        let has_existing_poster = sqlx::query_as::<_, (Option<String>,)>(
                            "SELECT poster_path FROM series WHERE id = ?",
                        )
                        .bind(&sid)
                        .fetch_optional(pool)
                        .await?
                        .and_then(|(p,)| p)
                        .is_some();

                        if !has_existing_poster {
                            if let Some(art) =
                                artwork.fetch_for_series(&sid, &ep.series_name, None).await
                            {
                                let local = art
                                    .local_path
                                    .as_ref()
                                    .map(|p| p.to_string_lossy().to_string());
                                sqlx::query(
                                    r#"
                                    UPDATE series
                                    SET poster_path = COALESCE(?, poster_path),
                                        remote_poster_url = COALESCE(?, remote_poster_url),
                                        overview = COALESCE(?, overview)
                                    WHERE id = ?
                                    "#,
                                )
                                .bind(&local)
                                .bind(&art.remote_url)
                                .bind(&art.overview)
                                .bind(&sid)
                                .execute(pool)
                                .await?;
                                artwork_fetched += 1;
                            }
                        }
                        series_seen.insert(sid.clone());
                    }

                    let display_title = match &ep.episode_title {
                        Some(t) => format!(
                            "{} — S{:02}E{:02} · {}",
                            ep.series_name, ep.season_number, ep.episode_number, t
                        ),
                        None => format!(
                            "{} — S{:02}E{:02}",
                            ep.series_name, ep.season_number, ep.episode_number
                        ),
                    };

                    (
                        Some(sid),
                        Some(ep.series_name),
                        Some(ep.season_number),
                        Some(ep.episode_number),
                        ep.episode_title,
                        display_title,
                    )
                } else {
                    let plain = Path::new(&file.name)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&file.name)
                        .replace(['.', '_'], " ");
                    (None, None, None, None, None, plain)
                };

            let existing = sqlx::query_as::<_, (String, Option<String>)>(
                "SELECT id, poster_path FROM media_items WHERE file_path = ?",
            )
            .bind(&file_uri)
            .fetch_optional(pool)
            .await?;

            let (item_id, had_poster) = if let Some((id, poster_path)) = existing {
                updated_items += 1;
                sqlx::query(
                    r#"
                    UPDATE media_items
                    SET title = ?, kind = ?, container = ?, size_bytes = ?,
                        duration_secs = COALESCE(?, duration_secs),
                        width = COALESCE(?, width),
                        height = COALESCE(?, height),
                        updated_at = ?,
                        series_id = ?, series_name = ?, season_number = ?, episode_number = ?, episode_title = ?
                    WHERE id = ?
                    "#,
                )
                .bind(&title)
                .bind(kind.as_str())
                .bind(&container)
                .bind(size_bytes)
                .bind(duration_secs)
                .bind(width)
                .bind(height)
                .bind(&now)
                .bind(&series_id)
                .bind(&series_name)
                .bind(season_number)
                .bind(episode_number)
                .bind(&episode_title)
                .bind(&id)
                .execute(pool)
                .await?;
                (id, poster_path.is_some())
            } else {
                added_items += 1;
                let id = uuid::Uuid::new_v4().to_string();
                sqlx::query(
                    r#"
                    INSERT INTO media_items (
                        id, library_id, title, file_path, kind, container, size_bytes,
                        duration_secs, width, height, video_codec, audio_codec, bitrate, updated_at,
                        series_id, series_name, season_number, episode_number, episode_title
                    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL, NULL, ?, ?, ?, ?, ?, ?)
                    "#,
                )
                .bind(&id)
                .bind(library_id)
                .bind(&title)
                .bind(&file_uri)
                .bind(kind.as_str())
                .bind(&container)
                .bind(size_bytes)
                .bind(duration_secs)
                .bind(width)
                .bind(height)
                .bind(&now)
                .bind(&series_id)
                .bind(&series_name)
                .bind(season_number)
                .bind(episode_number)
                .bind(&episode_title)
                .execute(pool)
                .await?;
                (id, false)
            };

            // Public source artwork (TVMaze/iTunes/TMDB) first, else Google Drive thumbnailLink.
            if !had_poster {
                let fetched = artwork
                    .fetch_for_item(
                        &item_id,
                        &title,
                        &virtual_path,
                        duration_secs,
                        series_name.as_deref(),
                        season_number,
                        episode_number,
                    )
                    .await;

                if let Some(art) = fetched {
                    let local = art
                        .local_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().to_string());
                    sqlx::query(
                        r#"
                        UPDATE media_items
                        SET poster_path = COALESCE(?, poster_path),
                            remote_poster_url = COALESCE(?, remote_poster_url),
                            overview = COALESCE(?, overview)
                        WHERE id = ?
                        "#,
                    )
                    .bind(&local)
                    .bind(&art.remote_url)
                    .bind(&art.overview)
                    .bind(&item_id)
                    .execute(pool)
                    .await?;
                    artwork_fetched += 1;
                } else if let Some(thumb_url) = &file.thumbnail_link {
                    let local = artwork
                        .download_to_cache(&format!("item_{item_id}"), thumb_url)
                        .await
                        .map(|p| p.to_string_lossy().to_string());
                    sqlx::query(
                        r#"
                        UPDATE media_items
                        SET poster_path = COALESCE(?, poster_path),
                            remote_poster_url = COALESCE(?, remote_poster_url)
                        WHERE id = ?
                        "#,
                    )
                    .bind(&local)
                    .bind(thumb_url)
                    .bind(&item_id)
                    .execute(pool)
                    .await?;
                    artwork_fetched += 1;
                }
            }

            // Re-index sidecar subtitles from the same Google Drive folder.
            sqlx::query("DELETE FROM subtitles WHERE item_id = ?")
                .bind(&item_id)
                .execute(pool)
                .await?;

            if let Some(media_stem) = Path::new(&file.name)
                .file_stem()
                .and_then(|s| s.to_str())
            {
                if let Some(matched_subs) = subs_by_stem.get(media_stem) {
                    let mut seen_sub_ids = HashSet::new();
                    for (sub_drive_id, lang, sub_title, sub_fmt) in matched_subs {
                        if !seen_sub_ids.insert(sub_drive_id) {
                            continue;
                        }
                        let sub_id = uuid::Uuid::new_v4().to_string();
                        let sub_uri = format!("{GDRIVE_PREFIX}{sub_drive_id}");
                        sqlx::query(
                            r#"
                            INSERT INTO subtitles (id, item_id, language, title, format, file_path, stream_index, is_external)
                            VALUES (?, ?, ?, ?, ?, ?, NULL, 1)
                            "#,
                        )
                        .bind(&sub_id)
                        .bind(&item_id)
                        .bind(lang)
                        .bind(sub_title)
                        .bind(sub_fmt)
                        .bind(&sub_uri)
                        .execute(pool)
                        .await?;
                        subtitles_indexed += 1;
                    }
                }
            }
        }
    }

    Ok(ScanReport {
        library_id: library_id.to_string(),
        scanned_files,
        added_items,
        updated_items,
        subtitles_indexed,
        series_indexed: series_seen.len(),
        artwork_fetched,
    })
}
