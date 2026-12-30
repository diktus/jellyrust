use std::{sync::OnceLock, time::Duration};

use axum::{
    body::{Body, Bytes},
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use futures_util::{stream, StreamExt, TryStreamExt};
use jellyrust_core::{
    IptvCategoryDto, IptvChannelDto, IptvChannelsResponse, IptvHealthCheckResponse, LibraryDto,
    LibraryKind,
};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{FromRow, QueryBuilder, Sqlite};
use tokio::sync::Semaphore;

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct IptvCategoriesQuery {
    pub library_id: Option<String>,
    pub country: Option<String>,
    pub hide_offline: Option<bool>,
    pub online_only: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct IptvChannelsQuery {
    pub library_id: Option<String>,
    pub category: Option<String>,
    pub country: Option<String>,
    pub search: Option<String>,
    pub hide_offline: Option<bool>,
    pub online_only: Option<bool>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct IptvProxyQuery {
    pub url: String,
    pub ch: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct IptvStatusReportBody {
    pub status: String,
}

#[derive(Debug, Deserialize, Default)]
pub struct IptvHealthCheckRequest {
    pub library_id: Option<String>,
    pub country: Option<String>,
    pub category: Option<String>,
    pub search: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct UploadIptvM3uRequest {
    pub name: String,
    pub filename: Option<String>,
    pub content: String,
}

#[derive(Debug, FromRow)]
struct ChannelRow {
    id: String,
    library_id: String,
    name: String,
    stream_url: String,
    category: String,
    logo_url: Option<String>,
    tvg_id: Option<String>,
    country: Option<String>,
    language: Option<String>,
    http_referrer: Option<String>,
    http_user_agent: Option<String>,
    status: Option<String>,
    last_checked_at: Option<String>,
    updated_at: String,
}

impl From<ChannelRow> for IptvChannelDto {
    fn from(r: ChannelRow) -> Self {
        let updated_at = DateTime::parse_from_rfc3339(&r.updated_at)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        let last_checked_at = r
            .last_checked_at
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc));
        Self {
            id: r.id,
            library_id: r.library_id,
            name: r.name,
            stream_url: r.stream_url,
            category: r.category,
            logo_url: r.logo_url,
            tvg_id: r.tvg_id,
            country: r.country,
            language: r.language,
            http_referrer: r.http_referrer,
            http_user_agent: r.http_user_agent,
            status: r.status,
            last_checked_at,
            now_playing: None,
            updated_at,
        }
    }
}

async fn fetch_categories(
    state: &AppState,
    library_id: Option<&str>,
    country: Option<&str>,
    hide_offline: bool,
    online_only: bool,
) -> AppResult<Vec<IptvCategoryDto>> {
    let mut qb: QueryBuilder<Sqlite> =
        QueryBuilder::new("SELECT category, COUNT(*) AS cnt FROM iptv_channels WHERE 1=1");
    if let Some(lib_id) = library_id.filter(|s| !s.trim().is_empty()) {
        qb.push(" AND library_id = ").push_bind(lib_id.trim());
    }
    if let Some(c) = country.filter(|s| !s.trim().is_empty()) {
        qb.push(" AND UPPER(country) = ")
            .push_bind(c.trim().to_uppercase());
    }
    if online_only {
        qb.push(" AND LOWER(COALESCE(status, '')) = 'online'");
    } else if hide_offline {
        qb.push(" AND COALESCE(status, '') != 'offline'");
    }
    qb.push(" GROUP BY category ORDER BY category COLLATE NOCASE ASC");

    let rows: Vec<(String, i64)> = qb.build_query_as().fetch_all(&state.pool).await?;
    Ok(rows
        .into_iter()
        .map(|(name, count)| IptvCategoryDto { name, count })
        .collect())
}

async fn fetch_countries(
    state: &AppState,
    library_id: Option<&str>,
) -> AppResult<Vec<IptvCategoryDto>> {
    let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
        "SELECT country, COUNT(*) AS cnt FROM iptv_channels WHERE country IS NOT NULL AND country != ''",
    );
    if let Some(lib_id) = library_id.filter(|s| !s.trim().is_empty()) {
        qb.push(" AND library_id = ").push_bind(lib_id.trim());
    }
    qb.push(" GROUP BY country ORDER BY CASE WHEN UPPER(country) = 'ID' THEN 0 ELSE 1 END, cnt DESC, country ASC LIMIT 80");

    let rows: Vec<(String, i64)> = qb.build_query_as().fetch_all(&state.pool).await?;
    Ok(rows
        .into_iter()
        .map(|(name, count)| IptvCategoryDto { name, count })
        .collect())
}

pub async fn list_categories(
    State(state): State<AppState>,
    _auth: AuthUser,
    Query(query): Query<IptvCategoriesQuery>,
) -> AppResult<Json<Vec<IptvCategoryDto>>> {
    let cats = fetch_categories(
        &state,
        query.library_id.as_deref(),
        query.country.as_deref(),
        query.hide_offline.unwrap_or(false),
        query.online_only.unwrap_or(false),
    )
    .await?;
    Ok(Json(cats))
}

pub async fn list_channels(
    State(state): State<AppState>,
    _auth: AuthUser,
    Query(query): Query<IptvChannelsQuery>,
) -> AppResult<Json<IptvChannelsResponse>> {
    let limit = query.limit.unwrap_or(120).clamp(1, 500);
    let offset = query.offset.unwrap_or(0).max(0);
    let online_only = query.online_only.unwrap_or(false);
    let hide_offline = query.hide_offline.unwrap_or(false);

    let lib_filter = query
        .library_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let cat_filter = query
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all") && !s.eq_ignore_ascii_case("semua"));
    let country_filter = query
        .country
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all") && !s.eq_ignore_ascii_case("semua"))
        .map(|s| s.to_uppercase());
    let search_pattern = query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    // Count matching channels
    let mut count_qb: QueryBuilder<Sqlite> =
        QueryBuilder::new("SELECT COUNT(*) FROM iptv_channels WHERE 1=1");
    if let Some(lib_id) = lib_filter {
        count_qb.push(" AND library_id = ").push_bind(lib_id);
    }
    if let Some(cat) = cat_filter {
        count_qb.push(" AND LOWER(category) = ").push_bind(cat.to_lowercase());
    }
    if let Some(ref c) = country_filter {
        count_qb.push(" AND UPPER(country) = ").push_bind(c);
    }
    if online_only {
        count_qb.push(" AND LOWER(COALESCE(status, '')) = 'online'");
    } else if hide_offline {
        count_qb.push(" AND COALESCE(status, '') != 'offline'");
    }
    if let Some(ref pat) = search_pattern {
        count_qb
            .push(" AND (name LIKE ")
            .push_bind(pat)
            .push(" OR category LIKE ")
            .push_bind(pat)
            .push(" OR COALESCE(country, '') LIKE ")
            .push_bind(pat)
            .push(")");
    }
    let (total_count,): (i64,) = count_qb.build_query_as().fetch_one(&state.pool).await?;

    // Fetch paginated channels (prefer Indonesia first, then online > unknown > offline)
    let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
        "SELECT id, library_id, name, stream_url, category, logo_url, tvg_id, country, language, http_referrer, http_user_agent, status, last_checked_at, updated_at FROM iptv_channels WHERE 1=1",
    );
    if let Some(lib_id) = lib_filter {
        qb.push(" AND library_id = ").push_bind(lib_id);
    }
    if let Some(cat) = cat_filter {
        qb.push(" AND LOWER(category) = ").push_bind(cat.to_lowercase());
    }
    if let Some(ref c) = country_filter {
        qb.push(" AND UPPER(country) = ").push_bind(c);
    }
    if online_only {
        qb.push(" AND LOWER(COALESCE(status, '')) = 'online'");
    } else if hide_offline {
        qb.push(" AND COALESCE(status, '') != 'offline'");
    }
    if let Some(ref pat) = search_pattern {
        qb.push(" AND (name LIKE ")
            .push_bind(pat)
            .push(" OR category LIKE ")
            .push_bind(pat)
            .push(" OR COALESCE(country, '') LIKE ")
            .push_bind(pat)
            .push(")");
    }
    qb.push(
        " ORDER BY CASE WHEN UPPER(COALESCE(country, '')) = 'ID' THEN 0 ELSE 1 END, \
         CASE COALESCE(status, '') WHEN 'online' THEN 0 WHEN 'offline' THEN 2 ELSE 1 END, \
         name COLLATE NOCASE ASC LIMIT ",
    )
    .push_bind(limit)
    .push(" OFFSET ")
    .push_bind(offset);

    let rows: Vec<ChannelRow> = qb.build_query_as().fetch_all(&state.pool).await?;
    let mut channels: Vec<IptvChannelDto> = rows.into_iter().map(Into::into).collect();

    // Attach current EPG programme title ("Sedang Tayang") in a single batched query
    let tvg_ids: Vec<String> = channels.iter().filter_map(|c| c.tvg_id.clone()).collect();
    if let Ok(epg_map) = crate::iptv::epg::lookup_now_playing_map(&state.pool, &tvg_ids).await {
        for ch in &mut channels {
            if let Some(ref tid) = ch.tvg_id {
                ch.now_playing = epg_map.get(tid).cloned();
            }
        }
    }

    let categories = fetch_categories(
        &state,
        lib_filter,
        country_filter.as_deref(),
        hide_offline,
        online_only,
    )
    .await?;
    let countries = fetch_countries(&state, lib_filter).await?;

    Ok(Json(IptvChannelsResponse {
        channels,
        total_count,
        categories,
        countries,
    }))
}

pub async fn get_channel(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<IptvChannelDto>> {
    let row = sqlx::query_as::<_, ChannelRow>(
        "SELECT id, library_id, name, stream_url, category, logo_url, tvg_id, country, language, http_referrer, http_user_agent, status, last_checked_at, updated_at FROM iptv_channels WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(&state.pool)
    .await?;

    let Some(row) = row else {
        return Err(AppError::NotFound("IPTV channel not found".into()));
    };
    let mut dto: IptvChannelDto = row.into();
    if let Some(ref tid) = dto.tvg_id {
        if let Ok(map) =
            crate::iptv::epg::lookup_now_playing_map(&state.pool, std::slice::from_ref(tid)).await
        {
            dto.now_playing = map.get(tid).cloned();
        }
    }
    Ok(Json(dto))
}

pub async fn get_channel_epg(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Json<Vec<jellyrust_core::IptvEpgProgramDto>>> {
    let row: Option<(Option<String>,)> =
        sqlx::query_as("SELECT tvg_id FROM iptv_channels WHERE id = ?")
            .bind(&id)
            .fetch_optional(&state.pool)
            .await?;
    let Some((Some(tvg_id),)) = row else {
        return Ok(Json(Vec::new()));
    };
    let list = crate::iptv::epg::get_channel_epg(&state.pool, &tvg_id).await?;
    Ok(Json(list))
}

fn validate_public_stream_url(raw: &str) -> AppResult<Url> {
    let parsed = Url::parse(raw.trim())
        .map_err(|_| AppError::BadRequest("URL stream IPTV tidak valid".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(AppError::BadRequest(
            "Proxy IPTV hanya mendukung skema http/https".into(),
        ));
    }
    if let Some(host) = parsed.host_str() {
        let h = host.to_ascii_lowercase();
        if h == "localhost"
            || h == "127.0.0.1"
            || h == "::1"
            || h == "0.0.0.0"
            || h.starts_with("169.254.")
        {
            return Err(AppError::Forbidden(
                "Proxy ke alamat lokal/loopback diblokir".into(),
            ));
        }
    }
    Ok(parsed)
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

fn rewrite_m3u8_playlist(
    content: &str,
    base_url: &Url,
    token: &str,
    channel_id: Option<&str>,
) -> String {
    let mut out = String::with_capacity(content.len() + 512);
    let enc_tok = percent_encode_query(token);
    let ch_suffix = channel_id
        .filter(|s| !s.is_empty())
        .map(|id| format!("&ch={}", percent_encode_query(id)))
        .unwrap_or_default();

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            out.push('\n');
            continue;
        }
        if trimmed.starts_with('#') {
            // Rewrite URI="..." attributes inside #EXT-X-KEY / #EXT-X-MEDIA / #EXT-X-MAP / #EXT-X-I-FRAME-STREAM-INF
            if let Some(uri_pos) = trimmed.find("URI=\"") {
                let val_start = uri_pos + 5;
                if let Some(val_end_rel) = trimmed[val_start..].find('"') {
                    let raw_uri = &trimmed[val_start..val_start + val_end_rel];
                    if let Ok(resolved) = base_url.join(raw_uri) {
                        let proxied = format!(
                            "/Iptv/Proxy?url={}{ch_suffix}&token={enc_tok}",
                            percent_encode_query(resolved.as_str()),
                        );
                        out.push_str(&trimmed[..val_start]);
                        out.push_str(&proxied);
                        out.push_str(&trimmed[val_start + val_end_rel..]);
                        out.push('\n');
                        continue;
                    }
                }
            }
            out.push_str(trimmed);
            out.push('\n');
            continue;
        }

        if let Ok(resolved) = base_url.join(trimmed) {
            out.push_str(&format!(
                "/Iptv/Proxy?url={}{ch_suffix}&token={enc_tok}\n",
                percent_encode_query(resolved.as_str()),
            ));
        } else {
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out
}

fn iptv_http_client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        Client::builder()
            .user_agent("Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36")
            .connect_timeout(Duration::from_secs(12))
            .read_timeout(Duration::from_secs(20))
            .danger_accept_invalid_certs(true)
            .redirect(reqwest::redirect::Policy::limited(8))
            .pool_max_idle_per_host(6)
            .build()
            .expect("failed to build shared IPTV HTTP proxy client")
    })
}

fn iptv_proxy_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| Semaphore::new(32))
}

fn looks_like_m3u8_bytes(chunk: &[u8]) -> bool {
    let trimmed = chunk.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(chunk);
    let trimmed = trimmed
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map(|i| &trimmed[i..])
        .unwrap_or(&[]);
    trimmed.starts_with(b"#EXTM3U") || trimmed.starts_with(b"#EXT-X-")
}

async fn proxy_http_stream(
    target_url: &str,
    raw_token: &str,
    req_headers: &HeaderMap,
    channel_id: Option<&str>,
    http_referrer: Option<&str>,
    http_user_agent: Option<&str>,
) -> AppResult<Response> {
    let parsed = validate_public_stream_url(target_url)?;
    let mut req = iptv_http_client()
        .get(parsed.clone())
        .header(header::ACCEPT, "*/*");

    if let Some(ua) = http_user_agent.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header(header::USER_AGENT, ua);
    }
    if let Some(ref_val) = http_referrer.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header(header::REFERER, ref_val);
        if let Ok(ref_url) = Url::parse(ref_val) {
            let origin = ref_url.origin().ascii_serialization();
            if origin != "null" {
                req = req.header(header::ORIGIN, origin);
            }
        }
    }
    if let Some(range) = req_headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
        req = req.header(header::RANGE, range);
    }

    let upstream = req.send().await.map_err(|e| {
        crate::debug_log::push(
            "iptv",
            "ERROR",
            format!("Proxy upstream gagal ({target_url}): {e}"),
        );
        AppError::ServiceUnavailable(format!("Stream IPTV tidak dapat dijangkau: {e}"))
    })?;

    let status = upstream.status();
    if !status.is_success() && status != StatusCode::PARTIAL_CONTENT {
        crate::debug_log::push(
            "iptv",
            "ERROR",
            format!(
                "Proxy upstream HTTP {status} url={} ref={} ua={}",
                upstream.url(),
                http_referrer.unwrap_or("-"),
                http_user_agent.map(|_| "custom").unwrap_or("default")
            ),
        );
        return Err(AppError::ServiceUnavailable(format!(
            "Stream IPTV mengembalikan HTTP {status}"
        )));
    }

    let final_url = upstream.url().clone();
    let ct = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let content_range = upstream.headers().get(header::CONTENT_RANGE).cloned();
    let content_length = upstream.headers().get(header::CONTENT_LENGTH).cloned();

    let url_lower = final_url.as_str().to_ascii_lowercase();
    let ct_lower = ct.to_ascii_lowercase();
    let is_declared_m3u8 = ct_lower.contains("mpegurl")
        || ct_lower.contains("x-mpegurl")
        || final_url.path().to_ascii_lowercase().ends_with(".m3u8")
        || final_url.path().to_ascii_lowercase().ends_with(".m3u")
        || url_lower.contains(".m3u8?");

    if is_declared_m3u8 {
        let bytes = upstream.bytes().await.map_err(|e| {
            crate::debug_log::push("iptv", "ERROR", format!("Gagal baca manifest M3U8 ({final_url}): {e}"));
            AppError::ServiceUnavailable(format!("Gagal membaca manifest HLS: {e}"))
        })?;
        let text = String::from_utf8_lossy(&bytes);
        let rewritten = rewrite_m3u8_playlist(&text, &final_url, raw_token, channel_id);
        let first_lines: String = text
            .lines()
            .take(3)
            .map(str::trim)
            .collect::<Vec<_>>()
            .join(" | ");
        crate::debug_log::push(
            "iptv",
            "INFO",
            format!(
                "M3U8 OK HTTP {status} ct={ct} bytes={} lines={} url={final_url} head=[{first_lines}]",
                bytes.len(),
                rewritten.lines().count()
            ),
        );
        return Ok((
            StatusCode::OK,
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/vnd.apple.mpegurl"),
                ),
                (
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("no-cache, no-store"),
                ),
            ],
            rewritten,
        )
            .into_response());
    }

    // Peek the first chunk so extensionless HLS endpoints (e.g. `.../live?id=1` returning text/plain)
    // are still detected and rewritten cleanly without buffering video segments in memory.
    let mut upstream_stream = upstream.bytes_stream();
    let first_chunk = match upstream_stream.next().await {
        Some(Ok(chunk)) => chunk,
        Some(Err(e)) => {
            crate::debug_log::push("iptv", "ERROR", format!("Gagal baca chunk awal ({final_url}): {e}"));
            return Err(AppError::ServiceUnavailable(format!(
                "Gagal membaca stream IPTV: {e}"
            )));
        }
        None => Bytes::new(),
    };

    if looks_like_m3u8_bytes(&first_chunk) {
        let mut buf = Vec::with_capacity(first_chunk.len() + 4096);
        buf.extend_from_slice(&first_chunk);
        const MAX_MANIFEST_BYTES: usize = 2 * 1024 * 1024;
        while let Some(next) = upstream_stream.next().await {
            let chunk = next.map_err(|e| {
                AppError::ServiceUnavailable(format!("Gagal membaca manifest HLS: {e}"))
            })?;
            if buf.len() + chunk.len() > MAX_MANIFEST_BYTES {
                break;
            }
            buf.extend_from_slice(&chunk);
        }
        let text = String::from_utf8_lossy(&buf);
        let rewritten = rewrite_m3u8_playlist(&text, &final_url, raw_token, channel_id);
        crate::debug_log::push(
            "iptv",
            "INFO",
            format!(
                "Sniffed M3U8 OK HTTP {status} ct={ct} bytes={} url={final_url}",
                buf.len()
            ),
        );
        return Ok((
            StatusCode::OK,
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static("application/vnd.apple.mpegurl"),
                ),
                (
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("no-cache, no-store"),
                ),
            ],
            rewritten,
        )
            .into_response());
    }

    let combined = stream::once(async move { Ok::<Bytes, std::io::Error>(first_chunk) }).chain(
        upstream_stream.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e)),
    );
    let body = Body::from_stream(combined);

    let mut builder = Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-cache, no-store");
    if let Ok(hv) = HeaderValue::from_str(&ct) {
        builder = builder.header(header::CONTENT_TYPE, hv);
    }
    if let Some(cr) = content_range {
        builder = builder.header(header::CONTENT_RANGE, cr);
    }
    if let Some(cl) = content_length {
        builder = builder.header(header::CONTENT_LENGTH, cl);
    }

    Ok(builder.body(body).unwrap())
}

