use std::path::PathBuf;

/// Runtime configuration for the JellyRust server, tuned out-of-the-box for 1GB RAM Armbian STBs
/// (Direct Play only, transcoding disabled by default).
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind_addr: String,
    pub server_name: String,
    pub database_url: String,
    pub jwt_secret: String,
    pub transcode_dir: PathBuf,
    pub artwork_dir: PathBuf,
    pub fetch_public_artwork: bool,
    pub tmdb_api_key: Option<String>,
    pub transcoding_enabled: bool,
    pub worker_threads: usize,
    pub db_max_connections: u32,
    pub max_concurrent_streams: usize,
    pub stream_chunk_bytes: usize,
    pub ffmpeg_bin: String,
    pub ffprobe_bin: String,
    pub auto_scan_enabled: bool,
    pub auto_scan_interval_secs: u64,
}

impl ServerConfig {
    pub fn from_env() -> Self {
        let bind_addr = std::env::var("JELLYRUST_BIND").unwrap_or_else(|_| "0.0.0.0:8096".into());
        let server_name = std::env::var("JELLYRUST_SERVER_NAME")
            .unwrap_or_else(|_| "JellyRust STB Server".into());
        let database_url = std::env::var("JELLYRUST_DATABASE_URL")
            .unwrap_or_else(|_| "sqlite://jellyrust.db?mode=rwc".into());
        let jwt_secret = std::env::var("JELLYRUST_JWT_SECRET")
            .unwrap_or_else(|_| "jellyrust-dev-secret-change-in-production".into());
        let transcode_dir = std::env::var("JELLYRUST_TRANSCODE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir().join("jellyrust-transcode"));
        let artwork_dir = std::env::var("JELLYRUST_ARTWORK_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir().join("jellyrust-artwork"));
        let fetch_public_artwork = std::env::var("JELLYRUST_FETCH_ARTWORK")
            .map(|v| !matches!(v.to_lowercase().as_str(), "0" | "false" | "no" | "off"))
            .unwrap_or(true);
        let tmdb_api_key = std::env::var("JELLYRUST_TMDB_API_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        // Transcoding is OFF by default for 1GB RAM Armbian STBs, and also requires the
        // `transcoding` Cargo feature to be compiled in.
        let env_transcoding = std::env::var("JELLYRUST_ENABLE_TRANSCODING")
            .map(|v| matches!(v.to_lowercase().as_str(), "1" | "true" | "yes" | "on"))
            .unwrap_or(false);
        let transcoding_enabled = cfg!(feature = "transcoding") && env_transcoding;

        let worker_threads = std::env::var("JELLYRUST_WORKER_THREADS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .map(|n| n.clamp(1, 8))
            .unwrap_or(2);
        let db_max_connections = std::env::var("JELLYRUST_DB_MAX_CONNS")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .map(|n| n.clamp(1, 16))
            .unwrap_or(4);
        let max_concurrent_streams = std::env::var("JELLYRUST_MAX_CONCURRENT_STREAMS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .map(|n| n.clamp(1, 64))
            .unwrap_or(6);
        let stream_chunk_bytes = std::env::var("JELLYRUST_STREAM_CHUNK_BYTES")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .map(|n| n.clamp(8 * 1024, 256 * 1024))
            .unwrap_or(32 * 1024);

        let ffmpeg_bin = std::env::var("JELLYRUST_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
        let ffprobe_bin = std::env::var("JELLYRUST_FFPROBE").unwrap_or_else(|_| "ffprobe".into());

        // Auto-scan change detector is ON by default (checks Google Drive Changes API / local mtime every 5 min).
        let auto_scan_enabled = std::env::var("JELLYRUST_AUTO_SCAN_ENABLED")
            .map(|v| !matches!(v.to_lowercase().as_str(), "0" | "false" | "no" | "off"))
            .unwrap_or(true);
        let auto_scan_interval_secs = std::env::var("JELLYRUST_AUTO_SCAN_INTERVAL_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .map(|n| n.clamp(60, 86_400))
            .unwrap_or(300);

        Self {
            bind_addr,
            server_name,
            database_url,
            jwt_secret,
            transcode_dir,
            artwork_dir,
            fetch_public_artwork,
            tmdb_api_key,
            transcoding_enabled,
            worker_threads,
            db_max_connections,
            max_concurrent_streams,
            stream_chunk_bytes,
            ffmpeg_bin,
            ffprobe_bin,
            auto_scan_enabled,
            auto_scan_interval_secs,
        }
    }
}
