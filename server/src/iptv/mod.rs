pub mod epg;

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

fn infer_country(explicit: Option<String>, tvg_id: Option<&str>, group_title: Option<&str>) -> Option<String> {
    if let Some(c) = explicit {
        let cleaned = c.trim().to_uppercase();
        if !cleaned.is_empty() {
            return Some(cleaned.split(';').next().unwrap_or(&cleaned).trim().to_string());
        }
    }
    if let Some(id) = tvg_id {
        // Format in iptv-org / dhanytv: `RCTI.id@SD` or `CNN.us` -> extract `ID` or `US`
        let before_at = id.split('@').next().unwrap_or(id).trim();
        if let Some(suffix) = before_at.rsplit('.').next().map(str::trim) {
            if suffix.len() == 2 && suffix.chars().all(|c| c.is_ascii_alphabetic()) {
                return Some(suffix.to_uppercase());
            }
        }
    }
    if let Some(grp) = group_title {
        let gl = grp.to_ascii_lowercase();
        if gl.contains("indonesia") || gl == "local channels" {
            return Some("ID".to_string());
        }
    }
    None
}

/// Fast, streaming-friendly M3U / M3U8 playlist parser supporting `iptv-org` / `dhanytv` `#EXTINF`, `#EXTVLCOPT`, `#EXTHTTP`, and `#KODIPROP` metadata.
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
            pending_country = infer_country(explicit_country, tvg_id.as_deref(), group.as_deref());
            pending_cat = normalize_category(group);
            pending_logo = logo;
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
            } else if let Some(val) = opt.strip_prefix("http-origin=") {
                let v = val.trim();
                if !v.is_empty() && pending_referrer.is_none() {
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
        if let Some(raw_json) = line.strip_prefix("#EXTHTTP:") {
            if let Ok(map) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(
                raw_json.trim(),
            ) {
                for (k, v) in map {
                    if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        let kl = k.to_ascii_lowercase();
                        if kl == "referer" || kl == "referrer" {
                            pending_referrer = Some(s.to_string());
                        } else if kl == "user-agent" {
                            pending_user_agent = Some(s.to_string());
                        }
                    }
                }
            }
            continue;
        }
        if let Some(prop) = line.strip_prefix("#KODIPROP:") {
            let prop = prop.trim();
            if let Some(headers_raw) = prop
                .strip_prefix("inputstream.adaptive.stream_headers=")
                .or_else(|| prop.strip_prefix("inputstream.adaptive.manifest_headers="))
            {
                for pair in headers_raw.split(['|', '&']) {
                    if let Some((k, v)) = pair.split_once('=') {
                        let kl = k.trim().to_ascii_lowercase();
                        let val = v.trim();
                        if val.is_empty() {
                            continue;
                        }
                        if kl == "referer" || kl == "referrer" {
                            pending_referrer = Some(val.to_string());
                        } else if kl == "user-agent" {
                            pending_user_agent = Some(val.to_string());
                        }
                    }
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
    let epg_url = epg::extract_epg_url(&text);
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

    if let Some(epg_u) = epg_url {
        let pool_clone = pool.clone();
        tokio::spawn(async move {
            if let Err(err) = epg::sync_epg_from_url(&pool_clone, &epg_u).await {
                tracing::warn!(error = %err, url = %epg_u, "XMLTV EPG background sync failed");
            }
        });
    }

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

const IPTV_HEALTH_CONFIG_KEY: &str = "iptv_health_check_config_json";
const IPTV_HEALTH_LAST_RUN_KEY: &str = "iptv_health_check_last_json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IptvHealthCheckConfig {
    pub enabled: bool,
    pub country: String,
    pub interval_mins: u64,
    pub max_channels: i64,
}

impl Default for IptvHealthCheckConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            country: "ID".to_string(),
            interval_mins: 60,
            max_channels: 200,
        }
    }
}

