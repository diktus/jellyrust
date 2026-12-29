use std::path::{Path, PathBuf};

use axum::{
    extract::{Path as AxumPath, Query, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::Utc;
use reqwest::RequestBuilder;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    media::artwork::{strip_html_tags, upscale_itunes_artwork},
    scanner::episode::clean_search_title,
    state::AppState,
};

const TMDB_META_KEY: &str = "tmdb_config_json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TmdbStoredConfig {
    pub api_key: String,
    #[serde(default = "default_lang")]
    pub language: String,
}

fn default_lang() -> String {
    "id-ID".to_string()
}

#[derive(Debug, Serialize)]
pub struct TmdbStatusDto {
    pub configured: bool,
    pub source: String,
    pub language: String,
    pub key_preview: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ConfigureTmdbRequest {
    pub api_key: String,
    pub language: Option<String>,
    #[serde(default = "default_true")]
    pub verify: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
pub struct MetadataSearchQuery {
    pub query: String,
    pub year: Option<String>,
    /// `movie` or `tv`
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetadataCandidateDto {
    pub provider: String,
    pub external_id: String,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<String>,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub rating: Option<f64>,
    pub media_type: String,
}

#[derive(Debug, Serialize)]
pub struct MetadataSearchResponse {
    pub tmdb_configured: bool,
    pub results: Vec<MetadataCandidateDto>,
}

#[derive(Debug, Deserialize)]
pub struct IdentifyMetadataRequest {
    pub provider: String,
    pub external_id: Option<String>,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<String>,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub rating: Option<f64>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default = "default_true")]
    pub save_nfo: bool,
}

#[derive(Debug, Deserialize)]
pub struct ManualMetadataUpdateRequest {
    pub title: Option<String>,
    pub overview: Option<String>,
    pub year: Option<String>,
    pub poster_url: Option<String>,
    pub rating: Option<f64>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default = "default_true")]
    pub save_nfo: bool,
}

#[derive(Debug, Serialize)]
pub struct MetadataUpdateResponse {
    pub updated: bool,
    pub id: String,
    pub title: String,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    pub poster_cached_locally: bool,
    pub nfo_cached_locally: bool,
    pub nfo_download_url: String,
    pub nfo_xml: String,
}

#[derive(Debug, Deserialize)]
struct TmdbSearchEnvelope {
    #[serde(default)]
    results: Vec<TmdbSearchItem>,
}

