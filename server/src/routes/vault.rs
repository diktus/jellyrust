use axum::{
    extract::{Path, State},
    http::HeaderMap,
    response::Response,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    gdrive,
    state::AppState,
    vault::{
        RestoreVaultRequest, UpdateVaultConfigRequest, VaultInitResponse, VaultStatusDto,
    },
};

fn require_admin(auth: &AuthUser) -> AppResult<()> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Hanya administrator server yang dapat mengelola Encryption Vault".into(),
        ));
    }
    Ok(())
}

pub async fn get_vault_status(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<VaultStatusDto>> {
    require_admin(&auth)?;
    Ok(Json(state.vault.status().await?))
}

#[derive(Debug, Deserialize, Default)]
pub struct InitVaultRequest {
    #[serde(default)]
    pub force: bool,
}

pub async fn init_vault(
    State(state): State<AppState>,
    auth: AuthUser,
    body: Option<Json<InitVaultRequest>>,
) -> AppResult<Json<VaultInitResponse>> {
    require_admin(&auth)?;
    let force = body.map(|b| b.force).unwrap_or(false);
    let resp = state.vault.create_new_vault(force).await?;
    Ok(Json(resp))
}

pub async fn restore_vault(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<RestoreVaultRequest>,
) -> AppResult<Json<VaultStatusDto>> {
    require_admin(&auth)?;
    let status = state
        .vault
        .restore_from_recovery_code(&req.recovery_code)
        .await?;
    Ok(Json(status))
}

pub async fn get_recovery_code(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<Value>> {
    require_admin(&auth)?;
    let (recovery_code, key_fingerprint, created_at) =
        state.vault.export_recovery_code().await?;
    Ok(Json(json!({
        "recovery_code": recovery_code,
        "key_fingerprint": key_fingerprint,
        "created_at": created_at,
        "format": "JRV1 (AES-256-CTR + AES-256-GCM SIV Filename)",
        "cli_command": format!("jellyrust-server decrypt --key \"{recovery_code}\" --input <file_terenkripsi> --output ./")
    })))
}

pub async fn update_vault_config(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<UpdateVaultConfigRequest>,
) -> AppResult<Json<VaultStatusDto>> {
    require_admin(&auth)?;
    let status = state.vault.update_config(req).await?;
    Ok(Json(status))
}

pub async fn encrypt_library_now(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(library_id): Path<String>,
) -> AppResult<Json<Value>> {
    require_admin(&auth)?;
    let queued = state
        .vault
        .enqueue_library_plaintext_items(&state.gdrive, &library_id)
        .await?;
    let status = state.vault.status().await?;
    Ok(Json(json!({
        "queued": queued,
        "status": status
    })))
}

pub async fn cancel_vault_queue(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<Value>> {
    require_admin(&auth)?;
    let cleared = state.vault.clear_queue().await;
    let status = state.vault.status().await?;
    Ok(Json(json!({
        "cleared": cleared,
        "status": status
    })))
}

/// Emergency Admin download: streams any encrypted Google Drive movie decrypted on-the-fly
/// with its exact original filename (`Content-Disposition: attachment`).
pub async fn decrypt_download_item(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(item_id): Path<String>,
    headers: HeaderMap,
) -> AppResult<Response> {
    require_admin(&auth)?;
    let row = sqlx::query_as::<_, (String, String, String, Option<String>)>(
        "SELECT file_path, container, title, original_filename FROM media_items WHERE id = ?",
    )
    .bind(&item_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((file_path, container, title, original_filename)) = row else {
        return Err(AppError::NotFound("Media item tidak ditemukan".into()));
    };
    let Some(drive_file_id) = gdrive::extract_gdrive_file_id(&file_path) else {
        return Err(AppError::BadRequest(
            "Download dekripsi hanya untuk file Google Drive".into(),
        ));
    };

    let filename = original_filename
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("{title}.{container}"));

    gdrive::stream::stream_gdrive_with_range(
        &state.gdrive,
        &state.vault,
        drive_file_id,
        &container,
        &headers,
        Some(&filename),
    )
    .await
}
