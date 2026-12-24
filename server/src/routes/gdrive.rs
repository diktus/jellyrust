use axum::{
    extract::{Query, State},
    Json,
};
use jellyrust_core::{GoogleDriveFolderDto, GoogleDriveStatusDto};
use serde::{Deserialize, Serialize};

use crate::{
    auth::AuthUser,
    error::{AppError, AppResult},
    gdrive::{GoogleDriveCredentials, GoogleDriveService, ServiceAccountJson},
    state::AppState,
};

fn require_admin(auth: &AuthUser) -> AppResult<()> {
    if !auth.is_admin {
        return Err(AppError::Forbidden(
            "Only server administrators can configure Google Drive".into(),
        ));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct StatusQuery {
    #[serde(default)]
    pub verify: bool,
}

pub async fn get_status(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(query): Query<StatusQuery>,
) -> AppResult<Json<GoogleDriveStatusDto>> {
    require_admin(&auth)?;
    Ok(Json(state.gdrive.status(query.verify).await))
}

#[derive(Debug, Deserialize)]
pub struct ConfigureGDriveRequest {
    /// Mode: "oauth2" or "service_account"
    pub mode: String,
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub refresh_token: Option<String>,
    /// Raw JSON string of a Google Cloud Service Account key file
    pub service_account_json: Option<String>,
    #[serde(default = "default_true")]
    pub verify: bool,
}

fn default_true() -> bool {
    true
}

pub async fn configure(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<ConfigureGDriveRequest>,
) -> AppResult<Json<GoogleDriveStatusDto>> {
    require_admin(&auth)?;

    let creds = match req.mode.trim().to_lowercase().as_str() {
        "oauth2" => {
            let client_id = req
                .client_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::BadRequest("client_id is required".into()))?
                .to_string();
            let client_secret = req
                .client_secret
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::BadRequest("client_secret is required".into()))?
                .to_string();
            let refresh_token = req
                .refresh_token
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::BadRequest("refresh_token is required".into()))?
                .to_string();

            GoogleDriveCredentials::OAuth2 {
                client_id,
                client_secret,
                refresh_token,
            }
        }
        "service_account" => {
            let raw = req
                .service_account_json
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::BadRequest("service_account_json is required".into()))?;
            let sa: ServiceAccountJson = serde_json::from_str(raw).map_err(|e| {
                AppError::BadRequest(format!("Invalid Service Account JSON: {e}"))
            })?;
            GoogleDriveCredentials::ServiceAccount {
                client_email: sa.client_email,
                private_key: sa.private_key,
                token_uri: sa
                    .token_uri
                    .unwrap_or_else(|| "https://oauth2.googleapis.com/token".into()),
            }
        }
        other => {
            return Err(AppError::BadRequest(format!(
                "Unsupported Google Drive mode '{other}' (use 'oauth2' or 'service_account')"
            )));
        }
    };

    state.gdrive.save_credentials(creds).await?;

    if req.verify {
        // Validate credentials immediately so user gets instant feedback.
        let email = state.gdrive.fetch_about_email().await?;
        let mut st = state.gdrive.status(false).await;
        if email.is_some() {
            st.account_email = email;
        }
        return Ok(Json(st));
    }

    Ok(Json(state.gdrive.status(false).await))
}

pub async fn disconnect(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<GoogleDriveStatusDto>> {
    require_admin(&auth)?;
    state.gdrive.clear_credentials().await?;
    Ok(Json(state.gdrive.status(false).await))
}

#[derive(Debug, Deserialize)]
pub struct AuthUrlRequest {
    pub client_id: String,
    #[serde(default = "default_redirect_uri")]
    pub redirect_uri: String,
}

fn default_redirect_uri() -> String {
    "http://localhost".into()
}

#[derive(Debug, Serialize)]
pub struct AuthUrlResponse {
    pub auth_url: String,
    pub redirect_uri: String,
}

pub async fn generate_auth_url(
    auth: AuthUser,
    Json(req): Json<AuthUrlRequest>,
) -> AppResult<Json<AuthUrlResponse>> {
    require_admin(&auth)?;
    if req.client_id.trim().is_empty() {
        return Err(AppError::BadRequest("client_id is required".into()));
    }
    let auth_url = GoogleDriveService::build_oauth_consent_url(&req.client_id, &req.redirect_uri);
    Ok(Json(AuthUrlResponse {
        auth_url,
        redirect_uri: req.redirect_uri,
    }))
}

#[derive(Debug, Deserialize)]
pub struct ExchangeCodeRequest {
    pub client_id: String,
    pub client_secret: String,
    pub code: String,
    #[serde(default = "default_redirect_uri")]
    pub redirect_uri: String,
}

pub async fn exchange_code(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<ExchangeCodeRequest>,
) -> AppResult<Json<GoogleDriveStatusDto>> {
    require_admin(&auth)?;
    let refresh_token = state
        .gdrive
        .exchange_oauth_code(&req.client_id, &req.client_secret, &req.code, &req.redirect_uri)
        .await?;

    state
        .gdrive
        .save_credentials(GoogleDriveCredentials::OAuth2 {
            client_id: req.client_id.trim().to_string(),
            client_secret: req.client_secret.trim().to_string(),
            refresh_token,
        })
        .await?;

    let email = state.gdrive.fetch_about_email().await.ok().flatten();
    let mut st = state.gdrive.status(false).await;
    st.account_email = email;
    Ok(Json(st))
}

#[derive(Debug, Deserialize)]
pub struct FoldersQuery {
    #[serde(default = "default_root_folder")]
    pub parent_id: String,
}

fn default_root_folder() -> String {
    "root".into()
}

pub async fn list_folders(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(query): Query<FoldersQuery>,
) -> AppResult<Json<Vec<GoogleDriveFolderDto>>> {
    require_admin(&auth)?;
    let folders = state.gdrive.list_folders(query.parent_id.trim()).await?;
    Ok(Json(folders))
}