#[derive(Debug, Deserialize)]
struct TmdbSearchItem {
    id: i64,
    title: Option<String>,
    name: Option<String>,
    original_title: Option<String>,
    original_name: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    overview: Option<String>,
    poster_path: Option<String>,
    vote_average: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct TmdbDetailItem {
    title: Option<String>,
    name: Option<String>,
    original_title: Option<String>,
    original_name: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    overview: Option<String>,
    tagline: Option<String>,
    poster_path: Option<String>,
    vote_average: Option<f64>,
    imdb_id: Option<String>,
    #[serde(default)]
    genres: Vec<TmdbGenre>,
}

#[derive(Debug, Deserialize)]
struct TmdbGenre {
    name: String,
}

#[derive(Debug, Deserialize)]
struct ITunesEnvelope {
    #[serde(default)]
    results: Vec<ITunesMovieItem>,
}

#[derive(Debug, Deserialize)]
struct ITunesMovieItem {
    #[serde(rename = "trackId")]
    track_id: Option<i64>,
    #[serde(rename = "trackName")]
    track_name: Option<String>,
    #[serde(rename = "releaseDate")]
    release_date: Option<String>,
    #[serde(rename = "artworkUrl100")]
    artwork_url_100: Option<String>,
    #[serde(rename = "longDescription")]
    long_description: Option<String>,
    #[serde(rename = "shortDescription")]
    short_description: Option<String>,
    #[serde(rename = "primaryGenreName")]
    primary_genre_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TvMazeSearchRow {
    show: TvMazeShowEntry,
}

#[derive(Debug, Deserialize)]
struct TvMazeShowEntry {
    id: i64,
    name: String,
    premiered: Option<String>,
    summary: Option<String>,
    image: Option<TvMazeImageEntry>,
    rating: Option<TvMazeRating>,
}

#[derive(Debug, Deserialize)]
struct TvMazeImageEntry {
    original: Option<String>,
    medium: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TvMazeRating {
    average: Option<f64>,
}

fn mask_key(key: &str) -> String {
    let trimmed = key.trim();
    if trimmed.len() <= 8 {
        return "********".into();
    }
    format!("{}...{}", &trimmed[..4], &trimmed[trimmed.len() - 4..])
}

/// Applies either a TMDB v4 Bearer JWT token (`eyJ...`) or a standard v3 `api_key` query param.
fn apply_tmdb_auth(req: RequestBuilder, api_key: &str) -> RequestBuilder {
    let trimmed = api_key.trim();
    if trimmed.starts_with("eyJ") && trimmed.contains('.') {
        req.bearer_auth(trimmed)
    } else {
        req.query(&[("api_key", trimmed)])
    }
}

async fn load_tmdb_config(state: &AppState) -> AppResult<(Option<TmdbStoredConfig>, &'static str)> {
    if let Some((raw,)) =
        sqlx::query_as::<_, (String,)>("SELECT value FROM server_meta WHERE key = ?")
            .bind(TMDB_META_KEY)
            .fetch_optional(&state.pool)
            .await?
    {
        if let Ok(cfg) = serde_json::from_str::<TmdbStoredConfig>(&raw) {
            if !cfg.api_key.trim().is_empty() {
                return Ok((Some(cfg), "db"));
            }
        }
    }

    if let Some(env_key) = state.config.tmdb_api_key.as_deref() {
        if !env_key.trim().is_empty() {
            return Ok((
                Some(TmdbStoredConfig {
                    api_key: env_key.trim().to_string(),
                    language: default_lang(),
                }),
                "env",
            ));
        }
    }

    Ok((None, "none"))
}

pub fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub struct NfoMetadata<'a> {
    pub is_tv: bool,
    pub title: &'a str,
    pub original_title: Option<&'a str>,
    pub year: Option<&'a str>,
    pub rating: Option<f64>,
    pub tagline: Option<&'a str>,
    pub overview: Option<&'a str>,
    pub tmdb_id: Option<&'a str>,
    pub imdb_id: Option<&'a str>,
    pub poster_url: Option<&'a str>,
    pub genres: &'a [String],
}

/// Builds a standard Kodi / Jellyfin / Emby compatible `.nfo` XML document.
pub fn build_nfo_xml(meta: &NfoMetadata<'_>) -> String {
    let root = if meta.is_tv { "tvshow" } else { "movie" };
    let mut xml = String::with_capacity(512);
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    xml.push_str(&format!("<{root}>\n"));
    xml.push_str(&format!("  <title>{}</title>\n", xml_escape(meta.title)));
    if let Some(orig) = meta.original_title.filter(|s| !s.trim().is_empty()) {
        xml.push_str(&format!(
            "  <originaltitle>{}</originaltitle>\n",
            xml_escape(orig)
        ));
    }
    if let Some(y) = meta.year.filter(|s| !s.trim().is_empty()) {
        xml.push_str(&format!("  <year>{}</year>\n", xml_escape(y)));
    }
    if let Some(r) = meta.rating.filter(|v| *v > 0.0) {
        xml.push_str(&format!("  <rating>{r:.1}</rating>\n"));
    }
    if let Some(tag) = meta.tagline.filter(|s| !s.trim().is_empty()) {
        xml.push_str(&format!("  <tagline>{}</tagline>\n", xml_escape(tag)));
    }
    if let Some(plot) = meta.overview.filter(|s| !s.trim().is_empty()) {
        let escaped = xml_escape(plot);
        xml.push_str(&format!("  <outline>{escaped}</outline>\n"));
        xml.push_str(&format!("  <plot>{escaped}</plot>\n"));
    }
    if let Some(tid) = meta.tmdb_id.filter(|s| !s.trim().is_empty()) {
        let escaped = xml_escape(tid);
        xml.push_str(&format!("  <tmdbid>{escaped}</tmdbid>\n"));
        xml.push_str(&format!(
            "  <uniqueid type=\"tmdb\" default=\"true\">{escaped}</uniqueid>\n"
        ));
    }
    if let Some(iid) = meta.imdb_id.filter(|s| !s.trim().is_empty()) {
        let escaped = xml_escape(iid);
        xml.push_str(&format!("  <imdbid>{escaped}</imdbid>\n"));
        xml.push_str(&format!(
            "  <uniqueid type=\"imdb\">{escaped}</uniqueid>\n"
        ));
    }
    for g in meta.genres {
        if !g.trim().is_empty() {
            xml.push_str(&format!("  <genre>{}</genre>\n", xml_escape(g.trim())));
        }
    }
    if let Some(poster) = meta.poster_url.filter(|s| !s.trim().is_empty()) {
        xml.push_str(&format!(
            "  <thumb aspect=\"poster\">{}</thumb>\n",
            xml_escape(poster)
        ));
    }
    xml.push_str(&format!("</{root}>\n"));
    xml
}

fn nfo_cache_path(artwork_dir: &Path, kind_prefix: &str, id: &str) -> PathBuf {
    artwork_dir.join("nfo").join(format!("{kind_prefix}_{id}.nfo"))
}

async fn save_nfo_cache(
    artwork_dir: &Path,
    kind_prefix: &str,
    id: &str,
    xml: &str,
) -> bool {
    let dir = artwork_dir.join("nfo");
    if tokio::fs::create_dir_all(&dir).await.is_err() {
        return false;
    }
    let path = nfo_cache_path(artwork_dir, kind_prefix, id);
    tokio::fs::write(path, xml.as_bytes()).await.is_ok()
}

fn sanitize_download_filename(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            _ => c,
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "metadata.nfo".into()
    } else {
        format!("{collapsed}.nfo")
    }
}

pub async fn get_tmdb_status(
    State(state): State<AppState>,
    _auth: AuthUser,
) -> AppResult<Json<TmdbStatusDto>> {
    let (cfg, source) = load_tmdb_config(&state).await?;
    Ok(Json(TmdbStatusDto {
        configured: cfg.is_some(),
        source: source.to_string(),
        language: cfg
            .as_ref()
            .map(|c| c.language.clone())
            .unwrap_or_else(default_lang),
        key_preview: cfg.as_ref().map(|c| mask_key(&c.api_key)),
    }))
}

pub async fn configure_tmdb(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<ConfigureTmdbRequest>,
) -> AppResult<Json<TmdbStatusDto>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can configure TMDB".into(),
        ));
    }

    let api_key = req.api_key.trim().to_string();
    if api_key.is_empty() {
        return Err(AppError::BadRequest("TMDB API Key tidak boleh kosong".into()));
    }
    let language = req
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("id-ID")
        .to_string();

    if req.verify {
        let http = state.gdrive.http();
        let resp = apply_tmdb_auth(
            http.get("https://api.themoviedb.org/3/configuration"),
            &api_key,
        )
        .send()
        .await
        .map_err(|e| AppError::ServiceUnavailable(format!("Gagal menghubungi TMDB: {e}")))?;

        if !resp.status().is_success() {
            return Err(AppError::BadRequest(format!(
                "TMDB API Key tidak valid (HTTP {}). Pastikan memakai API Key v3 atau Read Access Token v4 dari themoviedb.org.",
                resp.status()
            )));
        }
    }

    let stored = TmdbStoredConfig {
        api_key: api_key.clone(),
        language: language.clone(),
    };
    let serialized = serde_json::to_string(&stored)
        .map_err(|e| AppError::Internal(format!("Failed serializing TMDB config: {e}")))?;

    sqlx::query(
        r#"
        INSERT INTO server_meta (key, value) VALUES (?, ?)
        ON CONFLICT(key) DO UPDATE SET value = excluded.value
        "#,
    )
    .bind(TMDB_META_KEY)
    .bind(&serialized)
    .execute(&state.pool)
    .await?;

    Ok(Json(TmdbStatusDto {
        configured: true,
        source: "db".into(),
        language,
        key_preview: Some(mask_key(&api_key)),
    }))
}

