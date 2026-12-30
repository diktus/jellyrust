use std::time::Duration;

use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use futures_util::TryStreamExt;
use jellyrust_core::{IptvCategoryDto, IptvChannelDto, IptvChannelsResponse};
use reqwest::{Client, Url};
use serde::Deserialize;
use sqlx::{FromRow, QueryBuilder, Sqlite};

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

fn rewrite_m3u8_playlist(content: &str, base_url: &Url, token: &str) -> String {
    let mut out = String::with_capacity(content.len() + 512);
    let enc_tok = percent_encode_query(token);
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            out.push('\n');
            continue;
        }
        if trimmed.starts_with('#') {
            // Rewrite URI="..." attributes inside #EXT-X-KEY / #EXT-X-MEDIA / #EXT-X-MAP
            if let Some(uri_pos) = trimmed.find("URI=\"") {
                let val_start = uri_pos + 5;
                if let Some(val_end_rel) = trimmed[val_start..].find('"') {
                    let raw_uri = &trimmed[val_start..val_start + val_end_rel];
                    if let Ok(resolved) = base_url.join(raw_uri) {
                        let proxied = format!(
                            "/Iptv/Proxy?url={}&token={enc_tok}",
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
                "/Iptv/Proxy?url={}&token={enc_tok}\n",
                percent_encode_query(resolved.as_str()),
            ));
        } else {
            out.push_str(trimmed);
            out.push('\n');
        }
    }
    out
}

async fn proxy_http_stream(target_url: &str, raw_token: &str) -> AppResult<Response> {
    let parsed = validate_public_stream_url(target_url)?;
    let http = Client::builder()
        .user_agent("Mozilla/5.0 (compatible; JellyRust/0.1; IPTV)")
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| AppError::Internal(format!("HTTP proxy client error: {e}")))?;

    let upstream = http.get(parsed.clone()).send().await.map_err(|e| {
        AppError::ServiceUnavailable(format!("Stream IPTV tidak dapat dijangkau: {e}"))
    })?;

    let status = upstream.status();
    if !status.is_success() {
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

    let is_m3u8 = ct.to_ascii_lowercase().contains("mpegurl")
        || final_url.path().to_ascii_lowercase().ends_with(".m3u8")
        || final_url.path().to_ascii_lowercase().ends_with(".m3u");

    if is_m3u8 {
        let bytes = upstream.bytes().await.map_err(|e| {
            AppError::ServiceUnavailable(format!("Gagal membaca manifest HLS: {e}"))
        })?;
        let text = String::from_utf8_lossy(&bytes);
        let rewritten = rewrite_m3u8_playlist(&text, &final_url, raw_token);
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

    let byte_stream = upstream
        .bytes_stream()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e));
    let body = Body::from_stream(byte_stream);

    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CACHE_CONTROL, "no-cache, no-store");
    if let Ok(hv) = HeaderValue::from_str(&ct) {
        builder = builder.header(header::CONTENT_TYPE, hv);
    }

    Ok(builder.body(body).unwrap())
}

/// Authenticated HLS/live stream proxy for WebUI browsers (avoids CORS blocks on public IPTV streams).
pub async fn proxy_channel_stream(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    let _permit = state.stream_semaphore.try_acquire().map_err(|_| {
        AppError::ServiceUnavailable("Batas maksimum stream bersamaan tercapai".into())
    })?;

    let row = sqlx::query_as::<_, (String,)>(
        "SELECT stream_url FROM iptv_channels WHERE id = ?",
    )
    .bind(&id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((stream_url,)) = row else {
        return Err(AppError::NotFound("IPTV channel not found".into()));
    };

    proxy_http_stream(&stream_url, &auth.raw_token).await
}

pub async fn proxy_url(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(query): Query<IptvProxyQuery>,
) -> AppResult<Response> {
    let _permit = state.stream_semaphore.try_acquire().map_err(|_| {
        AppError::ServiceUnavailable("Batas maksimum stream bersamaan tercapai".into())
    })?;
    proxy_http_stream(&query.url, &auth.raw_token).await
}
