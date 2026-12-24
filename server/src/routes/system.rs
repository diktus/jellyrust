use axum::{
    extract::State,
    http::{header, HeaderMap},
    response::{Html, IntoResponse, Response},
    Json,
};
use jellyrust_core::PublicSystemInfo;
use serde_json::{json, Value};

use crate::state::AppState;

const LANDING_HTML: &str = include_str!("landing.html");

/// Root handler (`GET /`): serves the lightweight STB setup/status page for browsers,
/// or a clean JSON status payload for CLI/API clients like `curl`.
pub async fn index(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let wants_html = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.contains("text/html"))
        .unwrap_or(false);

    if wants_html {
        return Html(LANDING_HTML).into_response();
    }

    Json(json!({
        "service": "jellyrust-server",
        "server_name": state.config.server_name,
        "version": env!("CARGO_PKG_VERSION"),
        "status": "ok",
        "mode": if state.config.transcoding_enabled { "direct-play+transcode" } else { "direct-play-only" },
        "transcoding_enabled": state.config.transcoding_enabled,
        "endpoints": [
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