pub async fn disconnect_tmdb(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<TmdbStatusDto>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can remove TMDB config".into(),
        ));
    }
    sqlx::query("DELETE FROM server_meta WHERE key = ?")
        .bind(TMDB_META_KEY)
        .execute(&state.pool)
        .await?;
    get_tmdb_status(State(state), auth).await
}

async fn search_tmdb(
    http: &reqwest::Client,
    cfg: &TmdbStoredConfig,
    query: &str,
    year: Option<&str>,
    is_tv: bool,
) -> Vec<MetadataCandidateDto> {
    let endpoint = if is_tv {
        "https://api.themoviedb.org/3/search/tv"
    } else {
        "https://api.themoviedb.org/3/search/movie"
    };

    let mut req = apply_tmdb_auth(http.get(endpoint), &cfg.api_key).query(&[
        ("query", query),
        ("language", cfg.language.as_str()),
        ("include_adult", "false"),
    ]);

    if let Some(y) = year.map(str::trim).filter(|s| s.len() == 4) {
        if is_tv {
            req = req.query(&[("first_air_date_year", y)]);
        } else {
            req = req.query(&[("year", y)]);
        }
    }

    let Ok(resp) = req.send().await else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(parsed) = resp.json::<TmdbSearchEnvelope>().await else {
        return Vec::new();
    };

    parsed
        .results
        .into_iter()
        .take(12)
        .map(|item| {
            let title = item
                .title
                .or(item.name)
                .unwrap_or_else(|| query.to_string());
            let original_title = item.original_title.or(item.original_name);
            let date = item.release_date.or(item.first_air_date);
            let year_str = date
                .as_deref()
                .and_then(|d| d.get(0..4))
                .map(|s| s.to_string());
            let poster_url = item
                .poster_path
                .map(|p| format!("https://image.tmdb.org/t/p/w500{p}"));
            MetadataCandidateDto {
                provider: "tmdb".into(),
                external_id: item.id.to_string(),
                title,
                original_title,
                year: year_str,
                overview: item.overview.filter(|s| !s.trim().is_empty()),
                poster_url,
                rating: item.vote_average,
                media_type: if is_tv { "tv" } else { "movie" }.into(),
            }
        })
        .collect()
}