async fn mark_channel_status(pool: &sqlx::SqlitePool, channel_id: &str, status: &str) {
    let now = Utc::now().to_rfc3339();
    let _ = sqlx::query(
        "UPDATE iptv_channels SET status = ?, last_checked_at = ? WHERE id = ?",
    )
    .bind(status)
    .bind(&now)
    .bind(channel_id)
    .execute(pool)
    .await;
}

fn iptv_probe_client() -> &'static Client {
    static PROBE: OnceLock<Client> = OnceLock::new();
    PROBE.get_or_init(|| {
        Client::builder()
            .user_agent("Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36")
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(6))
            .danger_accept_invalid_certs(true)
            .redirect(reqwest::redirect::Policy::limited(6))
            .pool_max_idle_per_host(4)
            .build()
            .expect("failed to build IPTV probe HTTP client")
    })
}

async fn probe_single_channel(
    stream_url: &str,
    http_referrer: Option<&str>,
    http_user_agent: Option<&str>,
) -> bool {
    let Ok(parsed) = validate_public_stream_url(stream_url) else {
        return false;
    };
    let mut req = iptv_probe_client()
        .get(parsed)
        .header(header::ACCEPT, "*/*")
        .header(header::RANGE, "bytes=0-1023");

    if let Some(ua) = http_user_agent.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header(header::USER_AGENT, ua);
    }
    if let Some(ref_val) = http_referrer.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.header(header::REFERER, ref_val);
        if let Ok(ref_url) = Url::parse(ref_val) {
            let origin = ref_url.origin().ascii_serialization();
            if origin != "null" {
                req = req.header(header::ORIGIN, origin);
            }
        }
    }

    match req.send().await {
        Ok(resp) => {
            let st = resp.status();
            st.is_success() || st == StatusCode::PARTIAL_CONTENT
        }
        Err(_) => false,
    }
}

