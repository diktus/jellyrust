pub mod auth;
pub mod gdrive;
pub mod images;
pub mod iptv;
pub mod items;
pub mod libraries;
pub mod metadata;
pub mod playback;
pub mod shows;
pub mod streaming;
pub mod system;
pub mod vault;

use axum::{
    routing::{delete, get, post, put},
    Router,
};
use tower_http::{cors::CorsLayer, trace::TraceLayer};

use crate::state::AppState;

pub fn build_router(state: AppState) -> Router {
    Router::new()
        // Root WebUI Player, Admin Setup, Health & System Info
        .route("/", get(system::index))
        .route("/web", get(system::web_player))
        .route("/player", get(system::web_player))
        .route("/admin", get(system::admin_page))
        .route("/health", get(system::health))
        .route("/System/Info/Public", get(system::public_info))
        // Authentication, User Management & API keys
        .route("/Users", get(auth::list_users).post(auth::create_user))
        .route(
            "/Users/:id",
            put(auth::update_user).delete(auth::delete_user),
        )
        .route("/Users/Register", post(auth::register))
        .route("/Users/AuthenticateByName", post(auth::authenticate_by_name))
        .route("/Users/Me", get(auth::me))
        .route("/Users/Me/Password", post(auth::change_my_password))
        .route("/Users/ApiKeys", post(auth::create_api_key))
        // Native Google Drive Integration (Admin)
        .route(
            "/Integrations/GoogleDrive",
            get(gdrive::get_status)
                .post(gdrive::configure)
                .delete(gdrive::disconnect),
        )
        .route(
            "/Integrations/GoogleDrive/AuthUrl",
            post(gdrive::generate_auth_url),
        )
        .route(
            "/Integrations/GoogleDrive/ExchangeCode",
            post(gdrive::exchange_code),
        )
        .route(
            "/Integrations/GoogleDrive/Folders",
            get(gdrive::list_folders),
        )
        // TMDB Integration & Metadata Manager (Identify + Manual Edit + .nfo Download)
        .route(
            "/Integrations/Tmdb",
            get(metadata::get_tmdb_status)
                .post(metadata::configure_tmdb)
                .delete(metadata::disconnect_tmdb),
        )
        .route("/Metadata/Search", get(metadata::search_metadata))
        .route(
            "/Items/:id/Metadata",
            put(metadata::update_item_metadata_manual),
        )
        .route(
            "/Items/:id/Metadata/Identify",
            post(metadata::identify_item_metadata),
        )
        .route("/Items/:id/Metadata/Nfo", get(metadata::download_item_nfo))
        .route(
            "/Shows/:id/Metadata",
            put(metadata::update_series_metadata_manual),
        )
        .route(
            "/Shows/:id/Metadata/Identify",
            post(metadata::identify_series_metadata),
        )
        .route(
            "/Shows/:id/Metadata/Nfo",
            get(metadata::download_series_nfo),
        )
        // Libraries, Media Scanning & Auto-Scan Scheduler (Local + Native Google Drive + IPTV)
        .route(
            "/Libraries",
            get(libraries::list_libraries).post(libraries::create_library),
        )
        .route("/Libraries/:id", delete(libraries::delete_library))
        .route("/Libraries/:id/Scan", post(libraries::scan_library_route))
        .route(
            "/System/Scheduler",
            get(libraries::get_scheduler_status).put(libraries::update_scheduler_config),
        )
        .route(
            "/System/Scheduler/CheckNow",
            post(libraries::trigger_scheduler_check),
        )
        // Native Encryption Vault + Auto-Encrypt + Recovery Code (Admin)
        .route("/Admin/Vault", get(vault::get_vault_status))
        .route("/Admin/Vault/Init", post(vault::init_vault))
        .route("/Admin/Vault/Restore", post(vault::restore_vault))
        .route("/Admin/Vault/RecoveryCode", get(vault::get_recovery_code))
        .route("/Admin/Vault/Config", put(vault::update_vault_config))
        .route(
            "/Admin/Vault/EncryptLibrary/:id",
            post(vault::encrypt_library_now),
        )
        .route("/Admin/Vault/CancelQueue", post(vault::cancel_vault_queue))
        .route(
            "/Admin/Vault/DecryptItem/:id",
            get(vault::decrypt_download_item),
        )
        // Admin Debug Logs (in-memory STB ring buffer + browser telemetry)
        .route(
            "/Admin/DebugLogs",
            get(system::get_debug_logs).delete(system::clear_debug_logs),
        )
        .route(
            "/Admin/DebugLogs/Client",
            post(system::post_client_debug_log),
        )
        // Media Items & Resume
        .route("/Items", get(items::list_items))
        .route("/Items/Resume", get(items::list_resume_items))
        .route("/Items/:id", get(items::get_item))
        // TV Shows, Seasons & Episodes
        .route("/Shows", get(shows::list_shows))
        .route("/Shows/:id", get(shows::get_show_detail))
        .route("/Shows/:id/Seasons", get(shows::get_show_seasons))
        .route(
            "/Shows/:id/Seasons/:season_number/Episodes",
            get(shows::get_season_episodes),
        )
        // Live TV / IPTV Channels, Categories, Health Check, Presets, Upload & CORS-Safe Web Proxy
        .route("/Iptv/Presets", get(iptv::list_presets))
        .route(
            "/Iptv/HealthCheck/Config",
            get(iptv::get_health_check_config_route).put(iptv::update_health_check_config_route),
        )
        .route(
            "/Iptv/Upload",
            post(iptv::upload_m3u_playlist)
                .layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route("/Iptv/Categories", get(iptv::list_categories))
        .route("/Iptv/Channels", get(iptv::list_channels))
        .route("/Iptv/Channels/:id", get(iptv::get_channel))
        .route("/Iptv/Channels/:id/Epg", get(iptv::get_channel_epg))
        .route("/Iptv/Channels/:id/Status", post(iptv::report_channel_status))
        .route("/Iptv/Channels/:id/stream", get(iptv::proxy_channel_stream))
        .route("/Iptv/Channels/:id/stream.m3u8", get(iptv::proxy_channel_stream))
        .route("/Iptv/CheckStatus", post(iptv::check_channels_status))
        .route("/Iptv/Proxy", get(iptv::proxy_url))
        // Primary Artwork & Public Source Thumbnail Extraction
        .route(
            "/Items/:id/Images/Primary",
            get(images::get_item_primary_image),
        )
        .route(
            "/Items/:id/Images/Refresh",
            post(images::refresh_item_artwork),
        )
        .route(
            "/Shows/:id/Images/Primary",
            get(images::get_series_primary_image),
        )
        .route(
            "/Shows/:id/Images/Refresh",
            post(images::refresh_series_artwork),
        )
        // Streaming, HLS Transcoding & Subtitles
        .route("/Videos/:id/stream", get(streaming::direct_stream))
        .route("/Videos/:id/master.m3u8", get(streaming::hls_master))
        .route("/Videos/:id/hls/:segment", get(streaming::hls_segment))
        .route(
            "/Videos/:id/Subtitles/:sub_id/Stream.vtt",
            get(streaming::subtitle_vtt),
        )
        .route(
            "/Items/:id/Subtitles",
            axum::routing::post(streaming::upload_item_subtitle),
        )
        .route(
            "/Items/:id/Subtitles/:sub_id",
            delete(streaming::delete_item_subtitle),
        )
        // Playback Progress & Subtitle Preference Sync
        .route(
            "/Sessions/Playing/Progress",
            post(playback::report_progress),
        )
        .route("/Sessions/Playing/Stopped", post(playback::report_progress))
        .route("/Users/Items/:id/Progress", get(playback::get_progress))
        .route(
            "/Items/:id/SubtitlePreference",
            post(playback::set_subtitle_preference),
        )
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