async fn fetch_tmdb_detail(
    http: &reqwest::Client,
    cfg: &TmdbStoredConfig,
    external_id: &str,
    is_tv: bool,
) -> Option<TmdbDetailItem> {
    let kind = if is_tv { "tv" } else { "movie" };
    let url = format!("https://api.themoviedb.org/3/{kind}/{external_id}");
    let resp = apply_tmdb_auth(http.get(&url), &cfg.api_key)
        .query(&[("language", cfg.language.as_str())])
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let mut detail: TmdbDetailItem = resp.json().await.ok()?;

    // Fallback to English plot/tagline if Indonesian translation on TMDB is blank.
    if detail
        .overview
        .as_deref()
        .map(|s| s.trim().is_empty())
        .unwrap_or(true)
        && cfg.language != "en-US"
    {
        if let Ok(en_resp) = apply_tmdb_auth(http.get(&url), &cfg.api_key)
            .query(&[("language", "en-US")])
            .send()
            .await
        {
            if let Ok(en_detail) = en_resp.json::<TmdbDetailItem>().await {
                if en_detail
                    .overview
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false)
                {
                    detail.overview = en_detail.overview;
                }
                if detail.poster_path.is_none() {
                    detail.poster_path = en_detail.poster_path;
                }
                if detail.genres.is_empty() {
                    detail.genres = en_detail.genres;
                }
            }
        }
    }

    Some(detail)
}

async fn search_itunes_movies(http: &reqwest::Client, query: &str) -> Vec<MetadataCandidateDto> {
    let Ok(resp) = http
        .get("https://itunes.apple.com/search")
        .query(&[("term", query), ("media", "movie"), ("limit", "8")])
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(parsed) = resp.json::<ITunesEnvelope>().await else {
        return Vec::new();
    };

    parsed
        .results
        .into_iter()
        .filter_map(|item| {
            let title = item.track_name?;
            let poster = item.artwork_url_100.map(|u| upscale_itunes_artwork(&u));
            let year = item
                .release_date
                .as_deref()
                .and_then(|d| d.get(0..4))
                .map(|s| s.to_string());
            let overview = item
                .long_description
                .or(item.short_description)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| item.primary_genre_name.map(|g| format!("Genre: {g}")));
            Some(MetadataCandidateDto {
                provider: "itunes".into(),
                external_id: item.track_id.unwrap_or_default().to_string(),
                title,
                original_title: None,
                year,
                overview,
                poster_url: poster,
                rating: None,
                media_type: "movie".into(),
            })
        })
        .collect()
}

async fn search_tvmaze_shows(http: &reqwest::Client, query: &str) -> Vec<MetadataCandidateDto> {
    let Ok(resp) = http
        .get("https://api.tvmaze.com/search/shows")
        .query(&[("q", query)])
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(rows) = resp.json::<Vec<TvMazeSearchRow>>().await else {
        return Vec::new();
    };

    rows.into_iter()
        .take(10)
        .map(|row| {
            let s = row.show;
            let year = s
                .premiered
                .as_deref()
                .and_then(|d| d.get(0..4))
                .map(|y| y.to_string());
            let poster = s.image.and_then(|i| i.original.or(i.medium));
            let overview = s
                .summary
                .as_deref()
                .map(strip_html_tags)
                .filter(|t| !t.is_empty());
            MetadataCandidateDto {
                provider: "tvmaze".into(),
                external_id: s.id.to_string(),
                title: s.name,
                original_title: None,
                year,
                overview,
                poster_url: poster,
                rating: s.rating.and_then(|r| r.average),
                media_type: "tv".into(),
            }
        })
        .collect()
}

