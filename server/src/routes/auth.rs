use axum::{extract::State, Json};
use chrono::{DateTime, Utc};
use jellyrust_core::{
    ApiKeyDto, AuthResponse, AuthenticateRequest, CreateApiKeyRequest, RegisterRequest, UserDto,
};

use crate::{
    auth::{hash_password, issue_jwt, verify_password, AuthUser},
    error::{AppError, AppResult},
    state::AppState,
};

pub async fn register(
    State(state): State<AppState>,
    Json(req): Json<RegisterRequest>,
) -> AppResult<Json<AuthResponse>> {
    let username = req.username.trim();
    if username.len() < 2 || req.password.len() < 4 {
        return Err(AppError::BadRequest(
            "Username must be >= 2 chars and password >= 4 chars".into(),
        ));
    }

    let existing = sqlx::query_as::<_, (String,)>("SELECT id FROM users WHERE username = ?")
        .bind(username)
        .fetch_optional(&state.pool)
        .await?;
    if existing.is_some() {
        return Err(AppError::Conflict("Username already exists".into()));
    }

    // First user registered becomes server admin.
    let (user_count,) = sqlx::query_as::<_, (i64,)>("SELECT COUNT(*) FROM users")
        .fetch_one(&state.pool)
        .await?;
    let is_admin = user_count == 0;

    let id = uuid::Uuid::new_v4().to_string();
    let password_hash = hash_password(&req.password)?;
    let now = Utc::now();

    sqlx::query(
        "INSERT INTO users (id, username, password_hash, is_admin, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(username)
    .bind(&password_hash)
    .bind(if is_admin { 1 } else { 0 })
    .bind(now.to_rfc3339())
    .execute(&state.pool)
    .await?;

    let token = issue_jwt(&state.config.jwt_secret, &id, username, is_admin)?;

    Ok(Json(AuthResponse {
        user: UserDto {
            id,
            username: username.to_string(),
            is_admin,
            created_at: now,
        },
        access_token: token,
        token_type: "Bearer".into(),
        server_id: state.server_id.clone(),
    }))
}

pub async fn authenticate_by_name(
    State(state): State<AppState>,
    Json(req): Json<AuthenticateRequest>,
) -> AppResult<Json<AuthResponse>> {
    let row = sqlx::query_as::<_, (String, String, String, i64, String)>(
        "SELECT id, username, password_hash, is_admin, created_at FROM users WHERE username = ?",
    )
    .bind(req.username.trim())
    .fetch_optional(&state.pool)
    .await?;

    let Some((id, username, password_hash, is_admin_int, created_at_str)) = row else {
        return Err(AppError::Unauthorized("Invalid username or password".into()));
    };

    if !verify_password(&req.password, &password_hash)? {
        return Err(AppError::Unauthorized("Invalid username or password".into()));
    }

    let is_admin = is_admin_int != 0;
    let created_at = DateTime::parse_from_rfc3339(&created_at_str)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());
    let token = issue_jwt(&state.config.jwt_secret, &id, &username, is_admin)?;

    Ok(Json(AuthResponse {
        user: UserDto {
            id,
            username,
            is_admin,
            created_at,
        },
        access_token: token,
        token_type: "Bearer".into(),
        server_id: state.server_id.clone(),
    }))
}

pub async fn me(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<UserDto>> {
    let row = sqlx::query_as::<_, (String, String, i64, String)>(
        "SELECT id, username, is_admin, created_at FROM users WHERE id = ?",
    )
    .bind(&auth.user_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((id, username, is_admin_int, created_at_str)) = row else {
        return Err(AppError::NotFound("User not found".into()));
    };

    let created_at = DateTime::parse_from_rfc3339(&created_at_str)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());

    Ok(Json(UserDto {
        id,
        username,
        is_admin: is_admin_int != 0,
        created_at,
    }))
}

pub async fn create_api_key(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<CreateApiKeyRequest>,
) -> AppResult<Json<ApiKeyDto>> {
    let label = req.label.trim();
    if label.is_empty() {
        return Err(AppError::BadRequest("API key label cannot be empty".into()));
    }

    let id = uuid::Uuid::new_v4().to_string();
    let key_value = format!(
        "jr_{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let now = Utc::now();

    sqlx::query(
        "INSERT INTO api_keys (id, user_id, label, key_value, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&auth.user_id)
    .bind(label)
    .bind(&key_value)
    .bind(now.to_rfc3339())
    .execute(&state.pool)
    .await?;

    Ok(Json(ApiKeyDto {
        id,
        label: label.to_string(),
        key: key_value,
        created_at: now,
    }))
}