impl IptvHealthCheckConfig {
    pub fn sanitized(mut self) -> Self {
        self.country = self.country.trim().to_uppercase();
        if self.country == "ALL" || self.country == "SEMUA" {
            self.country.clear();
        }
        self.interval_mins = self.interval_mins.clamp(15, 1440);
        self.max_channels = self.max_channels.clamp(10, 250);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IptvHealthCheckLastRun {
    pub checked_at: String,
    pub country: String,
    pub checked: usize,
    pub online: usize,
    pub offline: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IptvHealthCheckConfigStatus {
    pub enabled: bool,
    pub country: String,
    pub interval_mins: u64,
    pub max_channels: i64,
    pub last_run: Option<IptvHealthCheckLastRun>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IptvPresetDto {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub region: &'static str,
    pub description: &'static str,
}

/// Curated list of public IPTV M3U playlists (HLS/OTT compatible, auto-syncing XMLTV EPG when provided).
pub fn curated_public_presets() -> Vec<IptvPresetDto> {
    vec![
        IptvPresetDto {
            id: "dhanytv-id",
            name: "dhanytv Indonesia (HLS + EPG)",
            url: "https://raw.githubusercontent.com/dhasap/dhanytv/main/televizo/dhanytv-televizo-id.m3u8",
            region: "Indonesia · EPG",
            description: "~188 channel TV Indonesia (HLS non-DRM, update harian + jadwal acara EPG XMLTV otomatis).",
        },
        IptvPresetDto {
            id: "dhanytv-ott",
            name: "dhanytv OTT Global (HLS + EPG)",
            url: "https://raw.githubusercontent.com/dhasap/dhanytv/main/dhanytv-ott.m3u",
            region: "Global + ID · EPG",
            description: "~2.475 channel dari 39 negara versi OTT/HLS non-DRM + jadwal acara EPG XMLTV otomatis.",
        },
        IptvPresetDto {
            id: "iptv-indonesia-verified",
            name: "IPTV Indonesia Terverifikasi (FTA)",
            url: "https://raw.githubusercontent.com/yositapjani/iptv-indonesia/main/indonesia.m3u",
            region: "Indonesia",
            description: "~90 channel TV publik & daerah Indonesia yang diverifikasi rutin (ringan & cepat).",
        },
        IptvPresetDto {
            id: "iptv-org-id",
            name: "iptv-org Khusus Indonesia",
            url: "https://iptv-org.github.io/iptv/countries/id.m3u",
            region: "Indonesia",
            description: "~176 channel khusus Indonesia dari iptv-org — ringan untuk dicek statusnya.",
        },
        IptvPresetDto {
            id: "free-tv-global",
            name: "Free-TV/IPTV (FTA Resmi Global)",
            url: "https://raw.githubusercontent.com/Free-TV/IPTV/master/playlist.m3u8",
            region: "Global + ID",
            description: "~2.200 channel FTA resmi bebas DRM (termasuk CNBC/CNN Indonesia, BeritaSatu, BBC, NHK, DW).",
        },
        IptvPresetDto {
            id: "iptv-org-global",
            name: "iptv-org Global (Semua Negara)",
            url: DEFAULT_IPTV_ORG_URL,
            region: "Global",
            description: "~11.000+ channel publik seluruh dunia (sumber default).",
        },
    ]
}

pub async fn get_health_check_config(pool: &SqlitePool) -> AppResult<IptvHealthCheckConfig> {
    let saved: Option<(String,)> =
        sqlx::query_as("SELECT value FROM server_meta WHERE key = ?")
            .bind(IPTV_HEALTH_CONFIG_KEY)
            .fetch_optional(pool)
            .await?;
    let cfg = saved
        .and_then(|(raw,)| serde_json::from_str::<IptvHealthCheckConfig>(&raw).ok())
        .map(IptvHealthCheckConfig::sanitized)
        .unwrap_or_default();
    Ok(cfg)
}

pub async fn save_health_check_config(
    pool: &SqlitePool,
    cfg: IptvHealthCheckConfig,
) -> AppResult<IptvHealthCheckConfig> {
    let clean = cfg.sanitized();
    let encoded = serde_json::to_string(&clean).unwrap_or_default();
    sqlx::query(
        "INSERT INTO server_meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(IPTV_HEALTH_CONFIG_KEY)
    .bind(&encoded)
    .execute(pool)
    .await?;
    Ok(clean)
}

pub async fn get_health_check_last_run(pool: &SqlitePool) -> AppResult<Option<IptvHealthCheckLastRun>> {
    let saved: Option<(String,)> =
        sqlx::query_as("SELECT value FROM server_meta WHERE key = ?")
            .bind(IPTV_HEALTH_LAST_RUN_KEY)
            .fetch_optional(pool)
            .await?;
    Ok(saved.and_then(|(raw,)| serde_json::from_str::<IptvHealthCheckLastRun>(&raw).ok()))
}

pub async fn save_health_check_last_run(
    pool: &SqlitePool,
    run: &IptvHealthCheckLastRun,
) -> AppResult<()> {
    let encoded = serde_json::to_string(run).unwrap_or_default();
    sqlx::query(
        "INSERT INTO server_meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(IPTV_HEALTH_LAST_RUN_KEY)
    .bind(&encoded)
    .execute(pool)
    .await?;
    Ok(())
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
#EXTHTTP:{"Referer":"https://www.cnnindonesia.com/","User-Agent":"CustomExtHttpUA/2.0"}
https://example.com/live/cnnid/master.m3u8
#EXTINF:-1 tvg-id="ESPN.us" group-title="Sports",ESPN HD
#KODIPROP:inputstream.adaptive.stream_headers=Referer=https://espn.example/|User-Agent=KodiUA/1.0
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
        assert_eq!(
            channels[1].http_referrer.as_deref(),
            Some("https://www.cnnindonesia.com/")
        );
        assert_eq!(
            channels[1].http_user_agent.as_deref(),
            Some("CustomExtHttpUA/2.0")
        );

        assert_eq!(channels[2].category, "Sports");
        assert_eq!(channels[2].country.as_deref(), Some("US"));
        assert_eq!(
            channels[2].http_referrer.as_deref(),
            Some("https://espn.example/")
        );
        assert_eq!(channels[2].http_user_agent.as_deref(), Some("KodiUA/1.0"));

        assert_eq!(channels[3].name, "Test Fallback, Channel");
        assert_eq!(channels[3].category, "General");
    }
}