pub async fn search_metadata(
    State(state): State<AppState>,
    _auth: AuthUser,
    Query(params): Query<MetadataSearchQuery>,
) -> AppResult<Json<MetadataSearchResponse>> {
    let cleaned = clean_search_title(&params.query);
    let query = if cleaned.is_empty() {
        params.query.trim().to_string()
    } else {
        cleaned
    };
    if query.is_empty() {
        return Err(AppError::BadRequest("Query pencarian judul tidak boleh kosong".into()));
    }

    let is_tv = matches!(
        params.kind.as_deref().map(str::to_lowercase).as_deref(),
        Some("tv" | "show" | "series" | "episode")
    );

    let (tmdb_cfg, _) = load_tmdb_config(&state).await?;
    let tmdb_configured = tmdb_cfg.is_some();
    let http = state.gdrive.http();

    let mut results = Vec::new();
    if let Some(cfg) = &tmdb_cfg {
        results = search_tmdb(http, cfg, &query, params.year.as_deref(), is_tv).await;
        // If year filter returned empty, retry without year filter for convenience.
        if results.is_empty() && params.year.is_some() {
            results = search_tmdb(http, cfg, &query, None, is_tv).await;
        }
    }

    // Public fallback (iTunes Movies / TVMaze) when TMDB is not configured or returned no hits.
    if results.is_empty() {
        results = if is_tv {
            search_tvmaze_shows(http, &query).await
        } else {
            search_itunes_movies(http, &query).await
        };
    }

    Ok(Json(MetadataSearchResponse {
        tmdb_configured,
        results,
    }))
}

