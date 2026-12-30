use std::{
    collections::HashSet,
    path::Path,
    time::Duration,
};

use chrono::Utc;
use jellyrust_core::ScanReport;
use reqwest::{header, Client, StatusCode};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::error::{AppError, AppResult};

pub const DEFAULT_IPTV_ORG_URL: &str = "https://iptv-org.github.io/iptv/index.m3u";
const IPTV_DEFAULT_SEEDED_KEY: &str = "iptv_default_seeded";
const MAX_PLAYLIST_BYTES: usize = 32 * 1024 * 1024; // 32 MiB cap safe for 1 GB RAM STB

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct IptvSyncMeta {
    etag: Option<String>,
    last_modified: Option<String>,
    content_hash: String,
    channel_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedIptvChannel {
    pub name: String,
    pub stream_url: String,
    pub category: String,
    pub logo_url: Option<String>,
    pub tvg_id: Option<String>,
    pub country: Option<String>,
    pub language: Option<String>,
    pub http_referrer: Option<String>,
    pub http_user_agent: Option<String>,
}

/// Returns true if a library path points to an M3U/IPTV source (HTTP(S) playlist URL or local .m3u/.m3u8 file).
pub fn is_iptv_source(path: &str) -> bool {
    let trimmed = path.trim();
    let lower = trimmed.to_lowercase();
    if (lower.starts_with("http://") || lower.starts_with("https://"))
        && !lower.contains("drive.google.com")
    {
        return true;
    }
    lower.ends_with(".m3u") || lower.ends_with(".m3u8")
}

/// Automatically registers the default IPTV-Org Live TV library once on first boot
/// (if no IPTV library exists and the user hasn't previously removed it).
pub async fn ensure_default_iptv_library(pool: &SqlitePool) -> AppResult<bool> {
    let seeded: Option<(String,)> =
        sqlx::query_as("SELECT value FROM server_meta WHERE key = ?")
            .bind(IPTV_DEFAULT_SEEDED_KEY)
            .fetch_optional(pool)
            .await?;
    if seeded.is_some() {
        return Ok(false);
    }

    let existing_iptv: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM libraries WHERE LOWER(kind) = 'iptv'")
            .fetch_one(pool)
            .await?;

    let mut created = false;
    if existing_iptv.0 == 0 {
        let id = uuid::Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let res = sqlx::query(
            "INSERT OR IGNORE INTO libraries (id, name, path, kind, created_at) VALUES (?, ?, ?, 'iptv', ?)",
        )
        .bind(&id)
        .bind("Live TV (IPTV)")
        .bind(DEFAULT_IPTV_ORG_URL)
        .bind(&now)
        .execute(pool)
        .await?;
        created = res.rows_affected() > 0;
        if created {
            tracing::info!(
                library_id = %id,
                url = DEFAULT_IPTV_ORG_URL,
                "Seeded default IPTV-Org Live TV library"
            );
        }
    }

    sqlx::query(
        "INSERT INTO server_meta (key, value) VALUES (?, '1') ON CONFLICT(key) DO UPDATE SET value = '1'",
    )
    .bind(IPTV_DEFAULT_SEEDED_KEY)
    .execute(pool)
    .await?;

    Ok(created)
}

/// Deterministic 128-bit FNV-1a hex digest (zero extra deps, stable across architectures & Rust versions).
pub fn stable_hex_hash(bytes: &[u8]) -> String {
    let mut h1: u64 = 0xcbf29ce484222325;
    let mut h2: u64 = 0x84222325cbf29ce4;
    for &b in bytes {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x100000001b3);
        h2 ^= (b.wrapping_add(0x5a)) as u64;
        h2 = h2.wrapping_mul(0x100000001b3);
    }
    format!("{h1:016x}{h2:016x}")
}

fn stable_channel_id(library_id: &str, stream_url: &str) -> String {
    let key = format!("iptv:{library_id}:{stream_url}");
    stable_hex_hash(key.as_bytes())
}

fn extract_attr(line: &str, attr_name: &str) -> Option<String> {
    // Match `attr_name="..."` case-insensitively
    let lower = line.to_ascii_lowercase();
    let needle = format!("{}=\"", attr_name.to_ascii_lowercase());
    let start = lower.find(&needle)?;
    let val_start = start + needle.len();
    let rest = &line[val_start..];
    let end = rest.find('"')?;
    let val = rest[..end].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

fn extract_display_name(extinf_line: &str) -> String {
    // Find the first comma outside of quoted attribute values (channel names may contain commas)
    let mut in_quotes = false;
    for (idx, ch) in extinf_line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                let name = extinf_line[idx + 1..].trim();
                if !name.is_empty() {
                    return name.to_string();
                }
                break;
            }
            _ => {}
        }
    }
    "Unnamed Channel".to_string()
}