/// Authenticated clients (WebUI, Android ExoPlayer, macOS libmpv) report live playback health
/// so online/offline badges stay accurate across all devices automatically.
pub async fn report_channel_status(
    State(state): State<AppState>,
    _auth: AuthUser,
    Path(id): Path<String>,
    Json(body): Json<IptvStatusReportBody>,
) -> AppResult<Json<Value>> {
    let norm = match body.status.trim().to_ascii_lowercase().as_str() {
        "online" | "ok" | "live" => "online",
        "offline" | "dead" | "error" => "offline",
        _ => return Err(AppError::BadRequest("Status harus 'online' atau 'offline'".into())),
    };
    mark_channel_status(&state.pool, &id, norm).await;
    Ok(Json(json!({ "id": id, "status": norm })))
}

/// Shared lightweight batch health check (bounded concurrency, 4s connect / 6s total timeout — safe for 1 GB RAM STB).
pub async fn run_health_check_batch(
    pool: &sqlx::SqlitePool,
    library_id: Option<&str>,
    country: Option<&str>,
    category: Option<&str>,
    search: Option<&str>,
    limit: i64,
    concurrency: usize,
    source_label: &str,
) -> AppResult<IptvHealthCheckResponse> {
    let limit = limit.clamp(1, 250);
    let lib_filter = library_id.map(str::trim).filter(|s| !s.is_empty());
    let cat_filter = category
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all") && !s.eq_ignore_ascii_case("semua"));
    let country_filter = country
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all") && !s.eq_ignore_ascii_case("semua"))
        .map(|s| s.to_uppercase());
    let search_pattern = search
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
        "SELECT id, stream_url, http_referrer, http_user_agent FROM iptv_channels WHERE 1=1",
    );
    if let Some(lib_id) = lib_filter {
        qb.push(" AND library_id = ").push_bind(lib_id);
    }
    if let Some(cat) = cat_filter {
        qb.push(" AND LOWER(category) = ").push_bind(cat.to_lowercase());
    }
    if let Some(ref c) = country_filter {
        qb.push(" AND UPPER(country) = ").push_bind(c);
    }
    if let Some(ref pat) = search_pattern {
        qb.push(" AND (name LIKE ")
            .push_bind(pat)
            .push(" OR category LIKE ")
            .push_bind(pat)
            .push(" OR COALESCE(country, '') LIKE ")
            .push_bind(pat)
            .push(")");
    }
    qb.push(
        " ORDER BY CASE WHEN UPPER(COALESCE(country, '')) = 'ID' THEN 0 ELSE 1 END, \
         CASE WHEN last_checked_at IS NULL THEN 0 ELSE 1 END, \
         COALESCE(last_checked_at, '') ASC LIMIT ",
    )
    .push_bind(limit);

    let targets: Vec<(String, String, Option<String>, Option<String>)> =
        qb.build_query_as().fetch_all(pool).await?;

    let total = targets.len();
    if total == 0 {
        return Ok(IptvHealthCheckResponse {
            checked: 0,
            online: 0,
            offline: 0,
        });
    }

    let country_label = country_filter.as_deref().unwrap_or("ALL");
    crate::debug_log::push(
        "iptv",
        "INFO",
        format!(
            "[{source_label}] Mulai cek status {total} channel IPTV (country={country_label}, category={})",
            cat_filter.unwrap_or("ALL")
        ),
    );

    let results: Vec<(String, bool)> = stream::iter(targets)
        .map(|(id, url, ref_h, ua_h)| async move {
            let ok = probe_single_channel(&url, ref_h.as_deref(), ua_h.as_deref()).await;
            (id, ok)
        })
        .buffer_unordered(concurrency.clamp(2, 16))
        .collect()
        .await;

    let now = Utc::now().to_rfc3339();
    let mut online = 0usize;
    let mut offline = 0usize;

    let mut tx = pool.begin().await?;
    for (id, ok) in &results {
        let st = if *ok {
            online += 1;
            "online"
        } else {
            offline += 1;
            "offline"
        };
        sqlx::query("UPDATE iptv_channels SET status = ?, last_checked_at = ? WHERE id = ?")
            .bind(st)
            .bind(&now)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;

    let _ = crate::iptv::save_health_check_last_run(
        pool,
        &crate::iptv::IptvHealthCheckLastRun {
            checked_at: now,
            country: country_label.to_string(),
            checked: total,
            online,
            offline,
        },
    )
    .await;

    crate::debug_log::push(
        "iptv",
        "INFO",
        format!("[{source_label}] Cek status IPTV selesai: {total} dicek ({online} online, {offline} offline)"),
    );

    Ok(IptvHealthCheckResponse {
        checked: total,
        online,
        offline,
    })
}