async fn apply_item_metadata(
    state: &AppState,
    item_id: &str,
    title: String,
    original_title: Option<String>,
    year: Option<String>,
    overview: Option<String>,
    tagline: Option<String>,
    poster_url: Option<String>,
    rating: Option<f64>,
    tmdb_id: Option<String>,
    imdb_id: Option<String>,
    genres: Vec<String>,
    save_nfo: bool,
) -> AppResult<MetadataUpdateResponse> {
    let existing = sqlx::query_as::<_, (String, Option<String>, Option<String>)>(
        "SELECT title, overview, remote_poster_url FROM media_items WHERE id = ?",
    )
    .bind(item_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((cur_title, cur_overview, cur_remote)) = existing else {
        return Err(AppError::NotFound("Media item not found".into()));
    };

    let final_title = if title.trim().is_empty() {
        cur_title
    } else {
        title.trim().to_string()
    };
    let final_overview = overview
        .filter(|s| !s.trim().is_empty())
        .or(cur_overview);
    let final_remote_poster = poster_url
        .filter(|s| !s.trim().is_empty())
        .or(cur_remote);

    let mut local_poster_path: Option<String> = None;
    if let Some(url) = &final_remote_poster {
        if url.starts_with("http://") || url.starts_with("https://") {
            if let Some(cached) = state
                .artwork
                .download_to_cache(&format!("item_{item_id}_metadata"), url)
                .await
            {
                local_poster_path = Some(cached.to_string_lossy().to_string());
            }
        }
    }

    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    sqlx::query(
        r#"
        UPDATE media_items
        SET title = ?,
            overview = COALESCE(?, overview),
            poster_path = COALESCE(?, poster_path),
            remote_poster_url = COALESCE(?, remote_poster_url),
            updated_at = ?
        WHERE id = ?
        "#,
    )
    .bind(&final_title)
    .bind(&final_overview)
    .bind(&local_poster_path)
    .bind(&final_remote_poster)
    .bind(&now)
    .bind(item_id)
    .execute(&state.pool)
    .await?;

    let nfo_xml = build_nfo_xml(&NfoMetadata {
        is_tv: false,
        title: &final_title,
        original_title: original_title.as_deref(),
        year: year.as_deref(),
        rating,
        tagline: tagline.as_deref(),
        overview: final_overview.as_deref(),
        tmdb_id: tmdb_id.as_deref(),
        imdb_id: imdb_id.as_deref(),
        poster_url: final_remote_poster.as_deref(),
        genres: &genres,
    });

    let nfo_cached = if save_nfo {
        save_nfo_cache(&state.config.artwork_dir, "item", item_id, &nfo_xml).await
    } else {
        false
    };

    Ok(MetadataUpdateResponse {
        updated: true,
        id: item_id.to_string(),
        title: final_title,
        overview: final_overview,
        poster_url: Some(format!("/Items/{item_id}/Images/Primary?v={}", now_dt.timestamp())),
        poster_cached_locally: local_poster_path.is_some(),
        nfo_cached_locally: nfo_cached,
        nfo_download_url: format!("/Items/{item_id}/Metadata/Nfo"),
        nfo_xml,
    })
}

async fn apply_series_metadata(
    state: &AppState,
    series_id: &str,
    title: String,
    original_title: Option<String>,
    year: Option<String>,
    overview: Option<String>,
    tagline: Option<String>,
    poster_url: Option<String>,
    rating: Option<f64>,
    tmdb_id: Option<String>,
    imdb_id: Option<String>,
    genres: Vec<String>,
    save_nfo: bool,
) -> AppResult<MetadataUpdateResponse> {
    let existing = sqlx::query_as::<_, (String, Option<String>, Option<String>)>(
        "SELECT name, overview, remote_poster_url FROM series WHERE id = ?",
    )
    .bind(series_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((cur_name, cur_overview, cur_remote)) = existing else {
        return Err(AppError::NotFound("Series not found".into()));
    };

    let final_title = if title.trim().is_empty() {
        cur_name
    } else {
        title.trim().to_string()
    };
    let final_overview = overview
        .filter(|s| !s.trim().is_empty())
        .or(cur_overview);
    let final_remote_poster = poster_url
        .filter(|s| !s.trim().is_empty())
        .or(cur_remote);

    let mut local_poster_path: Option<String> = None;
    if let Some(url) = &final_remote_poster {
        if url.starts_with("http://") || url.starts_with("https://") {
            if let Some(cached) = state
                .artwork
                .download_to_cache(&format!("series_{series_id}_metadata"), url)
                .await
            {
                local_poster_path = Some(cached.to_string_lossy().to_string());
            }
        }
    }

    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    sqlx::query(
        r#"
        UPDATE series
        SET name = ?,
            overview = COALESCE(?, overview),
            poster_path = COALESCE(?, poster_path),
            remote_poster_url = COALESCE(?, remote_poster_url),
            updated_at = ?
        WHERE id = ?
        "#,
    )
    .bind(&final_title)
    .bind(&final_overview)
    .bind(&local_poster_path)
    .bind(&final_remote_poster)
    .bind(&now)
    .bind(series_id)
    .execute(&state.pool)
    .await?;

    // Keep child episodes' series_name synchronized
    sqlx::query("UPDATE media_items SET series_name = ? WHERE series_id = ?")
        .bind(&final_title)
        .bind(series_id)
        .execute(&state.pool)
        .await?;

    let nfo_xml = build_nfo_xml(&NfoMetadata {
        is_tv: true,
        title: &final_title,
        original_title: original_title.as_deref(),
        year: year.as_deref(),
        rating,
        tagline: tagline.as_deref(),
        overview: final_overview.as_deref(),
        tmdb_id: tmdb_id.as_deref(),
        imdb_id: imdb_id.as_deref(),
        poster_url: final_remote_poster.as_deref(),
        genres: &genres,
    });

    let nfo_cached = if save_nfo {
        save_nfo_cache(&state.config.artwork_dir, "series", series_id, &nfo_xml).await
    } else {
        false
    };

    Ok(MetadataUpdateResponse {
        updated: true,
        id: series_id.to_string(),
        title: final_title,
        overview: final_overview,
        poster_url: Some(format!("/Shows/{series_id}/Images/Primary?v={}", now_dt.timestamp())),
        poster_cached_locally: local_poster_path.is_some(),
        nfo_cached_locally: nfo_cached,
        nfo_download_url: format!("/Shows/{series_id}/Metadata/Nfo"),
        nfo_xml,
    })
}

pub async fn identify_item_metadata(
    State(state): State<AppState>,
    auth: AuthUser,
    AxumPath(item_id): AxumPath<String>,
    Json(req): Json<IdentifyMetadataRequest>,
) -> AppResult<Json<MetadataUpdateResponse>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can update metadata".into(),
        ));
    }

    let mut title = req.title;
    let mut original_title = req.original_title;
    let mut year = req.year;
    let mut overview = req.overview;
    let mut tagline = None;
    let mut poster_url = req.poster_url;
    let mut rating = req.rating;
    let mut tmdb_id = None;
    let mut imdb_id = None;
    let mut genres = req.genres;

    if req.provider.eq_ignore_ascii_case("tmdb") {
        if let Some(ext_id) = req.external_id.as_deref().filter(|s| !s.trim().is_empty()) {
            tmdb_id = Some(ext_id.to_string());
            if let (Some(cfg), _) = load_tmdb_config(&state).await? {
                if let Some(detail) = fetch_tmdb_detail(state.gdrive.http(), &cfg, ext_id, false).await
                {
                    let base_title = detail.title.or(detail.name).unwrap_or(title);
                    let detail_year = detail
                        .release_date
                        .as_deref()
                        .and_then(|d| d.get(0..4))
                        .map(|s| s.to_string())
                        .or(year);
                    title = match &detail_year {
                        Some(y) if !base_title.contains(y) => format!("{base_title} ({y})"),
                        _ => base_title,
                    };
                    year = detail_year;
                    original_title = detail.original_title.or(detail.original_name).or(original_title);
                    overview = detail.overview.filter(|s| !s.trim().is_empty()).or(overview);
                    tagline = detail.tagline.filter(|s| !s.trim().is_empty());
                    if let Some(pp) = detail.poster_path {
                        poster_url = Some(format!("https://image.tmdb.org/t/p/w500{pp}"));
                    }
                    rating = detail.vote_average.or(rating);
                    imdb_id = detail.imdb_id;
                    if !detail.genres.is_empty() {
                        genres = detail.genres.into_iter().map(|g| g.name).collect();
                    }
                }
            }
        }
    } else if let Some(y) = &year {
        if !title.contains(y) {
            title = format!("{title} ({y})");
        }
    }

    let res = apply_item_metadata(
        &state,
        &item_id,
        title,
        original_title,
        year,
        overview,
        tagline,
        poster_url,
        rating,
        tmdb_id,
        imdb_id,
        genres,
        req.save_nfo,
    )
    .await?;

    Ok(Json(res))
}

