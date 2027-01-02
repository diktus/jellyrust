use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
};

use chrono::Utc;
use jellyrust_core::{LibraryKind, MediaKind, ScanReport};
use sqlx::SqlitePool;

use crate::{
    error::AppResult,
    gdrive::{DriveFile, GoogleDriveService, GDRIVE_FOLDER_MIME, GDRIVE_PREFIX},
    media::artwork::PublicArtworkFetcher,
    scanner::episode,
    vault::{crypto::JRV1_HEADER_LEN, VaultEncryptJob, VaultService},
};

const VIDEO_EXTS: &[&str] = &["mp4", "m4v", "mkv", "webm", "mov", "avi", "ts"];
const AUDIO_EXTS: &[&str] = &["mp3", "flac", "m4a", "ogg", "opus", "wav"];
const PLAYLIST_EXTS: &[&str] = &["m3u", "m3u8", "xspf", "pls"];
const SUBTITLE_EXTS: &[&str] = &["srt", "vtt"];
const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp"];
const MAX_DRIVE_POSTER_BYTES: usize = 2 * 1024 * 1024;
const MAX_DRIVE_NFO_BYTES: usize = 128 * 1024;

fn is_ignored_folder(name: &str) -> bool {
    let trimmed = name.trim();
    let lower = trimmed.to_lowercase();
    trimmed.is_empty()
        || trimmed.starts_with('.')
        || lower == "@eadir"
        || lower == "#recycle"
        || lower == "extrafanart"
        || lower == "extrathumbs"
        || lower == "trailers"
        || lower == "theme-music"
}

fn is_ignored_file(name: &str) -> bool {
    let trimmed = name.trim();
    let lower = trimmed.to_lowercase();
    trimmed.is_empty()
        || trimmed.starts_with('.')
        || trimmed.starts_with("._")
        || lower.ends_with(".ds_store")
        || lower.ends_with(".nomedia")
        || lower.ends_with(".vsmeta")
}

fn file_extension_lower(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default()
}

/// Returns the filename stem with any backup/sync timestamp suffix (`-vYYYY-MM-DD-HHMMSS-mmm`) removed.
pub(crate) fn clean_drive_stem(name: &str) -> String {
    let raw_stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name);
    episode::strip_backup_version_suffix(raw_stem)
        .trim()
        .to_string()
}

pub(crate) fn classify_drive_file(
    name: &str,
    mime_type: &str,
    library_kind: LibraryKind,
) -> Option<(MediaKind, String)> {
    if is_ignored_file(name) {
        return None;
    }

    let ext = file_extension_lower(name);
    if PLAYLIST_EXTS.contains(&ext.as_str()) {
        return None;
    }

    let clean_stem_lower = clean_drive_stem(name).to_lowercase();
    // Skip Jellyfin/Emby theme music (`theme.mp3`) and sample/trailer clips
    if clean_stem_lower == "theme" || clean_stem_lower.ends_with("-trailer") || clean_stem_lower == "trailer" {
        return None;
    }

    let allow_audio = matches!(library_kind, LibraryKind::Music | LibraryKind::Mixed);

    if VIDEO_EXTS.contains(&ext.as_str()) {
        Some((MediaKind::Video, ext))
    } else if allow_audio && AUDIO_EXTS.contains(&ext.as_str()) {
        Some((MediaKind::Audio, ext))
    } else if mime_type.starts_with("video/") && !ext.is_empty() {
        Some((MediaKind::Video, ext))
    } else if allow_audio
        && mime_type.starts_with("audio/")
        && !mime_type.contains("mpegurl")
        && !mime_type.contains("x-scpls")
        && AUDIO_EXTS.contains(&ext.as_str())
    {
        Some((MediaKind::Audio, ext))
    } else {
        None
    }
}

fn is_subtitle_file(name: &str) -> Option<String> {
    if is_ignored_file(name) {
        return None;
    }
    let ext = file_extension_lower(name);
    if SUBTITLE_EXTS.contains(&ext.as_str()) {
        Some(ext)
    } else {
        None
    }
}

fn is_image_file(name: &str) -> bool {
    !is_ignored_file(name) && IMAGE_EXTS.contains(&file_extension_lower(name).as_str())
}

fn is_nfo_file(name: &str) -> bool {
    !is_ignored_file(name) && file_extension_lower(name) == "nfo"
}

/// Extracts simple XML tag text (e.g. `<plot>...</plot>` or `<title>...</title>`) from a Kodi/TMM `.nfo` file.
pub(crate) fn extract_nfo_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    let raw = xml[start..end].trim();
    if raw.is_empty() {
        return None;
    }
    let decoded = raw
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">");
    let cleaned = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Finds the best matching sidecar poster/thumbnail image inside the same Google Drive folder.
pub(crate) fn match_sidecar_image(
    media_clean_stem: &str,
    images: &[(String, String)], // (drive_file_id, clean_stem_lower)
    is_episode: bool,
) -> Option<String> {
    let target = media_clean_stem.to_lowercase();

    // 1. Exact stem + `-thumb` (episodes) or `-poster` (movies)
    let exact_suffixes: &[&str] = if is_episode {
        &["-thumb", "-poster", ""]
    } else {
        &["-poster", "-thumb", "", "-fanart"]
    };
    for suffix in exact_suffixes {
        let want = format!("{target}{suffix}");
        if let Some((id, _)) = images.iter().find(|(_, s)| s == &want) {
            return Some(id.clone());
        }
    }

    // 2. Folder-level poster for movies (e.g. `poster.jpg`, `folder.jpg`, `*-poster.jpg`, `fanart.jpg`)
    if !is_episode {
        for generic in ["poster", "folder", "cover", "movie"] {
            if let Some((id, _)) = images.iter().find(|(_, s)| s == generic) {
                return Some(id.clone());
            }
        }
        if let Some((id, _)) = images.iter().find(|(_, s)| s.ends_with("-poster")) {
            return Some(id.clone());
        }
        if let Some((id, _)) = images.iter().find(|(_, s)| s == "fanart" || s.ends_with("-fanart"))
        {
            return Some(id.clone());
        }
    }

    None
}