/// Admin-triggered lightweight batch health check (up to 250 channels matching current filters).
pub async fn check_channels_status(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<IptvHealthCheckRequest>,
) -> AppResult<Json<IptvHealthCheckResponse>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden("Admin privileges required".into()));
    }
    let res = run_health_check_batch(
        &state.pool,
        req.library_id.as_deref(),
        req.country.as_deref(),
        req.category.as_deref(),
        req.search.as_deref(),
        req.limit.unwrap_or(200),
        12,
        "Manual",
    )
    .await?;
    Ok(Json(res))
}

pub async fn list_presets(
    _auth: AuthUser,
) -> AppResult<Json<Vec<crate::iptv::IptvPresetDto>>> {
    Ok(Json(crate::iptv::curated_public_presets()))
}

pub async fn get_health_check_config_route(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<crate::iptv::IptvHealthCheckConfigStatus>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden("Admin privileges required".into()));
    }
    let cfg = crate::iptv::get_health_check_config(&state.pool).await?;
    let last_run = crate::iptv::get_health_check_last_run(&state.pool).await?;
    Ok(Json(crate::iptv::IptvHealthCheckConfigStatus {
        enabled: cfg.enabled,
        country: cfg.country,
        interval_mins: cfg.interval_mins,
        max_channels: cfg.max_channels,
        last_run,
    }))
}