fn normalize_category(raw: Option<String>) -> String {
    let Some(val) = raw else {
        return "General".to_string();
    };
    // iptv-org often uses semicolon-separated categories like "News;Business" -> primary "News"
    for part in val.split(';') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if matches!(lower.as_str(), "undefined" | "uncategorized" | "unknown" | "none") {
            return "General".to_string();
        }
        return trimmed.to_string();
    }
    "General".to_string()
}

fn infer_country(explicit: Option<String>, tvg_id: Option<&str>) -> Option<String> {
    if let Some(c) = explicit {
        let cleaned = c.trim().to_uppercase();
        if !cleaned.is_empty() {
            return Some(cleaned.split(';').next().unwrap_or(&cleaned).trim().to_string());
        }
    }
    let id = tvg_id?;
    // Format in iptv-org: `RCTI.id@SD` or `CNN.us` -> extract `ID` or `US`
    let before_at = id.split('@').next().unwrap_or(id).trim();
    let suffix = before_at.rsplit('.').next()?.trim();
    if suffix.len() == 2 && suffix.chars().all(|c| c.is_ascii_alphabetic()) {
        return Some(suffix.to_uppercase());
    }
    None
}

/// Fast, streaming-friendly M3U / M3U8 playlist parser supporting `iptv-org` `#EXTINF` and `#EXTVLCOPT` metadata.
pub fn parse_m3u_channels(content: &str) -> Vec<ParsedIptvChannel> {
    let mut channels = Vec::new();
    let mut seen_urls: HashSet<String> = HashSet::new();

    let mut pending_name: Option<String> = None;
    let mut pending_cat: String = "General".to_string();
    let mut pending_logo: Option<String> = None;
    let mut pending_tvg_id: Option<String> = None;
    let mut pending_country: Option<String> = None;
    let mut pending_lang: Option<String> = None;
    let mut pending_referrer: Option<String> = None;
    let mut pending_user_agent: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#EXTINF:") {
            let tvg_id = extract_attr(line, "tvg-id");
            let logo = extract_attr(line, "tvg-logo").filter(|u| {
                u.starts_with("http://") || u.starts_with("https://")
            });
            let group = extract_attr(line, "group-title");
            let explicit_country = extract_attr(line, "tvg-country");
            let language = extract_attr(line, "tvg-language");
            let attr_referrer = extract_attr(line, "http-referrer");
            let attr_ua = extract_attr(line, "http-user-agent");

            pending_name = Some(extract_display_name(line));
            pending_cat = normalize_category(group);
            pending_logo = logo;
            pending_country = infer_country(explicit_country, tvg_id.as_deref());
            pending_tvg_id = tvg_id;
            pending_lang = language;
            pending_referrer = attr_referrer;
            pending_user_agent = attr_ua;
            continue;
        }
        if let Some(opt) = line.strip_prefix("#EXTVLCOPT:") {
            let opt = opt.trim();
            if let Some(val) = opt
                .strip_prefix("http-referrer=")
                .or_else(|| opt.strip_prefix("http-referer="))
            {
                let v = val.trim();
                if !v.is_empty() {
                    pending_referrer = Some(v.to_string());
                }
            } else if let Some(val) = opt.strip_prefix("http-user-agent=") {
                let v = val.trim();
                if !v.is_empty() {
                    pending_user_agent = Some(v.to_string());
                }
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }

        let lower = line.to_ascii_lowercase();
        let is_stream = lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("rtmp://")
            || lower.starts_with("rtsp://");
        if !is_stream {
            continue;
        }

        if !seen_urls.insert(line.to_string()) {
            pending_name = None;
            pending_referrer = None;
            pending_user_agent = None;
            continue;
        }

        let name = pending_name
            .take()
            .unwrap_or_else(|| line.rsplit('/').next().unwrap_or("Live Stream").to_string());

        channels.push(ParsedIptvChannel {
            name,
            stream_url: line.to_string(),
            category: std::mem::replace(&mut pending_cat, "General".to_string()),
            logo_url: pending_logo.take(),
            tvg_id: pending_tvg_id.take(),
            country: pending_country.take(),
            language: pending_lang.take(),
            http_referrer: pending_referrer.take(),
            http_user_agent: pending_user_agent.take(),
        });
    }

    channels
}

fn build_http_client() -> AppResult<Client> {
    Client::builder()
        .user_agent("JellyRust/0.1 (IPTV-Scanner)")
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(45))
        .build()
        .map_err(|e| AppError::Internal(format!("Failed to construct HTTP client: {e}")))
}

fn sync_meta_key(library_id: &str) -> String {
    format!("iptv_sync:{library_id}")
}

