use axum::{
    extract::{Query, State},
    http::{header, HeaderMap},
    response::{Html, IntoResponse, Response},
    Json,
};
use jellyrust_core::PublicSystemInfo;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    auth::AuthUser,
    debug_log,
    error::{AppError, AppResult},
    state::AppState,
};

const LANDING_HTML: &str = include_str!("landing.html");
const WEB_PLAYER_HTML: &str = include_str!("web_player.html");

/// Serves the full Jellyfin-style embedded WebUI player (`/web`, `/player`, and browser `GET /`).
pub async fn web_player() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store, no-cache, must-revalidate")],
        Html(WEB_PLAYER_HTML),
    )
}

/// Serves the lightweight STB admin/Google Drive setup page (`/admin`).
pub async fn admin_page() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store, no-cache, must-revalidate")],
        Html(LANDING_HTML),
    )
}

/// Root handler (`GET /`): serves the Jellyfin-style WebUI player for browsers,
/// or a clean JSON status payload for CLI/API clients like `curl`.
pub async fn index(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let wants_html = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.contains("text/html"))
        .unwrap_or(false);

    if wants_html {
        return (
            [(header::CACHE_CONTROL, "no-store, no-cache, must-revalidate")],
            Html(WEB_PLAYER_HTML),
        )
            .into_response();
    }

    Json(json!({
        "service": "jellyrust-server",
        "server_name": state.config.server_name,
        "version": env!("CARGO_PKG_VERSION"),
        "status": "ok",
        "mode": if state.config.transcoding_enabled { "direct-play+transcode" } else { "direct-play-only" },
        "transcoding_enabled": state.config.transcoding_enabled,
        "web_ui": "/web",
        "admin_ui": "/admin",
        "endpoints": [
            "/web",
            "/player",
            "/admin",
            "/health",
            "/System/Info/Public",
            "/Users/Register",
            "/Users/AuthenticateByName",
            "/Libraries",
            "/Items",
            "/Shows",
            "/Videos/:id/stream"
        ]
    }))
    .into_response()
}

pub async fn health(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "jellyrust-server",
        "mode": if state.config.transcoding_enabled { "direct-play+transcode" } else { "direct-play-only" },
        "transcoding_enabled": state.config.transcoding_enabled,
    }))
}

pub async fn public_info(State(state): State<AppState>) -> Json<PublicSystemInfo> {
    Json(PublicSystemInfo {
        id: state.server_id.clone(),
        server_name: state.config.server_name.clone(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        product_name: "JellyRust".to_string(),
        transcoding_enabled: state.config.transcoding_enabled,
        ffmpeg_available: state.ffmpeg_available,
        ffprobe_available: state.ffprobe_available,
    })
}

#[derive(Debug, Deserialize)]
pub struct DebugLogsQuery {
    pub limit: Option<usize>,
    pub source: Option<String>,
    pub level: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ClientDebugLogBody {
    pub level: Option<String>,
    pub source: Option<String>,
    pub message: String,
}

pub async fn get_debug_logs(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(query): Query<DebugLogsQuery>,
) -> AppResult<Json<Value>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden("Admin privileges required".into()));
    }
    let entries = debug_log::recent(
        query.limit.unwrap_or(200),
        query.source.as_deref(),
        query.level.as_deref(),
    );
    Ok(Json(json!({
        "entries": entries,
        "count": entries.len(),
        "server_name": state.config.server_name,
        "version": env!("CARGO_PKG_VERSION"),
        "uptime_secs": debug_log::uptime_secs(),
    })))
}

pub async fn post_client_debug_log(
    auth: AuthUser,
    Json(body): Json<ClientDebugLogBody>,
) -> AppResult<Json<Value>> {
    let msg = body.message.trim();
    if !msg.is_empty() {
        let src = body
            .source
            .as_deref()
            .filter(|s| matches!(*s, "browser" | "android" | "macos"))
            .unwrap_or("browser");
        let lvl = body.level.as_deref().unwrap_or("INFO");
        debug_log::push(src, lvl, format!("[{}] {msg}", auth.username));
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn clear_debug_logs(auth: AuthUser) -> AppResult<Json<Value>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden("Admin privileges required".into()));
    }
    debug_log::clear();
    debug_log::push("server", "INFO", "Debug log dibersihkan oleh admin.");
    Ok(Json(json!({ "ok": true })))
}