/// Finds the best series-level poster image inside a TV show folder (`poster.jpg`, `folder.jpg`, `season01-poster.jpg`, `fanart.jpg`).
fn match_series_folder_image(images: &[(String, String)]) -> Option<String> {
    for generic in ["poster", "folder", "show", "cover"] {
        if let Some((id, _)) = images.iter().find(|(_, s)| s == generic) {
            return Some(id.clone());
        }
    }
    if let Some((id, _)) = images
        .iter()
        .find(|(_, s)| s.starts_with("season") && s.ends_with("-poster"))
    {
        return Some(id.clone());
    }
    if let Some((id, _)) = images.iter().find(|(_, s)| s == "fanart" || s.ends_with("-fanart")) {
        return Some(id.clone());
    }
    None
}

/// Matches sidecar `.srt`/`.vtt` subtitles in the same Drive folder to a video's clean stem.
#[cfg(test)]
pub(crate) fn match_sidecar_subtitles(
    media_clean_stem: &str,
    subtitles: &[(String, String, String)], // (drive_file_id, clean_stem, ext)
) -> Vec<(String, String, String, String)> {
    match_sidecar_subtitles_smart(media_clean_stem, subtitles, false, None)
}

/// Smart sidecar subtitle matcher supporting:
/// 1) Exact stem or prefix match (`Movie.1080p.id.srt` -> `Movie.1080p.mkv`)
/// 2) Normalized movie title match (`Agak Laen (2024) Indo.srt` -> `Agak.Laen.2024.WEB-DL.mkv`)
/// 3) Same `SxxExx` episode number match inside a TV season folder
/// 4) Single-movie dedicated folder fallback (any `.srt`/`.vtt` in a 1-movie folder or its `Subs/` subfolder)
pub(crate) fn match_sidecar_subtitles_smart(
    media_clean_stem: &str,
    subtitles: &[(String, String, String)], // (drive_file_id, clean_stem, ext)
    is_sole_movie_in_folder: bool,
    parsed_ep: Option<&episode::ParsedEpisode>,
) -> Vec<(String, String, String, String)> {
    let target_lower = media_clean_stem.to_lowercase();
    let target_movie_key = if parsed_ep.is_none() {
        episode::movie_dedup_key(media_clean_stem)
    } else {
        String::new()
    };
    let mut matched = Vec::new();
    let mut seen = HashSet::new();

    for (sub_id, sub_clean_stem, sub_ext) in subtitles {
        let sub_lower = sub_clean_stem.to_lowercase();
        let tail: Option<&str> = if sub_lower == target_lower {
            Some("")
        } else if let Some(rest) = sub_lower.strip_prefix(&target_lower) {
            if rest.starts_with('.')
                || rest.starts_with('-')
                || rest.starts_with('_')
                || rest.starts_with(' ')
            {
                Some(rest)
            } else {
                None
            }
        } else if let Some(ep) = parsed_ep {
            // Match subtitle in same season folder if it carries the exact same SxxExx code.
            let fake_path = PathBuf::from(format!("{sub_clean_stem}.{sub_ext}"));
            let sub_ep = episode::parse_episode_info(&fake_path, Path::new(""));
            if let Some(se) = sub_ep {
                if se.season_number == ep.season_number && se.episode_number == ep.episode_number {
                    Some(sub_lower.as_str())
                } else {
                    None
                }
            } else {
                None
            }
        } else if is_sole_movie_in_folder {
            // Dedicated folder containing a single movie: accept any .srt/.vtt in that folder / Subs/.
            Some(sub_lower.as_str())
        } else if !target_movie_key.is_empty()
            && episode::movie_dedup_key(sub_clean_stem) == target_movie_key
        {
            // Different release tag / punctuation, same canonical movie title + year.
            Some(sub_lower.as_str())
        } else {
            None
        };

        let Some(rest) = tail else {
            continue;
        };

        if !seen.insert(sub_id.clone()) {
            continue;
        }

        // Detect language token from remainder or full subtitle stem.
        let lang = detect_subtitle_lang(rest)
            .or_else(|| detect_subtitle_lang(&sub_lower))
            .unwrap_or_else(|| "und".to_string());

        let label = if lang == "und" {
            let short = sub_clean_stem.trim();
            if short.is_empty() || short.len() > 36 {
                format!("Drive ({sub_ext})")
            } else {
                format!("Drive · {short} ({sub_ext})")
            }
        } else {
            format!("Drive {} ({sub_ext})", lang.to_uppercase())
        };

        matched.push((sub_id.clone(), lang, label, sub_ext.clone()));
    }

    matched
}

fn detect_subtitle_lang(text: &str) -> Option<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .find_map(|tok| match tok.to_lowercase().as_str() {
            "id" | "ind" | "indo" | "indonesian" | "bahasa" => Some("id".to_string()),
            "en" | "eng" | "english" => Some("en".to_string()),
            "ms" | "may" | "malay" | "melayu" => Some("ms".to_string()),
            "jp" | "jpn" | "japanese" => Some("jp".to_string()),
            "ko" | "kor" | "korean" => Some("ko".to_string()),
            "zh" | "chi" | "chinese" => Some("zh".to_string()),
            "fr" | "fre" | "french" => Some("fr".to_string()),
            "de" | "ger" | "german" => Some("de".to_string()),
            "es" | "spa" | "spanish" => Some("es".to_string()),
            "it" | "ita" | "italian" => Some("it".to_string()),
            "no" | "nor" => Some("no".to_string()),
            _ => None,
        })
}

