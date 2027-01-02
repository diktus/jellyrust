pub mod scanner;
pub mod stream;

use std::time::{Duration, Instant};

use chrono::Utc;
use jellyrust_core::{GoogleDriveFolderDto, GoogleDriveStatusDto};
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tokio::sync::Mutex;

use crate::error::{AppError, AppResult};

pub const GDRIVE_PREFIX: &str = "gdrive://";
pub const GDRIVE_FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const GDRIVE_META_KEY: &str = "gdrive_credentials_json";
const GDRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive";

/// Normalizes either `gdrive://<folder_id>` or a Google Drive folder URL
/// (`https://drive.google.com/drive/folders/<id>?...`) into `<folder_id>`.
pub fn parse_gdrive_folder_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if let Some(rest) = trimmed.strip_prefix(GDRIVE_PREFIX) {
        let id = rest.trim_matches('/').split(['?', '#']).next()?.trim();
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }

    if trimmed.contains("drive.google.com") {
        // Format: https://drive.google.com/drive/folders/<ID> or /drive/u/0/folders/<ID>
        if let Some(idx) = trimmed.find("/folders/") {
            let after = &trimmed[idx + "/folders/".len()..];
            let id = after.split(['/', '?', '#']).next()?.trim();
            if !id.is_empty() {
                return Some(id.to_string());
            }
        }
        // Format: https://drive.google.com/open?id=<ID>
        if let Some(q_idx) = trimmed.find('?') {
            for pair in trimmed[q_idx + 1..].split('&') {
                if let Some(val) = pair.strip_prefix("id=") {
                    let id = val.split('#').next()?.trim();
                    if !id.is_empty() {
                        return Some(id.to_string());
                    }
                }
            }
        }
    }

    None
}

pub fn is_gdrive_path(path: &str) -> bool {
    path.trim().starts_with(GDRIVE_PREFIX)
}