pub async fn update_item_metadata_manual(
    State(state): State<AppState>,
    auth: AuthUser,
    AxumPath(item_id): AxumPath<String>,
    Json(req): Json<ManualMetadataUpdateRequest>,
) -> AppResult<Json<MetadataUpdateResponse>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can edit metadata".into(),
        ));
    }
    let res = apply_item_metadata(
        &state,
        &item_id,
        req.title.unwrap_or_default(),
        None,
        req.year,
        req.overview,
        None,
        req.poster_url,
        req.rating,
        None,
        None,
        req.genres,
        req.save_nfo,
    )
    .await?;
    Ok(Json(res))
}

pub async fn identify_series_metadata(
    State(state): State<AppState>,
    auth: AuthUser,
    AxumPath(series_id): AxumPath<String>,
    Json(req): Json<IdentifyMetadataRequest>,
) -> AppResult<Json<MetadataUpdateResponse>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can update series metadata".into(),
        ));
    }

    let mut title = req.title;
    let mut original_title = req.original_title;
    let mut year = req.year;
    let mut overview = req.overview;
    let mut tagline = None;
    let mut poster_url = req.poster_url;
    let mut rating = req.rating;
    let mut tmdb_id = None;
    let mut genres = req.genres;

    if req.provider.eq_ignore_ascii_case("tmdb") {
        if let Some(ext_id) = req.external_id.as_deref().filter(|s| !s.trim().is_empty()) {
            tmdb_id = Some(ext_id.to_string());
            if let (Some(cfg), _) = load_tmdb_config(&state).await? {
                if let Some(detail) = fetch_tmdb_detail(state.gdrive.http(), &cfg, ext_id, true).await
                {
                    title = detail.name.or(detail.title).unwrap_or(title);
                    year = detail
                        .first_air_date
                        .as_deref()
                        .and_then(|d| d.get(0..4))
                        .map(|s| s.to_string())
                        .or(year);
                    original_title = detail.original_name.or(detail.original_title).or(original_title);
                    overview = detail.overview.filter(|s| !s.trim().is_empty()).or(overview);
                    tagline = detail.tagline.filter(|s| !s.trim().is_empty());
                    if let Some(pp) = detail.poster_path {
                        poster_url = Some(format!("https://image.tmdb.org/t/p/w500{pp}"));
                    }
                    rating = detail.vote_average.or(rating);
                    if !detail.genres.is_empty() {
                        genres = detail.genres.into_iter().map(|g| g.name).collect();
                    }
                }
            }
        }
    }

    let res = apply_series_metadata(
        &state,
        &series_id,
        title,
        original_title,
        year,
        overview,
        tagline,
        poster_url,
        rating,
        tmdb_id,
        None,
        genres,
        req.save_nfo,
    )
    .await?;

    Ok(Json(res))
}

