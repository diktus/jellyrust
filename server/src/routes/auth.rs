use axum::{
    extract::{Path, State},
    Json,
};
use chrono::{DateTime, Utc};
use jellyrust_core::{
    ApiKeyDto, AuthResponse, AuthenticateRequest, ChangePasswordRequest, CreateApiKeyRequest,
    CreateUserRequest, RegisterRequest, UpdateUserRequest, UserDto,
};
use serde::Serialize;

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

#[derive(Debug, Serialize)]
pub struct DeleteUserResponse {
    pub id: String,
    pub username: String,
    pub deleted: bool,
}

#[derive(Debug, Serialize)]
pub struct PasswordChangedResponse {
    pub updated: bool,
}

fn row_to_user_dto((id, username, is_admin_int, created_at_str): (String, String, i64, String)) -> UserDto {
    let created_at = DateTime::parse_from_rfc3339(&created_at_str)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());
    UserDto {
        id,
        username,
        is_admin: is_admin_int != 0,
        created_at,
    }
}

/// Admin: list all registered users on the server.
pub async fn list_users(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<Vec<UserDto>>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden("Admin privileges required".into()));
    }

    let rows = sqlx::query_as::<_, (String, String, i64, String)>(
        "SELECT id, username, is_admin, created_at FROM users ORDER BY is_admin DESC, created_at ASC",
    )
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(rows.into_iter().map(row_to_user_dto).collect()))
}

/// Admin: create a new user with explicit admin/standard role.
pub async fn create_user(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<CreateUserRequest>,
) -> AppResult<Json<UserDto>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden("Admin privileges required".into()));
    }

    let username = req.username.trim();
    if username.len() < 2 || req.password.len() < 4 {
        return Err(AppError::BadRequest(
            "Username minimal 2 karakter dan password minimal 4 karakter".into(),
        ));
    }

    let existing = sqlx::query_as::<_, (String,)>("SELECT id FROM users WHERE username = ?")
        .bind(username)
        .fetch_optional(&state.pool)
        .await?;
    if existing.is_some() {
        return Err(AppError::Conflict("Username sudah terdaftar".into()));
    }

    let id = uuid::Uuid::new_v4().to_string();
    let password_hash = hash_password(&req.password)?;
    let now = Utc::now();

    sqlx::query(
        "INSERT INTO users (id, username, password_hash, is_admin, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(username)
    .bind(&password_hash)
    .bind(if req.is_admin { 1 } else { 0 })
    .bind(now.to_rfc3339())
    .execute(&state.pool)
    .await?;

    Ok(Json(UserDto {
        id,
        username: username.to_string(),
        is_admin: req.is_admin,
        created_at: now,
    }))
}

