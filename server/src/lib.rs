pub mod auth;
pub mod config;
pub mod db;
pub mod debug_log;
pub mod error;
pub mod gdrive;
pub mod iptv;
pub mod media;
pub mod routes;
pub mod scanner;
pub mod scheduler;
pub mod state;
pub mod vault;

use std::sync::Arc;

use axum::Router;
use tokio::sync::Semaphore;

use crate::{
    config::ServerConfig,
    error::AppResult,
    gdrive::GoogleDriveService,
    media::{artwork::PublicArtworkFetcher, check_binary_available},
    scheduler::ScanScheduler,
    state::AppState,
    vault::VaultService,
};

#[cfg(feature = "transcoding")]
use crate::media::transcode::TranscodeManager;

pub async fn build_app(config: ServerConfig) -> AppResult<(Router, AppState)> {
    let pool = db::init_pool(&config.database_url, config.db_max_connections).await?;
    let server_id = db::get_or_create_server_id(&pool).await?;

    // Avoid spawning ffmpeg binary check when transcoding is disabled.
    let ffmpeg_available = if config.transcoding_enabled {
        check_binary_available(&config.ffmpeg_bin)
    } else {
        false
    };
    let ffprobe_available = check_binary_available(&config.ffprobe_bin);

    #[cfg(feature = "transcoding")]
    let transcode = Arc::new(TranscodeManager::new(
        config.ffmpeg_bin.clone(),
        config.transcode_dir.clone(),
    ));

    let artwork = Arc::new(PublicArtworkFetcher::new(
        config.artwork_dir.clone(),
        config.ffmpeg_bin.clone(),
        config.tmdb_api_key.clone(),
        config.fetch_public_artwork,
        config.transcoding_enabled,
    ));

    let gdrive = Arc::new(GoogleDriveService::init(pool.clone()).await?);
    let vault = Arc::new(VaultService::init(pool.clone()).await?);
    let scheduler = Arc::new(
        ScanScheduler::init(
            pool.clone(),
            config.auto_scan_enabled,
            config.auto_scan_interval_secs,
        )
        .await?,
    );
    let stream_semaphore = Arc::new(Semaphore::new(config.max_concurrent_streams));

    let state = AppState {
        pool,
        config: Arc::new(config),
        server_id,
        #[cfg(feature = "transcoding")]
        transcode,
        artwork,
        gdrive,
        vault,
        scheduler,
        stream_semaphore,
        ffmpeg_available,
        ffprobe_available,
    };

    let router = routes::build_router(state.clone());
    Ok((router, state))
}
