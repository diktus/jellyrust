use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Public server information compatible with Jellyfin's `/System/Info/Public` shape.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicSystemInfo {
    pub id: String,
    pub server_name: String,
    pub version: String,
    pub product_name: String,
    #[serde(default)]
    pub transcoding_enabled: bool,
    pub ffmpeg_available: bool,
    pub ffprobe_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserDto {
    pub id: String,
    pub username: String,
    pub is_admin: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthenticateRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthResponse {
    pub user: UserDto,
    pub access_token: String,
    pub token_type: String,
    pub server_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub is_admin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateUserRequest {
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub is_admin: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateApiKeyRequest {
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiKeyDto {
    pub id: String,
    pub label: String,
    pub key: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryKind {
    Movies,
    Shows,
    Music,
    Mixed,
    Iptv,
}

impl LibraryKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Movies => "movies",
            Self::Shows => "shows",
            Self::Music => "music",
            Self::Mixed => "mixed",
            Self::Iptv => "iptv",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.to_lowercase().as_str() {
            "movies" => Self::Movies,
            "shows" | "tvshows" => Self::Shows,
            "music" => Self::Music,
            "iptv" | "livetv" | "tv" => Self::Iptv,
            _ => Self::Mixed,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryDto {
    pub id: String,
    pub name: String,
    pub path: String,
    pub kind: LibraryKind,
    pub item_count: i64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateLibraryRequest {
    pub name: String,
    pub path: String,
    #[serde(default = "default_library_kind")]
    pub kind: LibraryKind,
}

fn default_library_kind() -> LibraryKind {
    LibraryKind::Mixed
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanReport {
    pub library_id: String,
    pub scanned_files: usize,
    pub added_items: usize,
    pub updated_items: usize,
    pub subtitles_indexed: usize,
    #[serde(default)]
    pub series_indexed: usize,
    #[serde(default)]
    pub artwork_fetched: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Video,
    Audio,
}

impl MediaKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.to_lowercase().as_str() {
            "audio" => Self::Audio,
            _ => Self::Video,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleTrackDto {
    pub id: String,
    pub item_id: String,
    pub language: String,
    pub title: String,
    pub format: String,
    pub is_external: bool,
    pub stream_index: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaItemDto {
    pub id: String,
    pub library_id: String,
    pub title: String,
    pub kind: MediaKind,
    pub container: String,
    pub size_bytes: i64,
    pub duration_secs: Option<f64>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub bitrate: Option<i64>,
    pub subtitles: Vec<SubtitleTrackDto>,
    pub playback_position_secs: f64,
    pub played: bool,
    pub updated_at: DateTime<Utc>,
    // TV Series / Season hierarchy & Public Artwork metadata
    #[serde(default)]
    pub series_id: Option<String>,
    #[serde(default)]
    pub series_name: Option<String>,
    #[serde(default)]
    pub season_number: Option<i32>,
    #[serde(default)]
    pub episode_number: Option<i32>,
    #[serde(default)]
    pub episode_title: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub has_poster: bool,
    #[serde(default)]
    pub poster_url: Option<String>,
    #[serde(default)]
    pub preferred_subtitle: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemsResponse {
    pub items: Vec<MediaItemDto>,
    pub total_record_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeriesDto {
    pub id: String,
    pub library_id: String,
    pub name: String,
    pub overview: Option<String>,
    pub has_poster: bool,
    pub poster_url: Option<String>,
    pub season_count: usize,
    pub episode_count: usize,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeriesListResponse {
    pub series: Vec<SeriesDto>,
    pub total_record_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeasonDto {
    pub series_id: String,
    pub series_name: String,
    pub season_number: i32,
    pub name: String,
    pub episode_count: usize,
    pub poster_url: Option<String>,
    pub episodes: Vec<MediaItemDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeriesDetailDto {
    pub series: SeriesDto,
    pub seasons: Vec<SeasonDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtworkRefreshResult {
    pub target_id: String,
    pub source: String,
    pub poster_url: Option<String>,
    pub overview: Option<String>,
    pub cached_locally: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackProgressRequest {
    pub item_id: String,
    pub position_secs: f64,
    #[serde(default)]
    pub is_paused: bool,
    #[serde(default)]
    pub played: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackProgressDto {
    pub item_id: String,
    pub user_id: String,
    pub position_secs: f64,
    pub played: bool,
    pub last_played_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamMode {
    Direct,
    Hls,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackInfoDto {
    pub item: MediaItemDto,
    pub direct_stream_url: String,
    pub hls_playlist_url: String,
    pub subtitle_urls: Vec<SubtitleUrlDto>,
    pub recommended_mode: StreamMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleUrlDto {
    pub id: String,
    pub language: String,
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiErrorBody {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleDriveStatusDto {
    pub configured: bool,
    pub auth_mode: String,
    pub account_email: Option<String>,
    pub has_client_id: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoogleDriveFolderDto {
    pub id: String,
    pub name: String,
    pub gdrive_uri: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IptvCategoryDto {
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IptvChannelDto {
    pub id: String,
    pub library_id: String,
    pub name: String,
    pub stream_url: String,
    pub category: String,
    #[serde(default)]
    pub logo_url: Option<String>,
    #[serde(default)]
    pub tvg_id: Option<String>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub http_referrer: Option<String>,
    #[serde(default)]
    pub http_user_agent: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub last_checked_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub now_playing: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IptvEpgProgramDto {
    pub start: DateTime<Utc>,
    pub stop: DateTime<Utc>,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IptvChannelsResponse {
    pub channels: Vec<IptvChannelDto>,
    pub total_count: i64,
    #[serde(default)]
    pub categories: Vec<IptvCategoryDto>,
    #[serde(default)]
    pub countries: Vec<IptvCategoryDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IptvHealthCheckResponse {
    pub checked: usize,
    pub online: usize,
    pub offline: usize,
}