/// Admin: update user username, role (`is_admin`), or reset password.
pub async fn update_user(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(target_id): Path<String>,
    Json(req): Json<UpdateUserRequest>,
) -> AppResult<Json<UserDto>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden("Admin privileges required".into()));
    }

    let existing = sqlx::query_as::<_, (String, String, i64, String)>(
        "SELECT id, username, is_admin, created_at FROM users WHERE id = ?",
    )
    .bind(&target_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((id, cur_username, cur_is_admin_int, created_at_str)) = existing else {
        return Err(AppError::NotFound("User tidak ditemukan".into()));
    };
    let cur_is_admin = cur_is_admin_int != 0;

    let new_username = match req.username {
        Some(ref u) => {
            let trimmed = u.trim();
            if trimmed.len() < 2 {
                return Err(AppError::BadRequest(
                    "Username minimal 2 karakter".into(),
                ));
            }
            if trimmed != cur_username {
                let conflict = sqlx::query_as::<_, (String,)>(
                    "SELECT id FROM users WHERE username = ? AND id != ?",
                )
                .bind(trimmed)
                .bind(&id)
                .fetch_optional(&state.pool)
                .await?;
                if conflict.is_some() {
                    return Err(AppError::Conflict("Username sudah dipakai user lain".into()));
                }
            }
            trimmed.to_string()
        }
        None => cur_username,
    };

    let new_is_admin = req.is_admin.unwrap_or(cur_is_admin);
    if cur_is_admin && !new_is_admin {
        let (admin_count,) =
            sqlx::query_as::<_, (i64,)>("SELECT COUNT(*) FROM users WHERE is_admin != 0")
                .fetch_one(&state.pool)
                .await?;
        if admin_count <= 1 {
            return Err(AppError::BadRequest(
                "Tidak bisa mencabut role Admin dari satu-satunya administrator".into(),
            ));
        }
    }

    if let Some(ref pw) = req.password {
        if !pw.is_empty() {
            if pw.len() < 4 {
                return Err(AppError::BadRequest(
                    "Password baru minimal 4 karakter".into(),
                ));
            }
            let password_hash = hash_password(pw)?;
            sqlx::query(
                "UPDATE users SET username = ?, is_admin = ?, password_hash = ? WHERE id = ?",
            )
            .bind(&new_username)
            .bind(if new_is_admin { 1 } else { 0 })
            .bind(&password_hash)
            .bind(&id)
            .execute(&state.pool)
            .await?;
        } else {
            sqlx::query("UPDATE users SET username = ?, is_admin = ? WHERE id = ?")
                .bind(&new_username)
                .bind(if new_is_admin { 1 } else { 0 })
                .bind(&id)
                .execute(&state.pool)
                .await?;
        }
    } else {
        sqlx::query("UPDATE users SET username = ?, is_admin = ? WHERE id = ?")
            .bind(&new_username)
            .bind(if new_is_admin { 1 } else { 0 })
            .bind(&id)
            .execute(&state.pool)
            .await?;
    }

    Ok(Json(row_to_user_dto((
        id,
        new_username,
        if new_is_admin { 1 } else { 0 },
        created_at_str,
    ))))
}

/// Admin: delete a user (protects against deleting oneself or the last administrator).
pub async fn delete_user(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(target_id): Path<String>,
) -> AppResult<Json<DeleteUserResponse>> {
    if !auth.is_admin {
        return Err(AppError::Forbidden("Admin privileges required".into()));
    }

    if target_id == auth.user_id {
        return Err(AppError::BadRequest(
            "Tidak dapat menghapus akun Anda sendiri yang sedang aktif".into(),
        ));
    }

    let existing = sqlx::query_as::<_, (String, i64)>(
        "SELECT username, is_admin FROM users WHERE id = ?",
    )
    .bind(&target_id)
    .fetch_optional(&state.pool)
    .await?;

    let Some((username, is_admin_int)) = existing else {
        return Err(AppError::NotFound("User tidak ditemukan".into()));
    };

    if is_admin_int != 0 {
        let (admin_count,) =
            sqlx::query_as::<_, (i64,)>("SELECT COUNT(*) FROM users WHERE is_admin != 0")
                .fetch_one(&state.pool)
                .await?;
        if admin_count <= 1 {
            return Err(AppError::BadRequest(
                "Tidak dapat menghapus satu-satunya administrator".into(),
            ));
        }
    }

    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM api_keys WHERE user_id = ?")
        .bind(&target_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM playback_progress WHERE user_id = ?")
        .bind(&target_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(&target_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    Ok(Json(DeleteUserResponse {
        id: target_id,
        username,
        deleted: true,
    }))
}

/// Authenticated user: change own password after verifying current password.
pub async fn change_my_password(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<ChangePasswordRequest>,
) -> AppResult<Json<PasswordChangedResponse>> {
    if req.new_password.len() < 4 {
        return Err(AppError::BadRequest(
            "Password baru minimal 4 karakter".into(),
        ));
    }

    let row = sqlx::query_as::<_, (String,)>("SELECT password_hash FROM users WHERE id = ?")
        .bind(&auth.user_id)
        .fetch_optional(&state.pool)
        .await?;

    let Some((current_hash,)) = row else {
        return Err(AppError::NotFound("User not found".into()));
    };

    if !verify_password(&req.current_password, &current_hash)? {
        return Err(AppError::Unauthorized("Password saat ini salah".into()));
    }

    let new_hash = hash_password(&req.new_password)?;
    sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
        .bind(&new_hash)
        .bind(&auth.user_id)
        .execute(&state.pool)
        .await?;

    Ok(Json(PasswordChangedResponse { updated: true }))
}
