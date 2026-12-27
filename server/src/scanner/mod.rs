pub mod episode;

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use chrono::Utc;
use jellyrust_core::{MediaKind, ScanReport};
use sqlx::SqlitePool;
use walkdir::WalkDir;

use crate::{
    error::AppResult,
    media::{artwork::PublicArtworkFetcher, probe::probe_media},
};

const VIDEO_EXTS: &[&str] = &["mp4", "m4v", "mkv", "webm", "mov", "avi", "ts"];
const AUDIO_EXTS: &[&str] = &["mp3", "flac", "m4a", "ogg", "opus", "wav"];
const SUBTITLE_EXTS: &[&str] = &["srt", "vtt"];

fn classify_media(path: &Path) -> Option<(MediaKind, String)> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    if VIDEO_EXTS.contains(&ext.as_str()) {
        Some((MediaKind::Video, ext))
    } else if AUDIO_EXTS.contains(&ext.as_str()) {
        Some((MediaKind::Audio, ext))
    } else {
        None
    }
}

fn find_sidecar_subtitles(media_path: &Path) -> Vec<(PathBuf, String, String)> {
    let Some(parent) = media_path.parent() else {
        return Vec::new();
    };
    let Some(stem) = media_path.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };

    let mut subs = Vec::new();
    let Ok(entries) = std::fs::read_dir(parent) else {
        return subs;
    };

    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let Some(ext) = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
        else {
            continue;
        };
        if !SUBTITLE_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let Some(sub_stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };

        if sub_stem == stem {
            subs.push((p, "und".to_string(), format!("External ({ext})")));
        } else if let Some(rest) = sub_stem.strip_prefix(&format!("{stem}.")) {
            let lang = rest.split('.').next().unwrap_or("und").to_lowercase();
            let title = format!("External {} ({ext})", lang.to_uppercase());
            subs.push((p, lang, title));
        }
    }

    subs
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
    sqlx::query(
        "INSERT INTO series (id, library_id, name, updated_at) VALUES (?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(library_id)
    .bind(series_name)
    .bind(now)
    .execute(pool)
    .await?;
    Ok((id, true))
}