#[derive(Debug, Clone)]
struct FolderMeta {
    poster_file_id: Option<String>,
    tvshow_nfo_id: Option<String>,
}

#[derive(Debug, Clone)]
struct MediaCandidate {
    file: DriveFile,
    parent_folder_id: String,
    original_name: String,
    is_encrypted: bool,
    kind: MediaKind,
    container: String,
    virtual_path: PathBuf,
    depth: usize,
    size_bytes: i64,
    parsed_ep: Option<episode::ParsedEpisode>,
    clean_title: String,
    dedup_key: String,
    sidecar_poster_id: Option<String>,
    sidecar_nfo_id: Option<String>,
    series_folder_poster_id: Option<String>,
    series_folder_nfo_id: Option<String>,
    subtitles: Vec<(String, String, String, String)>,
}

impl MediaCandidate {
    /// Priority score when deduplicating two Drive files representing the same Movie or Episode.
    /// Strongly prefers organized folders with sidecar poster/NFO/subtitles over loose root files.
    fn quality_score(&self) -> (u32, i64) {
        let mut score = 0u32;
        if self.is_encrypted {
            score += 5;
        }
        if self.sidecar_poster_id.is_some() {
            score += 100;
        }
        if self.sidecar_nfo_id.is_some() {
            score += 40;
        }
        if !self.subtitles.is_empty() {
            score += 20;
        }
        if self.depth > 0 {
            score += 15;
        }
        if self.file.video_media_metadata.is_some() {
            score += 5;
        }
        (score, self.size_bytes)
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

async fn resolve_vault_display_name(vault: &VaultService, raw_name: &str) -> (String, bool) {
    if let Some(dec) = vault.try_decrypt_name(raw_name).await {
        return (dec, true);
    }
    if let Some(stripped) = raw_name.strip_suffix(".jrv1") {
        return (stripped.to_string(), true);
    }
    (raw_name.to_string(), false)
}

/// Recursively scans a Google Drive folder using Drive API v3 (`files.list`).
/// - Transparently decrypts JellyRust Vault (`jrv1_...` / `.jrv1`) file & folder names in memory.
/// - Auto-enqueues newly discovered plaintext media files when Vault Auto-Encrypt is active on the library.
/// - Skips hidden/deleted folders (`.deletedByTMM`, etc.), playlists (`.m3u`), and `theme.mp3`.
/// - Strips backup timestamps (`-vYYYY-MM-DD-...`) for clean titles, deduplication, and subtitle matching.
/// - Deduplicates identical Movies/Episodes (preferring organized folder copies with Drive poster/NFO/SRT).
/// - Downloads & caches sidecar Drive posters (`*-poster*.jpg`, `poster*.jpg`, `*-thumb*.jpg`) & `.nfo` plots.
/// - Prunes stale/duplicate records from previous scans in the same library.
pub async fn scan_gdrive_library(
    pool: &SqlitePool,
    gdrive: &GoogleDriveService,
    vault: &VaultService,
    artwork: &PublicArtworkFetcher,
    library_id: &str,
    library_kind: LibraryKind,
    root_folder_id: &str,
) -> AppResult<ScanReport> {
    let mut scanned_files = 0usize;
    let mut added_items = 0usize;
    let mut updated_items = 0usize;
    let mut subtitles_indexed = 0usize;
    let mut series_seen: HashSet<String> = HashSet::new();
    let mut artwork_fetched = 0usize;
    let auto_encrypt_lib = vault.is_auto_encrypt_enabled_for_library(library_id).await;

    let virtual_root = PathBuf::from("/gdrive");
    let mut queue: VecDeque<(String, PathBuf, usize)> = VecDeque::new();
    let mut visited_folders: HashSet<String> = HashSet::new();
    let mut folder_metas: HashMap<PathBuf, FolderMeta> = HashMap::new();
    let mut candidates: Vec<MediaCandidate> = Vec::new();

    queue.push_back((root_folder_id.to_string(), virtual_root.clone(), 0));

    // Phase 1: Traverse Google Drive folder tree and collect normalized candidates.
    while let Some((folder_id, rel_dir, depth)) = queue.pop_front() {
        if !visited_folders.insert(folder_id.clone()) {
            continue;
        }

        let children = gdrive.list_children(&folder_id).await?;

        let mut media_files: Vec<(DriveFile, String, bool, MediaKind, String)> = Vec::new();
        let mut subtitle_files: Vec<(String, String, String)> = Vec::new();
        let mut image_files: Vec<(String, String)> = Vec::new();
        let mut nfo_files: Vec<(String, String)> = Vec::new();
        let mut sub_folder_ids: Vec<String> = Vec::new();

        for file in children {
            let (display_name, name_is_encrypted) =
                resolve_vault_display_name(vault, &file.name).await;

            if file.mime_type == GDRIVE_FOLDER_MIME {
                let lower_name = display_name.trim().to_lowercase();
                if lower_name == "subs" || lower_name == "subtitles" || lower_name == "subtitle" {
                    sub_folder_ids.push(file.id.clone());
                } else if !is_ignored_folder(&display_name) {
                    let next_dir = rel_dir.join(&display_name);
                    queue.push_back((file.id, next_dir, depth + 1));
                }
            } else if let Some(sub_ext) = is_subtitle_file(&display_name) {
                let clean = clean_drive_stem(&display_name);
                subtitle_files.push((file.id, clean, sub_ext));
            } else if is_image_file(&display_name) {
                let clean = clean_drive_stem(&display_name).to_lowercase();
                image_files.push((file.id, clean));
            } else if is_nfo_file(&display_name) {
                let clean = clean_drive_stem(&display_name).to_lowercase();
                nfo_files.push((file.id, clean));
            } else if let Some((kind, container)) =
                classify_drive_file(&display_name, &file.mime_type, library_kind)
            {
                media_files.push((file, display_name, name_is_encrypted, kind, container));
            }
        }

        // Also pull sidecar `.srt`/`.vtt` files from child `Subs/` or `Subtitles/` folders.
        if !media_files.is_empty() && !sub_folder_ids.is_empty() {
            for sf_id in sub_folder_ids {
                if let Ok(sub_children) = gdrive.list_children(&sf_id).await {
                    for sf in sub_children {
                        let (sf_name, _) = resolve_vault_display_name(vault, &sf.name).await;
                        if let Some(sub_ext) = is_subtitle_file(&sf_name) {
                            let clean = clean_drive_stem(&sf_name);
                            subtitle_files.push((sf.id, clean, sub_ext));
                        }
                    }
                }
            }
        }

        // Remember folder-level series poster / tvshow.nfo so child `Season N/` folders inherit them.
        let folder_poster = match_series_folder_image(&image_files);
        let tvshow_nfo = nfo_files
            .iter()
            .find(|(_, s)| s == "tvshow")
            .map(|(id, _)| id.clone());
        if folder_poster.is_some() || tvshow_nfo.is_some() {
            folder_metas.insert(
                rel_dir.clone(),
                FolderMeta {
                    poster_file_id: folder_poster,
                    tvshow_nfo_id: tvshow_nfo,
                },
            );
        }

        let parent_meta = rel_dir.parent().and_then(|p| folder_metas.get(p));
        let cur_meta = folder_metas.get(&rel_dir);
        let video_count_in_folder = media_files
            .iter()
            .filter(|(_, _, _, k, _)| *k == MediaKind::Video)
            .count();

        for (file, display_name, is_encrypted, kind, container) in media_files {
            scanned_files += 1;
            let clean_stem = clean_drive_stem(&display_name);
            let virtual_path = rel_dir.join(format!("{clean_stem}.{container}"));
            let raw_size = file
                .size
                .as_deref()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            let size_bytes = if is_encrypted {
                raw_size.saturating_sub(JRV1_HEADER_LEN as i64)
            } else {
                raw_size
            };

            let parsed_ep = if kind == MediaKind::Video && library_kind != LibraryKind::Movies {
                episode::parse_episode_info(&virtual_path, &virtual_root)
            } else {
                None
            };

            let is_ep = parsed_ep.is_some();
            let is_sole_movie_in_folder = !is_ep && depth > 0 && video_count_in_folder == 1;
            let sidecar_poster_id = match_sidecar_image(&clean_stem, &image_files, is_ep);
            let clean_stem_lower = clean_stem.to_lowercase();
            let sidecar_nfo_id = nfo_files
                .iter()
                .find(|(_, s)| s == &clean_stem_lower || (!is_ep && s == "movie"))
                .or_else(|| {
                    // Single-movie folder often has exactly one .nfo file next to the video.
                    if !is_ep && depth > 0 && nfo_files.len() == 1 {
                        nfo_files.first()
                    } else {
                        None
                    }
                })
                .map(|(id, _)| id.clone());

            let matched_subs = match_sidecar_subtitles_smart(
                &clean_stem,
                &subtitle_files,
                is_sole_movie_in_folder,
                parsed_ep.as_ref(),
            );

            let (clean_title, dedup_key) = if let Some(ep) = &parsed_ep {
                let display = match &ep.episode_title {
                    Some(t) => format!(
                        "{} — S{:02}E{:02} · {}",
                        ep.series_name, ep.season_number, ep.episode_number, t
                    ),
                    None => format!(
                        "{} — S{:02}E{:02}",
                        ep.series_name, ep.season_number, ep.episode_number
                    ),
                };
                let norm_series: String = ep
                    .series_name
                    .chars()
                    .filter(|c| c.is_alphanumeric())
                    .flat_map(|c| c.to_lowercase())
                    .collect();
                let key = format!(
                    "ep::{}::s{:02}e{:02}",
                    norm_series, ep.season_number, ep.episode_number
                );
                (display, key)
            } else {
                // For movies inside a dedicated folder (e.g. `F1 (2025)/...`), clean filename/folder title.
                let title_source = if depth > 0 {
                    rel_dir
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&clean_stem)
                } else {
                    &clean_stem
                };
                let display = episode::format_movie_display_title(title_source);
                let key = format!("mov::{}", episode::movie_dedup_key(title_source));
                (display, key)
            };

            let series_folder_poster_id = parent_meta
                .and_then(|m| m.poster_file_id.clone())
                .or_else(|| cur_meta.and_then(|m| m.poster_file_id.clone()));
            let series_folder_nfo_id = parent_meta
                .and_then(|m| m.tvshow_nfo_id.clone())
                .or_else(|| cur_meta.and_then(|m| m.tvshow_nfo_id.clone()));

            candidates.push(MediaCandidate {
                file,
                parent_folder_id: folder_id.clone(),
                original_name: display_name,
                is_encrypted,
                kind,
                container,
                virtual_path,
                depth,
                size_bytes,
                parsed_ep,
                clean_title,
                dedup_key,
                sidecar_poster_id,
                sidecar_nfo_id,
                series_folder_poster_id,
                series_folder_nfo_id,
                subtitles: matched_subs,
            });
        }
    }

    // Phase 2: Deduplicate candidates by canonical Movie/Episode key, keeping the best copy
    // (organized folder with poster/NFO/subtitles beats loose root duplicate without artwork).
    let mut best_by_key: HashMap<String, MediaCandidate> = HashMap::new();
    for mut cand in candidates {
        match best_by_key.get_mut(&cand.dedup_key) {
            None => {
                best_by_key.insert(cand.dedup_key.clone(), cand);
            }
            Some(existing) => {
                if cand.quality_score() > existing.quality_score() {
                    if cand.sidecar_poster_id.is_none() {
                        cand.sidecar_poster_id = existing.sidecar_poster_id.clone();
                    }
                    if cand.sidecar_nfo_id.is_none() {
                        cand.sidecar_nfo_id = existing.sidecar_nfo_id.clone();
                    }
                    if cand.subtitles.is_empty() && !existing.subtitles.is_empty() {
                        cand.subtitles = existing.subtitles.clone();
                    }
                    *existing = cand;
                } else {
                    if existing.sidecar_poster_id.is_none() {
                        existing.sidecar_poster_id = cand.sidecar_poster_id;
                    }
                    if existing.sidecar_nfo_id.is_none() {
                        existing.sidecar_nfo_id = cand.sidecar_nfo_id;
                    }
                    if existing.subtitles.is_empty() && !cand.subtitles.is_empty() {
                        existing.subtitles = cand.subtitles;
                    }
                }
            }
        }
    }

    let mut active_uris: HashSet<String> = HashSet::new();

    // Phase 3: Persist winning deduplicated items, Drive posters/NFOs, and subtitles.
    for cand in best_by_key.into_values() {
        let file_uri = format!("{GDRIVE_PREFIX}{}", cand.file.id);
        active_uris.insert(file_uri.clone());

        let width = cand
            .file
            .video_media_metadata
            .as_ref()
            .and_then(|m| m.width);
        let height = cand
            .file
            .video_media_metadata
            .as_ref()
            .and_then(|m| m.height);
        let duration_secs = cand
            .file
            .video_media_metadata
            .as_ref()
            .and_then(|m| m.duration_millis.as_deref())
            .and_then(|ms| ms.parse::<f64>().ok())
            .map(|ms| ms / 1000.0);

        let now = Utc::now().to_rfc3339();

        let (series_id, series_name, season_number, episode_number, episode_title) =
            if let Some(ep) = &cand.parsed_ep {
                let (sid, is_new_series) =
                    upsert_series(pool, library_id, &ep.series_name, &now).await?;
                if is_new_series || !series_seen.contains(&sid) {
                    let existing_series_poster = sqlx::query_as::<_, (Option<String>,)>(
                        "SELECT poster_path FROM series WHERE id = ?",
                    )
                    .bind(&sid)
                    .fetch_optional(pool)
                    .await?
                    .and_then(|(p,)| p);
                    let has_existing_poster = existing_series_poster
                        .as_deref()
                        .map(|p| {
                            Path::new(p).is_file()
                                && (p.contains("_metadata")
                                    || cand.series_folder_poster_id.is_none()
                                    || p.contains("_drive_poster"))
                        })
                        .unwrap_or(false);

                    // Extract overview from Drive `tvshow.nfo` (supports encrypted NFO) if present.
                    let nfo_overview = if let Some(nfo_id) = &cand.series_folder_nfo_id {
                        match gdrive.download_bytes(nfo_id, MAX_DRIVE_NFO_BYTES).await {
                            Ok((raw, _)) => {
                                let plain = vault.decrypt_bytes_if_encrypted(raw).await;
                                let xml = String::from_utf8_lossy(&plain);
                                extract_nfo_tag(&xml, "plot")
                                    .or_else(|| extract_nfo_tag(&xml, "outline"))
                            }
                            Err(_) => None,
                        }
                    } else {
                        None
                    };

                    if !has_existing_poster {
                        let mut saved_local: Option<String> = None;
                        let mut remote_url: Option<String> = None;
                        let mut fetched_overview: Option<String> = nfo_overview.clone();

                        // 1. Prefer high-res `poster*.jpg` directly from the Drive TV Show folder (supports encrypted posters).
                        if let Some(poster_id) = &cand.series_folder_poster_id {
                            if let Ok((raw_bytes, ct)) =
                                gdrive.download_bytes(poster_id, MAX_DRIVE_POSTER_BYTES).await
                            {
                                let bytes = vault.decrypt_bytes_if_encrypted(raw_bytes).await;
                                if let Some(cached) = artwork
                                    .save_bytes_to_cache(
                                        &format!("series_{sid}_drive_poster"),
                                        &bytes,
                                        &ct,
                                    )
                                    .await
                                {
                                    saved_local = Some(cached.to_string_lossy().to_string());
                                    artwork_fetched += 1;
                                }
                            }
                        }

                        // 2. Fallback to public source (TVMaze/iTunes/TMDB) if Drive had no series poster.
                        if saved_local.is_none() {
                            if let Some(art) =
                                artwork.fetch_for_series(&sid, &ep.series_name, None).await
                            {
                                saved_local = art
                                    .local_path
                                    .as_ref()
                                    .map(|p| p.to_string_lossy().to_string());
                                remote_url = art.remote_url;
                                if fetched_overview.is_none() {
                                    fetched_overview = art.overview;
                                }
                                artwork_fetched += 1;
                            }
                        }

                        if saved_local.is_some()
                            || remote_url.is_some()
                            || fetched_overview.is_some()
                        {
                            sqlx::query(
                                r#"
                                UPDATE series
                                SET poster_path = COALESCE(?, poster_path),
                                    remote_poster_url = COALESCE(?, remote_poster_url),
                                    overview = COALESCE(?, overview)
                                WHERE id = ?
                                "#,
                            )
                            .bind(&saved_local)
                            .bind(&remote_url)
                            .bind(&fetched_overview)
                            .bind(&sid)
                            .execute(pool)
                            .await?;
                        }
                    } else if let Some(ov) = nfo_overview {
                        sqlx::query(
                            "UPDATE series SET overview = COALESCE(overview, ?) WHERE id = ?",
                        )
                        .bind(&ov)
                        .bind(&sid)
                        .execute(pool)
                        .await?;
                    }
                    series_seen.insert(sid.clone());
                }

                (
                    Some(sid),
                    Some(ep.series_name.clone()),
                    Some(ep.season_number),
                    Some(ep.episode_number),
                    ep.episode_title.clone(),
                )
            } else {
                (None, None, None, None, None)
            };

        // Download sidecar `.nfo` once (supports vault-encrypted `.nfo`) for `<streamdetails>` codecs and `<plot>`.
        let sidecar_nfo_xml = if let Some(nfo_id) = &cand.sidecar_nfo_id {
            match gdrive.download_bytes(nfo_id, MAX_DRIVE_NFO_BYTES).await {
                Ok((raw, _)) => {
                    let plain = vault.decrypt_bytes_if_encrypted(raw).await;
                    Some(String::from_utf8_lossy(&plain).to_string())
                }
                Err(_) => None,
            }
        } else {
            None
        };

        let inferred = crate::media::probe::infer_media_specs(
            &cand.original_name,
            &cand.container,
            sidecar_nfo_xml.as_deref(),
            cand.size_bytes,
            width,
            height,
            duration_secs,
        );
        let width = width.or(inferred.width);
        let height = height.or(inferred.height);
        let duration_secs = duration_secs.or(inferred.duration_secs);
        let video_codec = inferred.video_codec;
        let audio_codec = inferred.audio_codec;
        let bitrate = inferred.bitrate;

        let existing = sqlx::query_as::<_, (String, Option<String>, Option<String>)>(
            "SELECT id, poster_path, overview FROM media_items WHERE file_path = ?",
        )
        .bind(&file_uri)
        .fetch_optional(pool)
        .await?;

        let (item_id, had_poster, had_overview) =
            if let Some((id, poster_path, overview)) = existing {
                updated_items += 1;
                let is_user_identified = poster_path
                    .as_deref()
                    .map(|p| p.contains("_metadata") && Path::new(p).is_file())
                    .unwrap_or(false);
                sqlx::query(
                    r#"
                    UPDATE media_items
                    SET library_id = ?,
                        title = CASE WHEN ? THEN title ELSE ? END,
                        kind = ?, container = ?, size_bytes = ?,
                        duration_secs = COALESCE(?, duration_secs),
                        width = COALESCE(?, width),
                        height = COALESCE(?, height),
                        video_codec = COALESCE(?, video_codec),
                        audio_codec = COALESCE(?, audio_codec),
                        bitrate = COALESCE(?, bitrate),
                        updated_at = ?,
                        series_id = ?, series_name = ?, season_number = ?, episode_number = ?, episode_title = ?,
                        is_encrypted = ?, original_filename = ?
                    WHERE id = ?
                    "#,
                )
                .bind(library_id)
                .bind(is_user_identified)
                .bind(&cand.clean_title)
                .bind(cand.kind.as_str())
                .bind(&cand.container)
                .bind(cand.size_bytes)
                .bind(duration_secs)
                .bind(width)
                .bind(height)
                .bind(&video_codec)
                .bind(&audio_codec)
                .bind(bitrate)
                .bind(&now)
                .bind(&series_id)
                .bind(&series_name)
                .bind(season_number)
                .bind(episode_number)
                .bind(&episode_title)
                .bind(if cand.is_encrypted { 1i64 } else { 0i64 })
                .bind(&cand.original_name)
                .bind(&id)
                .execute(pool)
                .await?;
                let poster_ok = poster_path
                    .as_deref()
                    .map(|p| {
                        Path::new(p).is_file()
                            && (p.contains("_metadata")
                                || cand.sidecar_poster_id.is_none()
                                || p.contains("_drive_poster"))
                    })
                    .unwrap_or(false);
                (id, poster_ok, overview.is_some())
            } else {
                added_items += 1;
                let id = uuid::Uuid::new_v4().to_string();
                sqlx::query(
                    r#"
                    INSERT INTO media_items (
                        id, library_id, title, file_path, kind, container, size_bytes,
                        duration_secs, width, height, video_codec, audio_codec, bitrate, updated_at,
                        series_id, series_name, season_number, episode_number, episode_title,
                        is_encrypted, original_filename
                    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                    "#,
                )
                .bind(&id)
                .bind(library_id)
                .bind(&cand.clean_title)
                .bind(&file_uri)
                .bind(cand.kind.as_str())
                .bind(&cand.container)
                .bind(cand.size_bytes)
                .bind(duration_secs)
                .bind(width)
                .bind(height)
                .bind(&video_codec)
                .bind(&audio_codec)
                .bind(bitrate)
                .bind(&now)
                .bind(&series_id)
                .bind(&series_name)
                .bind(season_number)
                .bind(episode_number)
                .bind(&episode_title)
                .bind(if cand.is_encrypted { 1i64 } else { 0i64 })
                .bind(&cand.original_name)
                .execute(pool)
                .await?;
                (id, false, false)
            };

        // Auto-Encrypt newly moved/added plaintext files in background when enabled on this library.
        if auto_encrypt_lib && !cand.is_encrypted && cand.size_bytes > 0 {
            let job = VaultEncryptJob {
                item_id: item_id.clone(),
                library_id: library_id.to_string(),
                drive_file_id: cand.file.id.clone(),
                parent_folder_id: cand.parent_folder_id.clone(),
                original_name: cand.original_name.clone(),
                size_bytes: cand.size_bytes as u64,
                title: cand.clean_title.clone(),
            };
            vault.enqueue_job(job).await;
        }

        // Parse sidecar `.nfo` plot/overview if item doesn't have one yet.
        let nfo_overview = if !had_overview {
            sidecar_nfo_xml.as_deref().and_then(|xml| {
                extract_nfo_tag(xml, "plot").or_else(|| extract_nfo_tag(xml, "outline"))
            })
        } else {
            None
        };

        // Artwork priority:
        // 1) Sidecar poster/thumb right inside Google Drive (`*-poster*.jpg`, `*-thumb*.jpg`, `poster*.jpg`)
        // 2) Public metadata source (TVMaze / iTunes / optional TMDB) using the cleaned title
        // 3) Google Drive auto-generated `thumbnailLink`
        if !had_poster {
            let mut local_poster: Option<String> = None;
            let mut remote_url: Option<String> = None;
            let mut overview_to_save: Option<String> = nfo_overview.clone();

            if let Some(poster_id) = &cand.sidecar_poster_id {
                if let Ok((raw_bytes, ct)) = gdrive
                    .download_bytes(poster_id, MAX_DRIVE_POSTER_BYTES)
                    .await
                {
                    let bytes = vault.decrypt_bytes_if_encrypted(raw_bytes).await;
                    if let Some(cached) = artwork
                        .save_bytes_to_cache(&format!("item_{item_id}_drive_poster"), &bytes, &ct)
                        .await
                    {
                        local_poster = Some(cached.to_string_lossy().to_string());
                        artwork_fetched += 1;
                    }
                }
            }

            if local_poster.is_none() {
                if let Some(art) = artwork
                    .fetch_for_item(
                        &item_id,
                        &cand.clean_title,
                        &cand.virtual_path,
                        duration_secs,
                        series_name.as_deref(),
                        season_number,
                        episode_number,
                    )
                    .await
                {
                    local_poster = art
                        .local_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().to_string());
                    remote_url = art.remote_url;
                    if overview_to_save.is_none() {
                        overview_to_save = art.overview;
                    }
                    artwork_fetched += 1;
                } else if let Some(thumb_url) = &cand.file.thumbnail_link {
                    local_poster = artwork
                        .download_to_cache(&format!("item_{item_id}"), thumb_url)
                        .await
                        .map(|p| p.to_string_lossy().to_string());
                    remote_url = Some(thumb_url.clone());
                    artwork_fetched += 1;
                }
            }

            if local_poster.is_some() || remote_url.is_some() || overview_to_save.is_some() {
                sqlx::query(
                    r#"
                    UPDATE media_items
                    SET poster_path = COALESCE(?, poster_path),
                        remote_poster_url = COALESCE(?, remote_poster_url),
                        overview = COALESCE(?, overview)
                    WHERE id = ?
                    "#,
                )
                .bind(&local_poster)
                .bind(&remote_url)
                .bind(&overview_to_save)
                .bind(&item_id)
                .execute(pool)
                .await?;
            }
        } else if let Some(ov) = nfo_overview {
            sqlx::query("UPDATE media_items SET overview = COALESCE(overview, ?) WHERE id = ?")
                .bind(&ov)
                .bind(&item_id)
                .execute(pool)
                .await?;
        }

        // Re-index matched sidecar subtitles from Google Drive while preserving user-uploaded subtitles.
        sqlx::query("DELETE FROM subtitles WHERE item_id = ? AND file_path LIKE 'gdrive://%'")
            .bind(&item_id)
            .execute(pool)
            .await?;

        for (sub_drive_id, lang, sub_title, sub_fmt) in &cand.subtitles {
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

    // Phase 4: Prune stale/duplicate/ignored records from earlier scans in this library.
    let existing_rows = sqlx::query_as::<_, (String, String)>(
        "SELECT id, file_path FROM media_items WHERE library_id = ?",
    )
    .bind(library_id)
    .fetch_all(pool)
    .await?;

    for (old_id, old_path) in existing_rows {
        if !active_uris.contains(&old_path) {
            sqlx::query("DELETE FROM subtitles WHERE item_id = ?")
                .bind(&old_id)
                .execute(pool)
                .await?;
            sqlx::query("DELETE FROM playback_progress WHERE item_id = ?")
                .bind(&old_id)
                .execute(pool)
                .await?;
            sqlx::query("DELETE FROM media_items WHERE id = ?")
                .bind(&old_id)
                .execute(pool)
                .await?;
        }
    }

    // Remove empty series shells left behind after pruning.
    sqlx::query(
        "DELETE FROM series WHERE library_id = ? AND id NOT IN (SELECT DISTINCT series_id FROM media_items WHERE series_id IS NOT NULL)",
    )
    .bind(library_id)
    .execute(pool)
    .await?;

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

#[cfg(test)]
mod tests {
    use jellyrust_core::LibraryKind;

    use super::{
        classify_drive_file, clean_drive_stem, extract_nfo_tag, is_ignored_folder,
        match_sidecar_image, match_sidecar_subtitles,
    };
    use crate::scanner::episode::{format_movie_display_title, movie_dedup_key};

    #[test]
    fn skips_hidden_folders_playlists_and_theme_mp3() {
        assert!(is_ignored_folder(".deletedByTMM"));
        assert!(is_ignored_folder("@eaDir"));
        assert!(!is_ignored_folder("F1 (2025)"));

        // IPTV .m3u playlists must never be indexed as audio
        assert!(classify_drive_file(
            "livetv-v2026-07-24-015722-228.m3u",
            "audio/x-mpegurl",
            LibraryKind::Movies
        )
        .is_none());

        // TV Show theme.mp3 must never be indexed as media
        assert!(classify_drive_file(
            "theme-v2026-07-24-023317-391.mp3",
            "audio/mpeg",
            LibraryKind::Shows
        )
        .is_none());

        // Real movie video file is accepted
        assert!(classify_drive_file(
            "F1 (2025) 1080p AAC-v2026-07-24-020854-925.mp4",
            "video/mp4",
            LibraryKind::Movies
        )
        .is_some());
    }

    #[test]
    fn deduplicates_folder_movie_and_loose_release_file() {
        let folder_movie = "F1 (2025)";
        let loose_movie = clean_drive_stem(
            "F1.2025.1080p.UHD.BluRay.x265.HDR.DV.DD 5.1-Pahe.in-v2026-07-24-070936-533.mkv",
        );
        assert_eq!(movie_dedup_key(folder_movie), movie_dedup_key(&loose_movie));
        assert_eq!(format_movie_display_title(&loose_movie), "F1 (2025)");

        let nysm_folder = "Now You See Me - Now You Don't (2025)";
        let nysm_loose = clean_drive_stem(
            "Now.You.See.Me.Now.You.Dont.2025.1080p.WEB-DL.x264.DD5.1-Pahe.in-v2026-07-24-070936-714.mkv",
        );
        assert_eq!(movie_dedup_key(nysm_folder), movie_dedup_key(&nysm_loose));

        let tb_folder = "Thunderbolts (2025)";
        let tb_loose = clean_drive_stem(
            "Thunderbolts.2025.1080p.BluRay.x264.DD+5.1-Pahe.in-v2026-07-24-070936-900.mkv",
        );
        assert_eq!(movie_dedup_key(tb_folder), movie_dedup_key(&tb_loose));

        let spidey = clean_drive_stem(
            "[DLNime.web.id] Spider-Man Brand New Day (2026) [1080p AMZN Web-DL x265].mkv",
        );
        assert_eq!(
            format_movie_display_title(&spidey),
            "Spider-Man Brand New Day (2026)"
        );
    }

    #[test]
    fn matches_versioned_drive_posters_thumbs_subtitles_and_nfo() {
        let vid_stem = clean_drive_stem("F1 (2025) 1080p AAC-v2026-07-24-020854-925.mp4");
        let images = vec![
            (
                "img-fanart".into(),
                clean_drive_stem("F1 (2025) 1080p AAC-fanart-v2026-07-24-020850-696.jpg")
                    .to_lowercase(),
            ),
            (
                "img-poster".into(),
                clean_drive_stem("F1 (2025) 1080p AAC-poster-v2026-07-24-020852-789.jpg")
                    .to_lowercase(),
            ),
        ];
        assert_eq!(
            match_sidecar_image(&vid_stem, &images, false).as_deref(),
            Some("img-poster")
        );

        let ep_stem =
            clean_drive_stem("The Flash - S09E01 - Wednesday Ever After-v2026-07-24-032907-990.mkv");
        let ep_imgs = vec![(
            "ep-thumb".into(),
            clean_drive_stem(
                "The Flash - S09E01 - Wednesday Ever After-thumb-v2026-07-24-032903-945.jpg",
            )
            .to_lowercase(),
        )];
        assert_eq!(
            match_sidecar_image(&ep_stem, &ep_imgs, true).as_deref(),
            Some("ep-thumb")
        );

        let subs = vec![(
            "sub-1".into(),
            clean_drive_stem(
                "The Flash - S09E01 - Wednesday Ever After.ind.mkv-v2026-07-24-032906-192.srt",
            ),
            "srt".into(),
        )];
        let matched = match_sidecar_subtitles(&ep_stem, &subs);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].1, "id");

        let nfo = "<movie><title>Agak Laen</title><plot>Empat sekawan mengelola rumah hantu.</plot></movie>";
        assert_eq!(
            extract_nfo_tag(nfo, "plot").as_deref(),
            Some("Empat sekawan mengelola rumah hantu.")
        );

        // Dedicated movie folder: mismatched subtitle filename (e.g. Indonesian.srt) still matches sole movie
        let movie_stem = clean_drive_stem("Agak.Laen.2024.1080p.WEB-DL.H264.mkv");
        let loose_subs = vec![
            ("sub-id".into(), clean_drive_stem("Indonesian.srt"), "srt".into()),
            ("sub-en".into(), clean_drive_stem("Agak Laen (2024) English.srt"), "srt".into()),
        ];
        let matched_sole = super::match_sidecar_subtitles_smart(&movie_stem, &loose_subs, true, None);
        assert_eq!(matched_sole.len(), 2);
        assert_eq!(matched_sole[0].1, "id");
        assert_eq!(matched_sole[1].1, "en");

        // Multi-movie root folder: normalized movie title key still matches despite different release tags
        let matched_norm = super::match_sidecar_subtitles_smart(&movie_stem, &loose_subs, false, None);
        assert_eq!(matched_norm.len(), 1);
        assert_eq!(matched_norm[0].0, "sub-en");
    }
}