pub fn extract_gdrive_file_id(path: &str) -> Option<&str> {
    path.trim()
        .strip_prefix(GDRIVE_PREFIX)
        .map(|s| s.trim_matches('/'))
        .filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum GoogleDriveCredentials {
    OAuth2 {
        client_id: String,
        client_secret: String,
        refresh_token: String,
    },
    ServiceAccount {
        client_email: String,
        private_key: String,
        #[serde(default = "default_token_uri")]
        token_uri: String,
    },
}

fn default_token_uri() -> String {
    "https://oauth2.googleapis.com/token".to_string()
}

#[derive(Debug, Deserialize)]
pub struct ServiceAccountJson {
    pub client_email: String,
    pub private_key: String,
    pub token_uri: Option<String>,
}

#[derive(Debug, Clone)]
struct CachedToken {
    access_token: String,
    expires_at: Instant,
}

#[derive(Debug, Deserialize)]
struct TokenEndpointResponse {
    access_token: String,
    #[serde(default = "default_expires_in")]
    expires_in: u64,
    refresh_token: Option<String>,
}

fn default_expires_in() -> u64 {
    3500
}

#[derive(Debug, Deserialize)]
struct AboutResponse {
    user: Option<AboutUser>,
}

#[derive(Debug, Deserialize)]
struct AboutUser {
    #[serde(rename = "emailAddress")]
    email_address: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DriveFile {
    pub id: String,
    pub name: String,
    #[serde(rename = "mimeType")]
    pub mime_type: String,
    pub size: Option<String>,
    #[serde(default)]
    pub parents: Option<Vec<String>>,
    #[serde(rename = "videoMediaMetadata")]
    pub video_media_metadata: Option<DriveVideoMetadata>,
    #[serde(rename = "thumbnailLink")]
    pub thumbnail_link: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DriveUploadedFile {
    pub id: String,
    pub name: Option<String>,
    pub size: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DriveVideoMetadata {
    pub width: Option<i32>,
    pub height: Option<i32>,
    #[serde(rename = "durationMillis")]
    pub duration_millis: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DriveFilesListResponse {
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
    #[serde(default)]
    files: Vec<DriveFile>,
}

#[derive(Debug, Deserialize)]
struct DriveStartPageTokenResponse {
    #[serde(rename = "startPageToken")]
    start_page_token: String,
}

#[derive(Debug, Deserialize)]
struct DriveChangesListResponse {
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
    #[serde(rename = "newStartPageToken")]
    new_start_page_token: Option<String>,
    #[serde(default)]
    changes: Vec<DriveChangeItem>,
}

#[derive(Debug, Deserialize)]
struct DriveChangeItem {
    #[serde(default)]
    removed: bool,
    file: Option<DriveChangeFile>,
}

#[derive(Debug, Deserialize)]
struct DriveChangeFile {
    name: Option<String>,
    #[serde(rename = "mimeType")]
    mime_type: Option<String>,
    #[serde(default)]
    trashed: bool,
}

#[derive(Debug, Serialize)]
struct ServiceAccountClaims<'a> {
    iss: &'a str,
    scope: &'a str,
    aud: &'a str,
    iat: usize,
    exp: usize,
}

/// Native Google Drive API v3 client with automatic token refresh, zero FUSE overhead,
/// and direct HTTP 206 Range streaming support for 1GB RAM Armbian STBs.
pub struct GoogleDriveService {
    http: Client,
    pool: SqlitePool,
    creds: Mutex<Option<GoogleDriveCredentials>>,
    token: Mutex<Option<CachedToken>>,
}

impl GoogleDriveService {
    pub async fn init(pool: SqlitePool) -> AppResult<Self> {
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .user_agent("JellyRust/0.1 (Native Google Drive Client)")
            .build()
            .unwrap_or_else(|_| Client::new());

        let initial_creds = Self::load_initial_credentials(&pool).await?;

        Ok(Self {
            http,
            pool,
            creds: Mutex::new(initial_creds),
            token: Mutex::new(None),
        })
    }

    pub fn http(&self) -> &Client {
        &self.http
    }

    async fn load_initial_credentials(
        pool: &SqlitePool,
    ) -> AppResult<Option<GoogleDriveCredentials>> {
        // 1. Persisted SQLite credentials take precedence (configured via STB Web UI / API).
        if let Some((raw,)) = sqlx::query_as::<_, (String,)>(
            "SELECT value FROM server_meta WHERE key = ?",
        )
        .bind(GDRIVE_META_KEY)
        .fetch_optional(pool)
        .await?
        {
            if let Ok(parsed) = serde_json::from_str::<GoogleDriveCredentials>(&raw) {
                return Ok(Some(parsed));
            }
        }

        // 2. Environment variable fallback (`JELLYRUST_GDRIVE_*`).
        if let (Ok(cid), Ok(csec), Ok(rtok)) = (
            std::env::var("JELLYRUST_GDRIVE_CLIENT_ID"),
            std::env::var("JELLYRUST_GDRIVE_CLIENT_SECRET"),
            std::env::var("JELLYRUST_GDRIVE_REFRESH_TOKEN"),
        ) {
            if !cid.trim().is_empty() && !csec.trim().is_empty() && !rtok.trim().is_empty() {
                return Ok(Some(GoogleDriveCredentials::OAuth2 {
                    client_id: cid.trim().to_string(),
                    client_secret: csec.trim().to_string(),
                    refresh_token: rtok.trim().to_string(),
                }));
            }
        }

        if let Ok(sa_path) = std::env::var("JELLYRUST_GDRIVE_SERVICE_ACCOUNT_PATH") {
            let trimmed = sa_path.trim();
            if !trimmed.is_empty() {
                if let Ok(raw) = tokio::fs::read_to_string(trimmed).await {
                    if let Ok(sa) = serde_json::from_str::<ServiceAccountJson>(&raw) {
                        return Ok(Some(GoogleDriveCredentials::ServiceAccount {
                            client_email: sa.client_email,
                            private_key: sa.private_key,
                            token_uri: sa.token_uri.unwrap_or_else(default_token_uri),
                        }));
                    }
                }
            }
        }

        Ok(None)
    }

    pub async fn save_credentials(&self, creds: GoogleDriveCredentials) -> AppResult<()> {
        let json = serde_json::to_string(&creds)
            .map_err(|e| AppError::Internal(format!("Failed to serialize Drive credentials: {e}")))?;
        sqlx::query(
            r#"
            INSERT INTO server_meta (key, value) VALUES (?, ?)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            "#,
        )
        .bind(GDRIVE_META_KEY)
        .bind(&json)
        .execute(&self.pool)
        .await?;

        *self.creds.lock().await = Some(creds);
        *self.token.lock().await = None;
        Ok(())
    }

    pub async fn clear_credentials(&self) -> AppResult<()> {
        sqlx::query("DELETE FROM server_meta WHERE key = ?")
            .bind(GDRIVE_META_KEY)
            .execute(&self.pool)
            .await?;
        *self.creds.lock().await = None;
        *self.token.lock().await = None;
        Ok(())
    }

    pub async fn invalidate_token(&self) {
        *self.token.lock().await = None;
    }

    pub fn build_oauth_consent_url(client_id: &str, redirect_uri: &str) -> String {
        let encoded_scope = "https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive";
        let encoded_redirect = url_encode_component(redirect_uri);
        let encoded_client = url_encode_component(client_id.trim());
        format!(
            "https://accounts.google.com/o/oauth2/v2/auth?client_id={encoded_client}&redirect_uri={encoded_redirect}&response_type=code&scope={encoded_scope}&access_type=offline&prompt=consent"
        )
    }

    pub async fn exchange_oauth_code(
        &self,
        client_id: &str,
        client_secret: &str,
        code: &str,
        redirect_uri: &str,
    ) -> AppResult<String> {
        let resp = self
            .http
            .post("https://oauth2.googleapis.com/token")
            .form(&[
                ("code", code.trim()),
                ("client_id", client_id.trim()),
                ("client_secret", client_secret.trim()),
                ("redirect_uri", redirect_uri.trim()),
                ("grant_type", "authorization_code"),
            ])
            .send()
            .await
            .map_err(|e| AppError::BadRequest(format!("OAuth2 token exchange failed: {e}")))?;

        if !resp.status().is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::BadRequest(format!(
                "Google OAuth2 rejected authorization code: {text}"
            )));
        }

        let parsed: TokenEndpointResponse = resp
            .json()
            .await
            .map_err(|e| AppError::Internal(format!("Invalid OAuth2 token response: {e}")))?;

        let refresh = parsed.refresh_token.ok_or_else(|| {
            AppError::BadRequest(
                "Google did not return a refresh_token. Ensure prompt=consent & access_type=offline."
                    .into(),
            )
        })?;

        Ok(refresh)
    }

    pub async fn get_access_token(&self) -> AppResult<String> {
        // Fast path: return cached access token if valid for > 60 seconds.
        {
            let guard = self.token.lock().await;
            if let Some(cached) = &*guard {
                if cached.expires_at > Instant::now() + Duration::from_secs(60) {
                    return Ok(cached.access_token.clone());
                }
            }
        }

        let creds = self.creds.lock().await.clone().ok_or_else(|| {
            AppError::BadRequest(
                "Google Drive belum dikonfigurasi. Atur OAuth2 atau Service Account di halaman Setup STB."
                    .into(),
            )
        })?;

        let (access_token, expires_in) = match creds {
            GoogleDriveCredentials::OAuth2 {
                client_id,
                client_secret,
                refresh_token,
            } => {
                let resp = self
                    .http
                    .post("https://oauth2.googleapis.com/token")
                    .form(&[
                        ("client_id", client_id.as_str()),
                        ("client_secret", client_secret.as_str()),
                        ("refresh_token", refresh_token.as_str()),
                        ("grant_type", "refresh_token"),
                    ])
                    .send()
                    .await
                    .map_err(|e| {
                        AppError::ServiceUnavailable(format!(
                            "Failed to reach Google OAuth2 endpoint: {e}"
                        ))
                    })?;

                if !resp.status().is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(AppError::Unauthorized(format!(
                        "Google Drive OAuth2 refresh failed: {body}"
                    )));
                }

                let tok: TokenEndpointResponse = resp.json().await.map_err(|e| {
                    AppError::Internal(format!("Invalid Google OAuth2 response: {e}"))
                })?;
                (tok.access_token, tok.expires_in)
            }
            GoogleDriveCredentials::ServiceAccount {
                client_email,
                private_key,
                token_uri,
            } => {
                let now = Utc::now().timestamp() as usize;
                let claims = ServiceAccountClaims {
                    iss: &client_email,
                    scope: GDRIVE_SCOPE,
                    aud: &token_uri,
                    iat: now,
                    exp: now + 3600,
                };
                let key = EncodingKey::from_rsa_pem(private_key.as_bytes()).map_err(|e| {
                    AppError::BadRequest(format!("Invalid Service Account RSA private key: {e}"))
                })?;
                let assertion = encode(&Header::new(Algorithm::RS256), &claims, &key).map_err(
                    |e| AppError::Internal(format!("Failed to sign Service Account JWT: {e}")),
                )?;

                let resp = self
                    .http
                    .post(&token_uri)
                    .form(&[
                        ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                        ("assertion", assertion.as_str()),
                    ])
                    .send()
                    .await
                    .map_err(|e| {
                        AppError::ServiceUnavailable(format!(
                            "Failed to reach Google Service Account token URI: {e}"
                        ))
                    })?;

                if !resp.status().is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(AppError::Unauthorized(format!(
                        "Google Drive Service Account auth failed: {body}"
                    )));
                }

                let tok: TokenEndpointResponse = resp.json().await.map_err(|e| {
                    AppError::Internal(format!("Invalid Google Service Account response: {e}"))
                })?;
                (tok.access_token, tok.expires_in)
            }
        };

        let expires_at = Instant::now() + Duration::from_secs(expires_in.max(120));
        *self.token.lock().await = Some(CachedToken {
            access_token: access_token.clone(),
            expires_at,
        });

        Ok(access_token)
    }

    pub async fn status(&self, verify_remote: bool) -> GoogleDriveStatusDto {
        let creds = self.creds.lock().await.clone();
        match creds {
            None => GoogleDriveStatusDto {
                configured: false,
                auth_mode: "none".into(),
                account_email: None,
                has_client_id: false,
            },
            Some(GoogleDriveCredentials::OAuth2 { client_id, .. }) => {
                let email = if verify_remote {
                    self.fetch_about_email().await.ok().flatten()
                } else {
                    None
                };
                GoogleDriveStatusDto {
                    configured: true,
                    auth_mode: "oauth2".into(),
                    account_email: email,
                    has_client_id: !client_id.is_empty(),
                }
            }
            Some(GoogleDriveCredentials::ServiceAccount { client_email, .. }) => {
                GoogleDriveStatusDto {
                    configured: true,
                    auth_mode: "service_account".into(),
                    account_email: Some(client_email),
                    has_client_id: false,
                }
            }
        }
    }

    pub async fn fetch_about_email(&self) -> AppResult<Option<String>> {
        let token = self.get_access_token().await?;
        let resp = self
            .http
            .get("https://www.googleapis.com/drive/v3/about")
            .query(&[("fields", "user(emailAddress)")])
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("Google Drive request failed: {e}")))?;

        if !resp.status().is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::Unauthorized(format!(
                "Google Drive verification failed: {text}"
            )));
        }

        let about: AboutResponse = resp
            .json()
            .await
            .map_err(|e| AppError::Internal(format!("Invalid Drive about response: {e}")))?;
        Ok(about.user.and_then(|u| u.email_address))
    }

    pub async fn list_children(&self, folder_id: &str) -> AppResult<Vec<DriveFile>> {
        let token = self.get_access_token().await?;
        let mut all = Vec::new();
        let mut page_token: Option<String> = None;
        let query = format!("'{}' in parents and trashed = false", folder_id.replace('\'', "\\'"));

        loop {
            let mut req = self
                .http
                .get("https://www.googleapis.com/drive/v3/files")
                .bearer_auth(&token)
                .query(&[
                    ("q", query.as_str()),
                    ("pageSize", "200"),
                    ("supportsAllDrives", "true"),
                    ("includeItemsFromAllDrives", "true"),
                    (
                        "fields",
                        "nextPageToken,files(id,name,mimeType,size,parents,videoMediaMetadata,thumbnailLink)",
                    ),
                ]);

            if let Some(pt) = &page_token {
                req = req.query(&[("pageToken", pt.as_str())]);
            }

            let resp = req.send().await.map_err(|e| {
                AppError::ServiceUnavailable(format!("Google Drive list failed: {e}"))
            })?;

            if !resp.status().is_success() {
                let text = resp.text().await.unwrap_or_default();
                return Err(AppError::BadRequest(format!(
                    "Google Drive API error listing folder '{folder_id}': {text}"
                )));
            }

            let page: DriveFilesListResponse = resp.json().await.map_err(|e| {
                AppError::Internal(format!("Invalid Drive files.list response: {e}"))
            })?;
            all.extend(page.files);

            if let Some(next) = page.next_page_token {
                page_token = Some(next);
            } else {
                break;
            }
        }

        Ok(all)
    }

    pub async fn list_folders(&self, parent_id: &str) -> AppResult<Vec<GoogleDriveFolderDto>> {
        let token = self.get_access_token().await?;
        let query = format!(
            "'{}' in parents and mimeType = '{}' and trashed = false",
            parent_id.replace('\'', "\\'"),
            GDRIVE_FOLDER_MIME
        );

        let resp = self
            .http
            .get("https://www.googleapis.com/drive/v3/files")
            .bearer_auth(&token)
            .query(&[
                ("q", query.as_str()),
                ("pageSize", "100"),
                ("orderBy", "name"),
                ("supportsAllDrives", "true"),
                ("includeItemsFromAllDrives", "true"),
                ("fields", "files(id,name,mimeType)"),
            ])
            .send()
            .await
            .map_err(|e| {
                AppError::ServiceUnavailable(format!("Google Drive list folders failed: {e}"))
            })?;

        if !resp.status().is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::BadRequest(format!(
                "Google Drive API error listing folders: {text}"
            )));
        }

        let page: DriveFilesListResponse = resp
            .json()
            .await
            .map_err(|e| AppError::Internal(format!("Invalid Drive folders response: {e}")))?;

        Ok(page
            .files
            .into_iter()
            .map(|f| GoogleDriveFolderDto {
                gdrive_uri: format!("{GDRIVE_PREFIX}{}", f.id),
                id: f.id,
                name: f.name,
            })
            .collect())
    }

    pub async fn download_text_file(&self, file_id: &str, max_bytes: usize) -> AppResult<String> {
        let token = self.get_access_token().await?;
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{file_id}?alt=media&supportsAllDrives=true"
        );
        let resp = self
            .http
            .get(&url)
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| {
                AppError::ServiceUnavailable(format!("Google Drive subtitle fetch failed: {e}"))
            })?;

        if !resp.status().is_success() {
            return Err(AppError::NotFound(format!(
                "Google Drive file '{file_id}' could not be downloaded ({})",
                resp.status()
            )));
        }

        let bytes = resp.bytes().await.map_err(|e| {
            AppError::Internal(format!("Failed reading Google Drive subtitle stream: {e}"))
        })?;
        if bytes.len() > max_bytes {
            return Err(AppError::BadRequest(
                "Subtitle file exceeds maximum allowed size".into(),
            ));
        }

        Ok(String::from_utf8_lossy(&bytes).to_string())
    }

    pub async fn download_bytes(
        &self,
        file_id: &str,
        max_bytes: usize,
    ) -> AppResult<(Vec<u8>, String)> {
        let token = self.get_access_token().await?;
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{file_id}?alt=media&supportsAllDrives=true"
        );
        let resp = self
            .http
            .get(&url)
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| {
                AppError::ServiceUnavailable(format!("Google Drive binary fetch failed: {e}"))
            })?;

        if !resp.status().is_success() {
            return Err(AppError::NotFound(format!(
                "Google Drive file '{file_id}' could not be downloaded ({})",
                resp.status()
            )));
        }

        if let Some(len) = resp.content_length() {
            if len as usize > max_bytes {
                return Err(AppError::BadRequest(
                    "Google Drive file exceeds maximum allowed cache size".into(),
                ));
            }
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/jpeg")
            .to_string();

        let bytes = resp.bytes().await.map_err(|e| {
            AppError::Internal(format!("Failed reading Google Drive file bytes: {e}"))
        })?;
        if bytes.len() > max_bytes {
            return Err(AppError::BadRequest(
                "Google Drive file exceeds maximum allowed cache size".into(),
            ));
        }

        Ok((bytes.to_vec(), content_type))
    }

    pub async fn is_configured(&self) -> bool {
        self.creds.lock().await.is_some()
    }

    /// Fetches the current Google Drive Changes API startPageToken (1 tiny GET call).
    pub async fn get_changes_start_page_token(&self) -> AppResult<String> {
        let token = self.get_access_token().await?;
        let url = "https://www.googleapis.com/drive/v3/changes/startPageToken?supportsAllDrives=true";
        let resp = self
            .http
            .get(url)
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| {
                AppError::ServiceUnavailable(format!(
                    "Google Drive startPageToken request failed: {e}"
                ))
            })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::ServiceUnavailable(format!(
                "Google Drive startPageToken failed ({status}): {body}"
            )));
        }

        let data: DriveStartPageTokenResponse = resp.json().await.map_err(|e| {
            AppError::Internal(format!("Invalid Google Drive startPageToken JSON: {e}"))
        })?;
        Ok(data.start_page_token)
    }

    /// Checks Google Drive changes since `page_token` (up to 10 pages per tick).
    /// Returns `(has_relevant_media_or_folder_changes, next_start_page_token)`.
    pub async fn check_changes_since(&self, page_token: &str) -> AppResult<(bool, String)> {
        let token = self.get_access_token().await?;
        let mut cursor = page_token.to_string();
        let mut has_relevant = false;
        let mut new_start: Option<String> = None;

        for _ in 0..10 {
            let encoded_tok = url_encode_component(&cursor);
            let url = format!(
                "https://www.googleapis.com/drive/v3/changes?pageToken={encoded_tok}&includeItemsFromAllDrives=true&supportsAllDrives=true&pageSize=100&fields=nextPageToken,newStartPageToken,changes(removed,file(name,mimeType,trashed))"
            );
            let resp = self
                .http
                .get(&url)
                .bearer_auth(&token)
                .send()
                .await
                .map_err(|e| {
                    AppError::ServiceUnavailable(format!("Google Drive changes check failed: {e}"))
                })?;

            if !resp.status().is_success() {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                return Err(AppError::ServiceUnavailable(format!(
                    "Google Drive changes.list failed ({status}): {body}"
                )));
            }

            let page: DriveChangesListResponse = resp.json().await.map_err(|e| {
                AppError::Internal(format!("Invalid Google Drive changes JSON: {e}"))
            })?;

            if !has_relevant {
                for ch in &page.changes {
                    if is_relevant_drive_change(ch) {
                        has_relevant = true;
                        break;
                    }
                }
            }

            if let Some(tok) = page.new_start_page_token {
                new_start = Some(tok);
                break;
            }
            if let Some(next) = page.next_page_token {
                cursor = next;
            } else {
                break;
            }
        }

        let final_token = new_start.unwrap_or(cursor);
        Ok((has_relevant, final_token))
    }

    pub async fn get_file_metadata(&self, file_id: &str) -> AppResult<DriveFile> {
        let token = self.get_access_token().await?;
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{file_id}?supportsAllDrives=true&fields=id,name,mimeType,size,parents,videoMediaMetadata,thumbnailLink"
        );
        let resp = self
            .http
            .get(&url)
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| {
                AppError::ServiceUnavailable(format!("Google Drive metadata fetch failed: {e}"))
            })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::BadRequest(format!(
                "Google Drive files.get '{file_id}' failed ({status}): {text}"
            )));
        }

        resp.json::<DriveFile>()
            .await
            .map_err(|e| AppError::Internal(format!("Invalid Drive file metadata JSON: {e}")))
    }

    pub async fn open_media_stream(
        &self,
        file_id: &str,
        range_header: Option<&str>,
    ) -> AppResult<reqwest::Response> {
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{file_id}?alt=media&supportsAllDrives=true"
        );

        let mut attempt = 0;
        let resp = loop {
            let token = self.get_access_token().await?;
            let mut req = self.http.get(&url).bearer_auth(&token);
            if let Some(range) = range_header {
                req = req.header(reqwest::header::RANGE, range);
            }
            let r = req.send().await.map_err(|e| {
                AppError::ServiceUnavailable(format!("Google Drive stream request failed: {e}"))
            })?;
            if r.status() == reqwest::StatusCode::UNAUTHORIZED && attempt == 0 {
                attempt += 1;
                self.invalidate_token().await;
                continue;
            }
            break r;
        };

        let status = resp.status();
        if !status.is_success() && status != reqwest::StatusCode::PARTIAL_CONTENT {
            if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
                return Err(AppError::RangeNotSatisfiable);
            }
            if status == reqwest::StatusCode::NOT_FOUND {
                return Err(AppError::NotFound(format!(
                    "Google Drive file '{file_id}' not found or no access"
                )));
            }
            let err_body = resp.text().await.unwrap_or_default();
            return Err(AppError::ServiceUnavailable(format!(
                "Google Drive stream returned {status}: {err_body}"
            )));
        }

        Ok(resp)
    }

    pub async fn download_range_bytes(
        &self,
        file_id: &str,
        start: u64,
        end_inclusive: u64,
    ) -> AppResult<Vec<u8>> {
        let range = format!("bytes={start}-{end_inclusive}");
        let resp = self.open_media_stream(file_id, Some(&range)).await?;
        let bytes = resp.bytes().await.map_err(|e| {
            AppError::ServiceUnavailable(format!("Failed reading Drive range bytes: {e}"))
        })?;
        Ok(bytes.to_vec())
    }

    /// Initiates a Google Drive API v3 Resumable Upload session and returns the session `Location` URI.
    pub async fn initiate_resumable_upload(
        &self,
        parent_id: &str,
        name: &str,
        mime_type: &str,
        total_bytes: u64,
    ) -> AppResult<String> {
        let token = self.get_access_token().await?;
        let url = "https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&supportsAllDrives=true&fields=id,name,size";
        let meta = serde_json::json!({
            "name": name,
            "parents": [parent_id],
            "mimeType": mime_type,
        });

        let resp = self
            .http
            .post(url)
            .bearer_auth(&token)
            .header("X-Upload-Content-Type", mime_type)
            .header("X-Upload-Content-Length", total_bytes.to_string())
            .json(&meta)
            .send()
            .await
            .map_err(|e| {
                AppError::ServiceUnavailable(format!(
                    "Google Drive initiate resumable upload failed: {e}"
                ))
            })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::BadRequest(format!(
                "Google Drive upload init failed ({status}): {text}"
            )));
        }

        let location = resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .ok_or_else(|| {
                AppError::Internal("Google Drive did not return resumable upload Location URI".into())
            })?;

        Ok(location)
    }

    /// Uploads a single chunk to an active Google Drive resumable upload session URI.
    /// Returns `Ok(None)` on HTTP `308 Resume Incomplete`, or `Ok(Some(DriveUploadedFile))` on completion (`200`/`201`).
    pub async fn upload_resumable_chunk(
        &self,
        session_uri: &str,
        start: u64,
        total_bytes: u64,
        chunk: Vec<u8>,
    ) -> AppResult<Option<DriveUploadedFile>> {
        if chunk.is_empty() {
            return Ok(None);
        }
        let end = start + (chunk.len() as u64) - 1;
        let content_range = format!("bytes {start}-{end}/{total_bytes}");
        let content_len = chunk.len().to_string();

        let mut last_err = String::new();
        for attempt in 0..3 {
            let resp = self
                .http
                .put(session_uri)
                .header(reqwest::header::CONTENT_LENGTH, &content_len)
                .header(reqwest::header::CONTENT_RANGE, &content_range)
                .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                .body(chunk.clone())
                .send()
                .await;

            match resp {
                Ok(r) => {
                    let code = r.status().as_u16();
                    if code == 308 {
                        return Ok(None);
                    }
                    if r.status().is_success() {
                        let uploaded = r.json::<DriveUploadedFile>().await.map_err(|e| {
                            AppError::Internal(format!("Invalid Drive upload completion JSON: {e}"))
                        })?;
                        return Ok(Some(uploaded));
                    }
                    let body = r.text().await.unwrap_or_default();
                    last_err = format!("HTTP {code}: {body}");
                    if code == 401 || code == 403 || code == 404 {
                        break;
                    }
                }
                Err(e) => {
                    last_err = e.to_string();
                }
            }
            if attempt < 2 {
                tokio::time::sleep(Duration::from_secs(2u64.pow(attempt as u32))).await;
            }
        }

        Err(AppError::ServiceUnavailable(format!(
            "Google Drive chunk upload failed ({content_range}): {last_err}"
        )))
    }

    /// Uploads a small buffer (e.g. encrypted `.srt`/`.vtt`/`.nfo`/poster) in one resumable request.
    pub async fn upload_small_bytes(
        &self,
        parent_id: &str,
        name: &str,
        mime_type: &str,
        bytes: Vec<u8>,
    ) -> AppResult<DriveUploadedFile> {
        let total = bytes.len() as u64;
        let uri = self
            .initiate_resumable_upload(parent_id, name, mime_type, total)
            .await?;
        let uploaded = self
            .upload_resumable_chunk(&uri, 0, total, bytes)
            .await?
            .ok_or_else(|| {
                AppError::Internal("Small Drive upload did not finish in single chunk".into())
            })?;
        Ok(uploaded)
    }

    /// Moves a Google Drive file to Trash (recoverable for 30 days).
    pub async fn trash_file(&self, file_id: &str) -> AppResult<()> {
        let token = self.get_access_token().await?;
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{file_id}?supportsAllDrives=true"
        );
        let resp = self
            .http
            .patch(&url)
            .bearer_auth(&token)
            .json(&serde_json::json!({ "trashed": true }))
            .send()
            .await
            .map_err(|e| AppError::ServiceUnavailable(format!("Google Drive trash failed: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::BadRequest(format!(
                "Google Drive trash '{file_id}' failed ({status}): {text}"
            )));
        }
        Ok(())
    }

    /// Permanently deletes a Google Drive file (frees quota immediately).
    pub async fn delete_file_permanently(&self, file_id: &str) -> AppResult<()> {
        let token = self.get_access_token().await?;
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{file_id}?supportsAllDrives=true"
        );
        let resp = self
            .http
            .delete(&url)
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| {
                AppError::ServiceUnavailable(format!("Google Drive delete failed: {e}"))
            })?;

        if !resp.status().is_success() && resp.status() != reqwest::StatusCode::NOT_FOUND {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::BadRequest(format!(
                "Google Drive delete '{file_id}' failed ({status}): {text}"
            )));
        }
        Ok(())
    }

    /// Renames a Google Drive file or folder.
    pub async fn rename_file(&self, file_id: &str, new_name: &str) -> AppResult<()> {
        let token = self.get_access_token().await?;
        let url = format!(
            "https://www.googleapis.com/drive/v3/files/{file_id}?supportsAllDrives=true"
        );
        let resp = self
            .http
            .patch(&url)
            .bearer_auth(&token)
            .json(&serde_json::json!({ "name": new_name }))
            .send()
            .await
            .map_err(|e| {
                AppError::ServiceUnavailable(format!("Google Drive rename failed: {e}"))
            })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::BadRequest(format!(
                "Google Drive rename '{file_id}' failed ({status}): {text}"
            )));
        }
        Ok(())
    }
}