/// Scans a library folder recursively, parses TV Series/Season/Episode hierarchy, probes files with `ffprobe`,
/// extracts thumbnails from public/local sources, indexes subtitles, and persists into SQLite.
pub async fn scan_library(
    pool: &SqlitePool,
    ffprobe_bin: &str,
    artwork: &PublicArtworkFetcher,
    library_id: &str,
    root_path: &Path,
) -> AppResult<ScanReport> {
    let mut scanned_files = 0usize;
    let mut added_items = 0usize;
    let mut updated_items = 0usize;
    let mut subtitles_indexed = 0usize;
    let mut series_seen: HashSet<String> = HashSet::new();
    let mut artwork_fetched = 0usize;

    let walker = WalkDir::new(root_path)
        .follow_links(true)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            let p = e.into_path();
            classify_media(&p).map(|(kind, ext)| (p, kind, ext))
        });

    for (path, kind, container) in walker {
        scanned_files += 1;
        let path_str = path.to_string_lossy().to_string();
        let size_bytes = tokio::fs::metadata(&path)
            .await
            .map(|m| m.len() as i64)
            .unwrap_or(0);
        let mut probe = probe_media(ffprobe_bin, &path).await;
        if probe.video_codec.is_none() || probe.audio_codec.is_none() || probe.height.is_none() {
            let nfo_path = path.with_extension("nfo");
            let nfo_xml = tokio::fs::read_to_string(&nfo_path).await.ok();
            let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let inferred = crate::media::probe::infer_media_specs(
                file_name,
                &container,
                nfo_xml.as_deref(),
                size_bytes,
                probe.width,
                probe.height,
                probe.duration_secs,
            );
            if probe.video_codec.is_none() {
                probe.video_codec = inferred.video_codec;
            }
            if probe.audio_codec.is_none() {
                probe.audio_codec = inferred.audio_codec;
            }
            if probe.width.is_none() {
                probe.width = inferred.width;
            }
            if probe.height.is_none() {
                probe.height = inferred.height;
            }
            if probe.duration_secs.is_none() {
                probe.duration_secs = inferred.duration_secs;
            }
            if probe.bitrate.is_none() {
                probe.bitrate = inferred.bitrate;
            }
        }
        let now = Utc::now().to_rfc3339();

        // Detect TV Series / Season / Episode metadata from filename & directory hierarchy
        let parsed_ep = if kind == MediaKind::Video {
            episode::parse_episode_info(&path, root_path)
        } else {
            None
        };

        let (series_id, series_name, season_number, episode_number, episode_title, title) =
            if let Some(ep) = parsed_ep {
                let (sid, is_new_series) =
                    upsert_series(pool, library_id, &ep.series_name, &now).await?;
                if is_new_series || !series_seen.contains(&sid) {
                    // Fetch series poster & overview once per series during scan
                    let has_existing_poster = sqlx::query_as::<_, (Option<String>,)>(
                        "SELECT poster_path FROM series WHERE id = ?",
                    )
                    .bind(&sid)
                    .fetch_optional(pool)
                    .await?
                    .and_then(|(p,)| p)
                    .is_some();

                    if !has_existing_poster {
                        if let Some(art) = artwork
                            .fetch_for_series(&sid, &ep.series_name, Some(&path))
                            .await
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
                let plain = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Untitled")
                    .replace(['.', '_'], " ");
                (None, None, None, None, None, plain)
            };

        let existing = sqlx::query_as::<_, (String, Option<String>)>(
            "SELECT id, poster_path FROM media_items WHERE file_path = ?",
        )
        .bind(&path_str)
        .fetch_optional(pool)
        .await?;

        let (item_id, had_poster) = if let Some((id, poster_path)) = existing {
            updated_items += 1;
            sqlx::query(
                r#"
                UPDATE media_items
                SET title = ?, kind = ?, container = ?, size_bytes = ?,
                    duration_secs = ?, width = ?, height = ?,
                    video_codec = ?, audio_codec = ?, bitrate = ?, updated_at = ?,
                    series_id = ?, series_name = ?, season_number = ?, episode_number = ?, episode_title = ?
                WHERE id = ?
                "#,
            )
            .bind(&title)
            .bind(kind.as_str())
            .bind(&container)
            .bind(size_bytes)
            .bind(probe.duration_secs)
            .bind(probe.width)
            .bind(probe.height)
            .bind(&probe.video_codec)
            .bind(&probe.audio_codec)
            .bind(probe.bitrate)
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
                ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                "#,
            )
            .bind(&id)
            .bind(library_id)
            .bind(&title)
            .bind(&path_str)
            .bind(kind.as_str())
            .bind(&container)
            .bind(size_bytes)
            .bind(probe.duration_secs)
            .bind(probe.width)
            .bind(probe.height)
            .bind(&probe.video_codec)
            .bind(&probe.audio_codec)
            .bind(probe.bitrate)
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

        // Extract thumbnail from sidecar, public source (TVMaze / iTunes / TMDB), or FFmpeg frame.
        if !had_poster {
            if let Some(art) = artwork
                .fetch_for_item(
                    &item_id,
                    &title,
                    &path,
                    probe.duration_secs,
                    series_name.as_deref(),
                    season_number,
                    episode_number,
                )
                .await
            {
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
            }
        }

        // Re-index local sidecar subtitles cleanly while preserving user-uploaded subtitles.
        sqlx::query(
            "DELETE FROM subtitles WHERE item_id = ? AND (file_path IS NULL OR file_path NOT LIKE '%uploaded_subtitles%')",
        )
        .bind(&item_id)
        .execute(pool)
        .await?;

        for (sub_path, lang, sub_title) in find_sidecar_subtitles(&path) {
            let sub_id = uuid::Uuid::new_v4().to_string();
            let fmt = sub_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("srt")
                .to_lowercase();
            sqlx::query(
                r#"
                INSERT INTO subtitles (id, item_id, language, title, format, file_path, stream_index, is_external)
                VALUES (?, ?, ?, ?, ?, ?, NULL, 1)
                "#,
            )
            .bind(&sub_id)
            .bind(&item_id)
            .bind(&lang)
            .bind(&sub_title)
            .bind(&fmt)
            .bind(sub_path.to_string_lossy().to_string())
            .execute(pool)
            .await?;
            subtitles_indexed += 1;
        }

        for emb in probe.embedded_subtitles {
            let sub_id = uuid::Uuid::new_v4().to_string();
            sqlx::query(
                r#"
                INSERT INTO subtitles (id, item_id, language, title, format, file_path, stream_index, is_external)
                VALUES (?, ?, ?, ?, ?, NULL, ?, 0)
                "#,
            )
            .bind(&sub_id)
            .bind(&item_id)
            .bind(&emb.language)
            .bind(&emb.title)
            .bind(&emb.codec_name)
            .bind(emb.stream_index)
            .execute(pool)
            .await?;
            subtitles_indexed += 1;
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
