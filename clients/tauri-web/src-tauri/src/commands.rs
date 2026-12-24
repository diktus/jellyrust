use jellyrust_client::JellyRustClient;
use jellyrust_core::{
    ArtworkRefreshResult, AuthResponse, CreateLibraryRequest, ItemsResponse, LibraryDto,
    LibraryKind, PlaybackInfoDto, PlaybackProgressDto, PlaybackProgressRequest, PublicSystemInfo,
    ScanReport, SeriesDetailDto, SeriesListResponse,
};
use tauri::State;

use crate::state::TauriSessionState;

fn map_err(err: impl std::fmt::Display) -> String {
    err.to_string()
}

async fn get_client(state: &State<'_, TauriSessionState>) -> Result<JellyRustClient, String> {
    state
        .client
        .lock()
        .await
        .clone()
        .ok_or_else(|| "Not connected to a JellyRust server".to_string())
}

#[tauri::command]
pub async fn probe_server(server_url: String) -> Result<PublicSystemInfo, String> {
    let client = JellyRustClient::new(server_url);
    client.public_info().await.map_err(map_err)
}

#[tauri::command]
pub async fn register_user(
    state: State<'_, TauriSessionState>,
    server_url: String,
    username: String,
    password: String,
) -> Result<AuthResponse, String> {
    let mut client = JellyRustClient::new(server_url);
    let auth = client.register(username, password).await.map_err(map_err)?;
    *state.client.lock().await = Some(client);
    Ok(auth)
}

#[tauri::command]
pub async fn login_user(
    state: State<'_, TauriSessionState>,
    server_url: String,
    username: String,
    password: String,
) -> Result<AuthResponse, String> {
    let mut client = JellyRustClient::new(server_url);
    let auth = client
        .authenticate(username, password)
        .await
        .map_err(map_err)?;
    *state.client.lock().await = Some(client);
    Ok(auth)
}

#[tauri::command]
pub async fn logout_user(state: State<'_, TauriSessionState>) -> Result<(), String> {
    *state.client.lock().await = None;
    Ok(())
}

#[tauri::command]
pub async fn list_libraries(
    state: State<'_, TauriSessionState>,
) -> Result<Vec<LibraryDto>, String> {
    let client = get_client(&state).await?;
    client.list_libraries().await.map_err(map_err)
}

#[tauri::command]
pub async fn create_library(
    state: State<'_, TauriSessionState>,
    name: String,
    path: String,
    kind: String,
) -> Result<LibraryDto, String> {
    let client = get_client(&state).await?;
    let req = CreateLibraryRequest {
        name,
        path,
        kind: LibraryKind::from_str_lossy(&kind),
    };
    client.create_library(&req).await.map_err(map_err)
}

#[tauri::command]
pub async fn scan_library(
    state: State<'_, TauriSessionState>,
    library_id: String,
) -> Result<ScanReport, String> {
    let client = get_client(&state).await?;
    client.scan_library(&library_id).await.map_err(map_err)
}

#[tauri::command]
pub async fn list_items(
    state: State<'_, TauriSessionState>,
    library_id: Option<String>,
    search: Option<String>,
) -> Result<ItemsResponse, String> {
    let client = get_client(&state).await?;
    client
        .list_items(library_id.as_deref(), search.as_deref())
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn get_resume_items(
    state: State<'_, TauriSessionState>,
) -> Result<ItemsResponse, String> {
    let client = get_client(&state).await?;
    client.get_resume_items().await.map_err(map_err)
}

#[tauri::command]
pub async fn list_shows(
    state: State<'_, TauriSessionState>,
    library_id: Option<String>,
    search: Option<String>,
) -> Result<SeriesListResponse, String> {
    let client = get_client(&state).await?;
    client
        .list_shows(library_id.as_deref(), search.as_deref())
        .await
        .map_err(map_err)
}

#[tauri::command]
pub async fn get_show_detail(
    state: State<'_, TauriSessionState>,
    series_id: String,
) -> Result<SeriesDetailDto, String> {
    let client = get_client(&state).await?;
    client.get_show_detail(&series_id).await.map_err(map_err)
}

#[tauri::command]
pub async fn refresh_item_artwork(
    state: State<'_, TauriSessionState>,
    item_id: String,
) -> Result<ArtworkRefreshResult, String> {
    let client = get_client(&state).await?;
    client.refresh_item_artwork(&item_id).await.map_err(map_err)
}

#[tauri::command]
pub async fn refresh_show_artwork(
    state: State<'_, TauriSessionState>,
    series_id: String,
) -> Result<ArtworkRefreshResult, String> {
    let client = get_client(&state).await?;
    client.refresh_show_artwork(&series_id).await.map_err(map_err)
}

#[tauri::command]
pub async fn get_playback_info(
    state: State<'_, TauriSessionState>,
    item_id: String,
) -> Result<PlaybackInfoDto, String> {
    let client = get_client(&state).await?;
    client.get_playback_info(&item_id).await.map_err(map_err)
}

#[tauri::command]
pub async fn report_progress(
    state: State<'_, TauriSessionState>,
    item_id: String,
    position_secs: f64,
    is_paused: bool,
    played: Option<bool>,
) -> Result<PlaybackProgressDto, String> {
    let client = get_client(&state).await?;
    client
        .report_progress(&PlaybackProgressRequest {
            item_id,
            position_secs,
            is_paused,
            played,
        })
        .await
        .map_err(map_err)
}