fn is_relevant_drive_change(ch: &DriveChangeItem) -> bool {
    if ch.removed {
        return true;
    }
    let Some(file) = &ch.file else {
        return true;
    };
    if file.trashed {
        return true;
    }
    if let Some(mime) = file.mime_type.as_deref() {
        if mime == GDRIVE_FOLDER_MIME
            || mime.starts_with("video/")
            || mime.starts_with("audio/")
            || mime.starts_with("image/")
        {
            return true;
        }
    }
    if let Some(name) = file.name.as_deref() {
        let lower = name.to_lowercase();
        if lower.starts_with("jrv1_") || lower.ends_with(".jrv1") {
            return true;
        }
        for ext in [
            ".mkv", ".mp4", ".m4v", ".webm", ".mov", ".avi", ".ts", ".m2ts", ".wmv", ".flv",
            ".mpg", ".mpeg", ".srt", ".vtt", ".ass", ".ssa", ".sub", ".nfo", ".jpg", ".jpeg",
            ".png", ".webp",
        ] {
            if lower.ends_with(ext) {
                return true;
            }
        }
    }
    false
}

fn url_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{extract_gdrive_file_id, parse_gdrive_folder_id, GoogleDriveService};

    #[test]
    fn parses_gdrive_uris_and_share_urls() {
        assert_eq!(
            parse_gdrive_folder_id("gdrive://1AbCdEfGhIjK").as_deref(),
            Some("1AbCdEfGhIjK")
        );
        assert_eq!(
            parse_gdrive_folder_id("gdrive://root").as_deref(),
            Some("root")
        );
        assert_eq!(
            parse_gdrive_folder_id(
                "https://drive.google.com/drive/folders/1XyZ_987-abc?usp=sharing"
            )
            .as_deref(),
            Some("1XyZ_987-abc")
        );
        assert_eq!(
            parse_gdrive_folder_id(
                "https://drive.google.com/drive/u/0/folders/1MultiAccountId/view"
            )
            .as_deref(),
            Some("1MultiAccountId")
        );
        assert_eq!(
            parse_gdrive_folder_id("https://drive.google.com/open?id=1OpenLinkId").as_deref(),
            Some("1OpenLinkId")
        );
        assert_eq!(parse_gdrive_folder_id("/mnt/hdd/Movies"), None);
    }

    #[test]
    fn extracts_file_id_and_builds_consent_url() {
        assert_eq!(extract_gdrive_file_id("gdrive://file_123"), Some("file_123"));
        assert_eq!(extract_gdrive_file_id("/local/movie.mp4"), None);

        let url = GoogleDriveService::build_oauth_consent_url(
            "123.apps.googleusercontent.com",
            "http://localhost",
        );
        assert!(url.contains("accounts.google.com/o/oauth2/v2/auth"));
        assert!(url.contains("access_type=offline"));
        assert!(url.contains("auth%2Fdrive"));
    }
}