pub async fn update_series_metadata_manual(
    State(state): State<AppState>,
    auth: AuthUser,
    AxumPath(series_id): AxumPath<String>,
    Json(req): Json<ManualMetadataUpdateRequest>,
) -> AppResult<Json<MetadataUpdateResponse>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can edit series metadata".into(),
        ));
    }
    let res = apply_series_metadata(
        &state,
        &series_id,
        req.title.unwrap_or_default(),
        None,
        req.year,
        req.overview,
        None,
        req.poster_url,
        req.rating,
        None,
        None,
        req.genres,
        req.save_nfo,
    )
    .await?;
    Ok(Json(res))
}

async fn serve_nfo_download(
    pool: &SqlitePool,
    artwork_dir: &Path,
    is_tv: bool,
    id: &str,
) -> AppResult<Response> {
    let (title, overview, remote_poster) = if is_tv {
        let row = sqlx::query_as::<_, (String, Option<String>, Option<String>)>(
            "SELECT name, overview, remote_poster_url FROM series WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?;
        row.ok_or_else(|| AppError::NotFound("Series not found".into()))?
    } else {
        let row = sqlx::query_as::<_, (String, Option<String>, Option<String>)>(
            "SELECT title, overview, remote_poster_url FROM media_items WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?;
        row.ok_or_else(|| AppError::NotFound("Media item not found".into()))?
    };

    let prefix = if is_tv { "series" } else { "item" };
    let cached_path = nfo_cache_path(artwork_dir, prefix, id);
    let xml = if let Ok(existing) = tokio::fs::read_to_string(&cached_path).await {
        existing
    } else {
        let generated = build_nfo_xml(&NfoMetadata {
            is_tv,
            title: &title,
            original_title: None,
            year: None,
            rating: None,
            tagline: None,
            overview: overview.as_deref(),
            tmdb_id: None,
            imdb_id: None,
            poster_url: remote_poster.as_deref(),
            genres: &[],
        });
        let _ = save_nfo_cache(artwork_dir, prefix, id, &generated).await;
        generated
    };

    let filename = sanitize_download_filename(&title);
    let disp = format!("attachment; filename=\"{filename}\"");
    let disp_header = HeaderValue::from_str(&disp)
        .unwrap_or_else(|_| HeaderValue::from_static("attachment; filename=\"metadata.nfo\""));

    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/xml; charset=utf-8"),
            ),
            (header::CONTENT_DISPOSITION, disp_header),
        ],
        xml,
    )
        .into_response())
}

pub async fn download_item_nfo(
    State(state): State<AppState>,
    _auth: AuthUser,
    AxumPath(item_id): AxumPath<String>,
) -> AppResult<Response> {
    serve_nfo_download(&state.pool, &state.config.artwork_dir, false, &item_id).await
}

pub async fn download_series_nfo(
    State(state): State<AppState>,
    _auth: AuthUser,
    AxumPath(series_id): AxumPath<String>,
) -> AppResult<Response> {
    serve_nfo_download(&state.pool, &state.config.artwork_dir, true, &series_id).await
}

#[cfg(test)]
mod tests {
    use super::{build_nfo_xml, NfoMetadata};

    #[test]
    fn builds_valid_kodi_jellyfin_nfo_xml() {
        let genres = vec!["Comedy".into(), "Horror".into()];
        let xml = build_nfo_xml(&NfoMetadata {
            is_tv: false,
            title: "Agak Laen (2024)",
            original_title: Some("Agak Laen"),
            year: Some("2024"),
            rating: Some(7.6),
            tagline: Some("Rumah Hantu & Komedi"),
            overview: Some("Empat sekawan mengelola rumah hantu."),
            tmdb_id: Some("1156593"),
            imdb_id: Some("tt28761614"),
            poster_url: Some("https://image.tmdb.org/t/p/w500/poster.jpg"),
            genres: &genres,
        });
        assert!(xml.contains("<movie>"));
        assert!(xml.contains("<title>Agak Laen (2024)</title>"));
        assert!(xml.contains("<tmdbid>1156593</tmdbid>"));
        assert!(xml.contains("<genre>Comedy</genre>"));
        assert!(xml.contains("Rumah Hantu &amp; Komedi"));
        assert!(xml.contains("</movie>"));
    }
}
