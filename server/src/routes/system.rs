use axum::{extract::State, Json};
use jellyrust_core::PublicSystemInfo;
use serde_json::{json, Value};

use crate::state::AppState;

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
