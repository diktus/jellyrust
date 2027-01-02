use std::sync::Arc;

use sqlx::SqlitePool;
use tokio::sync::Semaphore;

use crate::{
    config::ServerConfig,
    gdrive::GoogleDriveService,
    media::artwork::PublicArtworkFetcher,
    scheduler::ScanScheduler,
    vault::VaultService,
};

#[cfg(feature = "transcoding")]
use crate::media::transcode::TranscodeManager;

#[derive(Clone)]
pub struct AppState {
    pub pool: SqlitePool,
    pub config: Arc<ServerConfig>,
    pub server_id: String,
    #[cfg(feature = "transcoding")]
    pub transcode: Arc<TranscodeManager>,
    pub artwork: Arc<PublicArtworkFetcher>,
    pub gdrive: Arc<GoogleDriveService>,
    pub vault: Arc<VaultService>,
    pub scheduler: Arc<ScanScheduler>,
    pub stream_semaphore: Arc<Semaphore>,
    pub ffmpeg_available: bool,
    pub ffprobe_available: bool,
}
