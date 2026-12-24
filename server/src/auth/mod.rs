use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Algorithm, Argon2, Params, Version,
};
use axum::{
    async_trait,
    extract::FromRequestParts,
    http::{header, request::Parts},
};
use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};

use crate::{
    error::{AppError, AppResult},
    state::AppState,
};

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub username: String,
    pub is_admin: bool,
    pub exp: usize,
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user_id: String,
    pub username: String,
    pub is_admin: bool,
    pub raw_token: String,
}

fn low_mem_argon2() -> Argon2<'static> {
    // 8 MiB memory cost, 2 iterations, 1 lane: safe for 1GB RAM Cortex-A53 Armbian STBs
    // without causing OOM spikes on concurrent logins.
    let params = Params::new(8192, 2, 1, None).unwrap_or_default();
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

pub fn hash_password(password: &str) -> AppResult<String> {
    let salt = SaltString::generate(&mut OsRng);
    low_mem_argon2()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AppError::Internal(format!("Password hashing failed: {e}")))
}

pub fn verify_password(password: &str, hash: &str) -> AppResult<bool> {
    let parsed = PasswordHash::new(hash)
        .map_err(|e| AppError::Internal(format!("Invalid stored password hash: {e}")))?;
    Ok(Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok())
}

pub fn issue_jwt(
    secret: &str,
    user_id: &str,
    username: &str,
    is_admin: bool,
) -> AppResult<String> {
    let exp = (Utc::now() + Duration::days(30)).timestamp() as usize;
    let claims = Claims {
        sub: user_id.to_string(),
        username: username.to_string(),
        is_admin,
        exp,
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|e| AppError::Internal(format!("Failed to issue token: {e}")))
}

pub fn verify_jwt(secret: &str, token: &str) -> Option<Claims> {
    decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )
    .ok()
    .map(|data| data.claims)
}

fn extract_token_from_parts(parts: &Parts) -> Option<String> {
    if let Some(auth_val) = parts.headers.get(header::AUTHORIZATION) {
        if let Ok(auth_str) = auth_val.to_str() {
            if let Some(bearer) = auth_str.strip_prefix("Bearer ") {
                let trimmed = bearer.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
            // Also support Jellyfin's `MediaBrowser Token="..."` header style.
            if let Some(idx) = auth_str.find("Token=\"") {
                let rest = &auth_str[idx + 7..];
                if let Some(end) = rest.find('"') {
                    let tok = rest[..end].trim();
                    if !tok.is_empty() {
                        return Some(tok.to_string());
                    }
                }
            }
        }
    }

    if let Some(emby_tok) = parts.headers.get("X-Emby-Token") {
        if let Ok(tok) = emby_tok.to_str() {
            let trimmed = tok.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }

    // Fallback to `?api_key=` or `?token=` query parameter (used by native <video>, HLS, and AVPlayer).
    if let Some(query) = parts.uri.query() {
        for pair in query.split('&') {
            let mut kv = pair.splitn(2, '=');
            let k = kv.next().unwrap_or_default();
            let v = kv.next().unwrap_or_default();
            if (k == "api_key" || k == "token") && !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }

    None
}

#[async_trait]
impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let token = extract_token_from_parts(parts)
            .ok_or_else(|| AppError::Unauthorized("Missing authentication token".into()))?;

        // 1. Try JWT validation first.
        if let Some(claims) = verify_jwt(&state.config.jwt_secret, &token) {
            return Ok(AuthUser {
                user_id: claims.sub,
                username: claims.username,
                is_admin: claims.is_admin,
                raw_token: token,
            });
        }

        // 2. Fallback to persistent API keys table.
        let row = sqlx::query_as::<_, (String, String, i64)>(
            r#"
            SELECT u.id, u.username, u.is_admin
            FROM api_keys k
            JOIN users u ON u.id = k.user_id
            WHERE k.key_value = ?
            "#,
        )
        .bind(&token)
        .fetch_optional(&state.pool)
        .await?;

        if let Some((user_id, username, is_admin)) = row {
            return Ok(AuthUser {
                user_id,
                username,
                is_admin: is_admin != 0,
                raw_token: token,
            });
        }

        Err(AppError::Unauthorized(
            "Invalid or expired authentication token".into(),
        ))
    }
}