pub async fn update_health_check_config_route(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<crate::iptv::IptvHealthCheckConfig>,
) -> AppResult<Json<crate::iptv::IptvHealthCheckConfigStatus>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden("Admin privileges required".into()));
    }
    let saved = crate::iptv::save_health_check_config(&state.pool, req).await?;
    let last_run = crate::iptv::get_health_check_last_run(&state.pool).await?;
    crate::debug_log::push(
        "iptv",
        "INFO",
        format!(
            "Jadwal Auto Health-Check IPTV disimpan: enabled={}, country={}, tiap {} menit (maks {} ch)",
            saved.enabled,
            if saved.country.is_empty() { "ALL" } else { &saved.country },
            saved.interval_mins,
            saved.max_channels
        ),
    );
    Ok(Json(crate::iptv::IptvHealthCheckConfigStatus {
        enabled: saved.enabled,
        country: saved.country,
        interval_mins: saved.interval_mins,
        max_channels: saved.max_channels,
        last_run,
    }))
}

/// Admin endpoint to upload a local `.m3u` / `.m3u8` file directly from browser/app into persistent STB storage,
/// register it as an IPTV library, and scan it immediately.
pub async fn upload_m3u_playlist(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<UploadIptvM3uRequest>,
) -> AppResult<Json<Value>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden("Admin privileges required".into()));
    }
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest("Nama library IPTV tidak boleh kosong".into()));
    }
    if req.content.is_empty() {
        return Err(AppError::BadRequest("Isi file playlist .m3u kosong".into()));
    }
    if req.content.len() > 16 * 1024 * 1024 {
        return Err(AppError::BadRequest(
            "Ukuran file .m3u melebihi batas 16 MB".into(),
        ));
    }

    let preview = crate::iptv::parse_m3u_channels(&req.content);
    if preview.is_empty() {
        return Err(AppError::BadRequest(
            "File .m3u tidak mengandung channel stream http/https yang valid".into(),
        ));
    }

    let upload_dir = state.config.artwork_dir.join("iptv_playlists");
    tokio::fs::create_dir_all(&upload_dir)
        .await
        .map_err(|e| AppError::Internal(format!("Gagal membuat folder iptv_playlists: {e}")))?;

    let lib_id = uuid::Uuid::new_v4().to_string();
    let short_id = &lib_id[..8];
    let base_slug: String = req
        .filename
        .as_deref()
        .unwrap_or(name)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .take(40)
        .collect();
    let safe_slug = base_slug.trim_matches('_');
    let file_name = if safe_slug.is_empty() {
        format!("playlist_{short_id}.m3u")
    } else {
        format!("{safe_slug}_{short_id}.m3u")
    };
    let dest_path = upload_dir.join(file_name);
    tokio::fs::write(&dest_path, req.content.as_bytes())
        .await
        .map_err(|e| AppError::Internal(format!("Gagal menyimpan file .m3u: {e}")))?;

    let canonical = dest_path
        .canonicalize()
        .unwrap_or(dest_path)
        .to_string_lossy()
        .to_string();

    let now = Utc::now();
    sqlx::query(
        "INSERT INTO libraries (id, name, path, kind, created_at) VALUES (?, ?, ?, 'iptv', ?)",
    )
    .bind(&lib_id)
    .bind(name)
    .bind(&canonical)
    .bind(now.to_rfc3339())
    .execute(&state.pool)
    .await?;

    let (_, scan) =
        crate::iptv::check_and_scan_iptv_library(&state.pool, &lib_id, &canonical, true).await?;
    let library = LibraryDto {
        id: lib_id,
        name: name.to_string(),
        path: canonical,
        kind: LibraryKind::Iptv,
        item_count: scan.scanned_files as i64,
        created_at: now,
    };

    Ok(Json(json!({
        "library": library,
        "scan": scan,
    })))
}

