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
use jellyrust_core::{IptvCategoryDto, IptvChannelDto, IptvChannelsResponse};
use reqwest::{Client, Url};
use serde::Deserialize;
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
}

#[derive(Debug, Deserialize)]
pub struct IptvChannelsQuery {
    pub library_id: Option<String>,
    pub category: Option<String>,
    pub country: Option<String>,
    pub search: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct IptvProxyQuery {
    pub url: String,
    pub ch: Option<String>,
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
    updated_at: String,
}

impl From<ChannelRow> for IptvChannelDto {
    fn from(r: ChannelRow) -> Self {
        let updated_at = DateTime::parse_from_rfc3339(&r.updated_at)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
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
            updated_at,
        }
    }
}

async fn fetch_categories(
    state: &AppState,
    library_id: Option<&str>,
    country: Option<&str>,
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
    qb.push(" GROUP BY country ORDER BY cnt DESC, country ASC LIMIT 80");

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
    let cats = fetch_categories(&state, query.library_id.as_deref(), query.country.as_deref()).await?;
    Ok(Json(cats))
}

pub async fn list_channels(
    State(state): State<AppState>,
    _auth: AuthUser,
    Query(query): Query<IptvChannelsQuery>,
) -> AppResult<Json<IptvChannelsResponse>> {
    let limit = query.limit.unwrap_or(120).clamp(1, 500);
    let offset = query.offset.unwrap_or(0).max(0);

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

    // Fetch paginated channels (prefer Indonesia channels first when no filter/search is active)
    let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
        "SELECT id, library_id, name, stream_url, category, logo_url, tvg_id, country, language, updated_at FROM iptv_channels WHERE 1=1",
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
    qb.push(" ORDER BY CASE WHEN UPPER(COALESCE(country, '')) = 'ID' THEN 0 ELSE 1 END, name COLLATE NOCASE ASC LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);

    let rows: Vec<ChannelRow> = qb.build_query_as().fetch_all(&state.pool).await?;
    let channels: Vec<IptvChannelDto> = rows.into_iter().map(Into::into).collect();

    let categories = fetch_categories(&state, lib_filter, country_filter.as_deref()).await?;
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
        "SELECT id, library_id, name, stream_url, category, logo_url, tvg_id, country, language, updated_at FROM iptv_channels WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(&state.pool)
    .await?;

    let Some(row) = row else {
        return Err(AppError::NotFound("IPTV channel not found".into()));
    };
    Ok(Json(row.into()))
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

    proxy_http_stream(
        &stream_url,
        &auth.raw_token,
        &headers,
        Some(&id),
        http_referrer.as_deref(),
        http_user_agent.as_deref(),
    )
    .await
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