/// Checks an IPTV M3U source (HTTP conditional ETag/Last-Modified or local file hash) and updates
/// `iptv_channels` in a single atomic SQLite transaction only when channels changed (or `force == true`).
/// Returns `(did_update, ScanReport)`.
pub async fn check_and_scan_iptv_library(
    pool: &SqlitePool,
    library_id: &str,
    source: &str,
    force: bool,
) -> AppResult<(bool, ScanReport)> {
    let existing_count: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM iptv_channels WHERE library_id = ?")
            .bind(library_id)
            .fetch_one(pool)
            .await?;

    let meta_key = sync_meta_key(library_id);
    let prev_meta: IptvSyncMeta = sqlx::query_as::<_, (String,)>(
        "SELECT value FROM server_meta WHERE key = ?",
    )
    .bind(&meta_key)
    .fetch_optional(pool)
    .await?
    .and_then(|(raw,)| serde_json::from_str(&raw).ok())
    .unwrap_or_default();

    let must_scan = force || existing_count.0 == 0 || !prev_meta.content_hash.starts_with("v2:");
    let trimmed = source.trim();

    let (body_bytes, new_etag, new_last_modified) =
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            let http = build_http_client()?;
            let mut req = http.get(trimmed);
            if !must_scan {
                if let Some(etag) = &prev_meta.etag {
                    req = req.header(header::IF_NONE_MATCH, etag.as_str());
                }
                if let Some(lm) = &prev_meta.last_modified {
                    req = req.header(header::IF_MODIFIED_SINCE, lm.as_str());
                }
            }

            let resp = req.send().await.map_err(|e| {
                AppError::ServiceUnavailable(format!("Gagal mengambil playlist IPTV '{trimmed}': {e}"))
            })?;

            if resp.status() == StatusCode::NOT_MODIFIED && !must_scan {
                return Ok((
                    false,
                    ScanReport {
                        library_id: library_id.to_string(),
                        scanned_files: existing_count.0.max(0) as usize,
                        added_items: 0,
                        updated_items: 0,
                        subtitles_indexed: 0,
                        series_indexed: 0,
                        artwork_fetched: 0,
                    },
                ));
            }

            if !resp.status().is_success() {
                return Err(AppError::ServiceUnavailable(format!(
                    "Playlist IPTV mengembalikan HTTP {}",
                    resp.status()
                )));
            }

            let etag = resp
                .headers()
                .get(header::ETAG)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let last_mod = resp
                .headers()
                .get(header::LAST_MODIFIED)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);

            if let Some(len) = resp.content_length() {
                if len as usize > MAX_PLAYLIST_BYTES {
                    return Err(AppError::BadRequest(format!(
                        "Playlist IPTV terlalu besar ({len} bytes > 32 MiB)"
                    )));
                }
            }

            let bytes = resp.bytes().await.map_err(|e| {
                AppError::ServiceUnavailable(format!("Gagal membaca isi playlist IPTV: {e}"))
            })?;
            if bytes.len() > MAX_PLAYLIST_BYTES {
                return Err(AppError::BadRequest(
                    "Playlist IPTV melebihi batas 32 MiB untuk STB RAM 1 GB".into(),
                ));
            }
            (bytes.to_vec(), etag, last_mod)
        } else {
            let path = Path::new(trimmed);
            let bytes = tokio::fs::read(path).await.map_err(|e| {
                AppError::NotFound(format!("File playlist M3U tidak ditemukan ({trimmed}): {e}"))
            })?;
            if bytes.len() > MAX_PLAYLIST_BYTES {
                return Err(AppError::BadRequest(
                    "File M3U melebihi batas 32 MiB".into(),
                ));
            }
            (bytes, None, None)
        };

    let content_hash = format!("v2:{}", stable_hex_hash(&body_bytes));
    if !must_scan && !prev_meta.content_hash.is_empty() && prev_meta.content_hash == content_hash {
        // Save refreshed ETag/Last-Modified even if body hash was identical
        let refreshed_meta = IptvSyncMeta {
            etag: new_etag.or(prev_meta.etag),
            last_modified: new_last_modified.or(prev_meta.last_modified),
            content_hash,
            channel_count: existing_count.0.max(0) as usize,
        };
        if let Ok(encoded) = serde_json::to_string(&refreshed_meta) {
            let _ = sqlx::query(
                "INSERT INTO server_meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )
            .bind(&meta_key)
            .bind(&encoded)
            .execute(pool)
            .await;
        }
        return Ok((
            false,
            ScanReport {
                library_id: library_id.to_string(),
                scanned_files: existing_count.0.max(0) as usize,
                added_items: 0,
                updated_items: 0,
                subtitles_indexed: 0,
                series_indexed: 0,
                artwork_fetched: 0,
            },
        ));
    }

    let text = String::from_utf8_lossy(&body_bytes);
    let parsed = parse_m3u_channels(&text);
    drop(text);
    drop(body_bytes);

    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin().await?;

    let existing_status: std::collections::HashMap<String, (Option<String>, Option<String>)> =
        sqlx::query_as::<_, (String, Option<String>, Option<String>)>(
            "SELECT id, status, last_checked_at FROM iptv_channels WHERE library_id = ?",
        )
        .bind(library_id)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|(id, st, checked)| (id, (st, checked)))
        .collect();

    sqlx::query("DELETE FROM iptv_channels WHERE library_id = ?")
        .bind(library_id)
        .execute(&mut *tx)
        .await?;

    let mut added_items = 0usize;
    let mut updated_items = 0usize;

    for ch in &parsed {
        let ch_id = stable_channel_id(library_id, &ch.stream_url);
        let (prev_status, prev_checked) = if let Some((st, chk)) = existing_status.get(&ch_id) {
            updated_items += 1;
            (st.clone(), chk.clone())
        } else {
            added_items += 1;
            (None, None)
        };

        sqlx::query(
            r#"
            INSERT INTO iptv_channels (
                id, library_id, name, stream_url, category, logo_url, tvg_id, country, language, http_referrer, http_user_agent, status, last_checked_at, updated_at
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(&ch_id)
        .bind(library_id)
        .bind(&ch.name)
        .bind(&ch.stream_url)
        .bind(&ch.category)
        .bind(&ch.logo_url)
        .bind(&ch.tvg_id)
        .bind(&ch.country)
        .bind(&ch.language)
        .bind(&ch.http_referrer)
        .bind(&ch.http_user_agent)
        .bind(&prev_status)
        .bind(&prev_checked)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    }

    let next_meta = IptvSyncMeta {
        etag: new_etag,
        last_modified: new_last_modified,
        content_hash,
        channel_count: parsed.len(),
    };
    let encoded_meta = serde_json::to_string(&next_meta).unwrap_or_default();
    sqlx::query(
        "INSERT INTO server_meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(&meta_key)
    .bind(&encoded_meta)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    let with_ref = parsed.iter().filter(|c| c.http_referrer.is_some()).count();
    let with_ua = parsed.iter().filter(|c| c.http_user_agent.is_some()).count();
    crate::debug_log::push(
        "iptv",
        "INFO",
        format!(
            "Scan M3U selesai: {} channel ({added_items} baru, {updated_items} update, {with_ref} pakai Referer, {with_ua} pakai User-Agent)",
            parsed.len()
        ),
    );

    Ok((
        true,
        ScanReport {
            library_id: library_id.to_string(),
            scanned_files: parsed.len(),
            added_items,
            updated_items,
            subtitles_indexed: 0,
            series_indexed: 0,
            artwork_fetched: 0,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_iptv_org_m3u_entries_categories_and_country() {
        let sample = r#"#EXTM3U
#EXTINF:-1 tvg-id="RCTI.id@SD" tvg-logo="https://i.imgur.com/rcti.png" group-title="General;Entertainment",RCTI (1080p)
#EXTVLCOPT:http-referrer=https://www.rctiplus.com/
#EXTVLCOPT:http-user-agent=Mozilla/5.0 (Windows NT 10.0; Win64; x64)
https://example.com/live/rcti/index.m3u8
#EXTINF:-1 tvg-id="CNNIndonesia.id" tvg-logo="https://i.imgur.com/cnn.png" group-title="News",CNN Indonesia
https://example.com/live/cnnid/master.m3u8
#EXTINF:-1 tvg-id="ESPN.us" group-title="Sports",ESPN HD
https://example.com/live/espn/index.m3u8
#EXTINF:-1 group-title="Undefined",Test Fallback, Channel
https://example.com/live/fallback.m3u8
"#;
        let channels = parse_m3u_channels(sample);
        assert_eq!(channels.len(), 4);

        assert_eq!(channels[0].name, "RCTI (1080p)");
        assert_eq!(channels[0].category, "General");
        assert_eq!(channels[0].country.as_deref(), Some("ID"));
        assert_eq!(
            channels[0].http_referrer.as_deref(),
            Some("https://www.rctiplus.com/")
        );
        assert_eq!(
            channels[0].http_user_agent.as_deref(),
            Some("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        );
        assert_eq!(
            channels[0].logo_url.as_deref(),
            Some("https://i.imgur.com/rcti.png")
        );

        assert_eq!(channels[1].name, "CNN Indonesia");
        assert_eq!(channels[1].category, "News");
        assert_eq!(channels[1].country.as_deref(), Some("ID"));
        assert_eq!(channels[1].http_referrer, None);

        assert_eq!(channels[2].category, "Sports");
        assert_eq!(channels[2].country.as_deref(), Some("US"));

        assert_eq!(channels[3].name, "Test Fallback, Channel");
        assert_eq!(channels[3].category, "General");
    }
}