/// Authenticated HLS/live stream proxy for WebUI browsers (avoids CORS blocks on public IPTV streams).
pub async fn proxy_channel_stream(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Response> {
    let _permit = iptv_proxy_semaphore().try_acquire().map_err(|_| {
        crate::debug_log::push("iptv", "WARN", "Batas 32 koneksi proxy IPTV tercapai");
        AppError::ServiceUnavailable("Batas maksimum koneksi proxy IPTV tercapai".into())
    })?;

    let row = sqlx::query_as::<_, (String, String, Option<String>, Option<String>)>(
        "SELECT name, stream_url, http_referrer, http_user_agent FROM iptv_channels WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((ch_name, stream_url, http_referrer, http_user_agent)) = row else {
        crate::debug_log::push("iptv", "WARN", format!("Channel tidak ditemukan: id={id}"));
        return Err(AppError::NotFound("IPTV channel not found".into()));
    };

    crate::debug_log::push(
        "iptv",
        "INFO",
        format!(
            "Play channel '{ch_name}' (id={id}) url={stream_url} ref={} ua={}",
            http_referrer.as_deref().unwrap_or("-"),
            http_user_agent.as_deref().map(|_| "custom").unwrap_or("default")
        ),
    );

    let res = proxy_http_stream(
        &stream_url,
        &auth.raw_token,
        &headers,
        Some(&id),
        http_referrer.as_deref(),
        http_user_agent.as_deref(),
    )
    .await;

    match &res {
        Ok(_) => mark_channel_status(&state.pool, &id, "online").await,
        Err(_) => mark_channel_status(&state.pool, &id, "offline").await,
    }

    res
}

pub async fn proxy_url(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Query(query): Query<IptvProxyQuery>,
) -> AppResult<Response> {
    let _permit = iptv_proxy_semaphore().try_acquire().map_err(|_| {
        crate::debug_log::push("iptv", "WARN", "Batas 32 koneksi proxy segmen IPTV tercapai");
        AppError::ServiceUnavailable("Batas maksimum koneksi proxy IPTV tercapai".into())
    })?;

    let (http_referrer, http_user_agent) = if let Some(ref ch_id) = query.ch {
        sqlx::query_as::<_, (Option<String>, Option<String>)>(
            "SELECT http_referrer, http_user_agent FROM iptv_channels WHERE id = ?",
        )
        .bind(ch_id)
        .fetch_optional(&state.pool)
        .await?
        .unwrap_or((None, None))
    } else {
        (None, None)
    };

    proxy_http_stream(
        &query.url,
        &auth.raw_token,
        &headers,
        query.ch.as_deref(),
        http_referrer.as_deref(),
        http_user_agent.as_deref(),
    )
    .await
}
