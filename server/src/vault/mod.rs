pub mod crypto;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use chrono::{DateTime, Utc};
use ctr::cipher::StreamCipher;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tokio::sync::{Mutex, Notify, RwLock};

use crate::{
    debug_log,
    error::{AppError, AppResult},
    gdrive::{GoogleDriveService, GDRIVE_PREFIX},
    vault::crypto::{is_encrypted_name, Jrv1Header, VaultKeys, JRV1_HEADER_LEN},
};

const VAULT_META_KEY: &str = "vault_config_json";
/// 4 MiB upload chunk size (exact multiple of 256 KiB required by Google Drive Resumable Upload API).
/// Keeps total RAM usage under ~10 MiB even when encrypting 13+ GB movies on a 1 GB Armbian STB.
const RESUMABLE_UPLOAD_CHUNK_BYTES: usize = 4 * 1024 * 1024;
const MAX_HEADER_CACHE_ENTRIES: usize = 4096;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultStoredConfig {
    pub enabled: bool,
    pub master_key_hex: String,
    pub key_fingerprint: String,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub auto_encrypt_library_ids: Vec<String>,
    #[serde(default = "default_true")]
    pub encrypt_filenames: bool,
    #[serde(default = "default_true")]
    pub encrypt_sidecars: bool,
    /// `"trash"` (safe 30-day Drive Trash, default) or `"delete"` (permanent delete after 100% verified upload).
    #[serde(default = "default_original_action")]
    pub original_file_action: String,
}

fn default_true() -> bool {
    true
}

fn default_original_action() -> String {
    "trash".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultEncryptJob {
    pub item_id: String,
    pub library_id: String,
    pub drive_file_id: String,
    pub parent_folder_id: String,
    pub original_name: String,
    pub size_bytes: u64,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultRecentEvent {
    pub timestamp: DateTime<Utc>,
    pub item_title: String,
    pub status: String, // "ok" | "error"
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct VaultProgressSnapshot {
    pub is_running: bool,
    pub current_title: Option<String>,
    pub current_filename: Option<String>,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub queued_count: usize,
    pub completed_count: u64,
    pub failed_count: u64,
    pub needs_write_reauth: bool,
    pub last_error: Option<String>,
    pub recent_events: Vec<VaultRecentEvent>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VaultStatusDto {
    pub initialized: bool,
    pub enabled: bool,
    pub key_fingerprint: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub auto_encrypt_library_ids: Vec<String>,
    pub encrypt_filenames: bool,
    pub encrypt_sidecars: bool,
    pub original_file_action: String,
    pub encrypted_items_count: i64,
    pub plaintext_gdrive_items_count: i64,
    pub progress: VaultProgressSnapshot,
}

#[derive(Debug, Clone, Serialize)]
pub struct VaultInitResponse {
    pub recovery_code: String,
    pub key_fingerprint: String,
    pub created_at: DateTime<Utc>,
    pub status: VaultStatusDto,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateVaultConfigRequest {
    pub enabled: Option<bool>,
    pub auto_encrypt_library_ids: Option<Vec<String>>,
    pub encrypt_filenames: Option<bool>,
    pub encrypt_sidecars: Option<bool>,
    pub original_file_action: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RestoreVaultRequest {
    pub recovery_code: String,
}

struct VaultInner {
    config: Option<VaultStoredConfig>,
    keys: Option<VaultKeys>,
}

/// Native JellyRust Encryption Vault service:
/// - Zero-disk streaming AES-256-CTR with O(1) HTTP 206 Range seeking
/// - Deterministic AES-256-GCM filename encryption (`jrv1_...`) reversible to original UTF-8 names
/// - Typo-checked Recovery Code (`JRV1-XXXX-...`) for instant restore on any VPS/STB
/// - Background Auto-Encrypt queue (concurrency=1, 4 MiB streaming chunks, ~10 MiB RAM)
pub struct VaultService {
    pool: SqlitePool,
    inner: RwLock<VaultInner>,
    /// Maps Google Drive file_id -> `Some(Jrv1Header)` if vault-encrypted, or `None` if plaintext.
    header_cache: RwLock<HashMap<String, Option<Jrv1Header>>>,
    queue: Mutex<VecDeque<VaultEncryptJob>>,
    queued_drive_ids: Mutex<HashSet<String>>,
    progress: RwLock<VaultProgressSnapshot>,
    wakeup: Notify,
}

impl VaultService {
    pub async fn init(pool: SqlitePool) -> AppResult<Self> {
        let saved: Option<(String,)> =
            sqlx::query_as("SELECT value FROM server_meta WHERE key = ?")
                .bind(VAULT_META_KEY)
                .fetch_optional(&pool)
                .await?;

        let (config, keys) = match saved {
            Some((raw,)) => match serde_json::from_str::<VaultStoredConfig>(&raw) {
                Ok(cfg) => match VaultKeys::from_master_key_hex(&cfg.master_key_hex) {
                    Ok(k) => (Some(cfg), Some(k)),
                    Err(err) => {
                        tracing::error!(error = %err, "Failed to load saved vault key");
                        (None, None)
                    }
                },
                Err(err) => {
                    tracing::error!(error = %err, "Failed to parse saved vault config");
                    (None, None)
                }
            },
            None => (None, None),
        };

        Ok(Self {
            pool,
            inner: RwLock::new(VaultInner { config, keys }),
            header_cache: RwLock::new(HashMap::new()),
            queue: Mutex::new(VecDeque::new()),
            queued_drive_ids: Mutex::new(HashSet::new()),
            progress: RwLock::new(VaultProgressSnapshot::default()),
            wakeup: Notify::new(),
        })
    }

    pub async fn active_keys(&self) -> Option<VaultKeys> {
        let guard = self.inner.read().await;
        if guard.config.as_ref().map(|c| c.enabled).unwrap_or(false) {
            guard.keys.clone()
        } else {
            // Even if auto-encrypt is toggled off, keep decrypting already-encrypted files as long as a key exists!
            guard.keys.clone()
        }
    }

    pub async fn is_auto_encrypt_enabled_for_library(&self, library_id: &str) -> bool {
        let guard = self.inner.read().await;
        let Some(cfg) = guard.config.as_ref() else {
            return false;
        };
        cfg.enabled
            && guard.keys.is_some()
            && cfg.auto_encrypt_library_ids.iter().any(|id| id == library_id)
    }

    pub async fn config_snapshot(&self) -> Option<VaultStoredConfig> {
        self.inner.read().await.config.clone()
    }

    /// Initializes a brand-new 256-bit Encryption Vault (only if not already initialized, unless `force`).
    pub async fn create_new_vault(&self, force: bool) -> AppResult<VaultInitResponse> {
        {
            let guard = self.inner.read().await;
            if guard.keys.is_some() && !force {
                return Err(AppError::Conflict(
                    "Encryption Vault sudah aktif. Gunakan Recovery Code untuk memulihkan atau lihat Backup Code yang ada."
                        .into(),
                ));
            }
        }

        let keys = VaultKeys::generate();
        let now = Utc::now();
        let recovery_code = keys.to_recovery_code();
        let fingerprint = keys.fingerprint().to_string();

        let cfg = VaultStoredConfig {
            enabled: true,
            master_key_hex: keys.master_key_hex(),
            key_fingerprint: fingerprint.clone(),
            created_at: now,
            auto_encrypt_library_ids: Vec::new(),
            encrypt_filenames: true,
            encrypt_sidecars: true,
            original_file_action: default_original_action(),
        };

        self.persist_config(&cfg).await?;
        {
            let mut guard = self.inner.write().await;
            guard.config = Some(cfg);
            guard.keys = Some(keys);
        }
        self.header_cache.write().await.clear();

        debug_log::push(
            "vault",
            "INFO",
            format!("Encryption Vault baru dibuat (fingerprint={fingerprint})"),
        );

        let status = self.status().await?;
        Ok(VaultInitResponse {
            recovery_code,
            key_fingerprint: fingerprint,
            created_at: now,
            status,
        })
    }

    /// Restores an existing Encryption Vault from a `JRV1-...` Recovery Code (ideal for VPS migration!).
    pub async fn restore_from_recovery_code(&self, recovery_code: &str) -> AppResult<VaultStatusDto> {
        let keys = VaultKeys::from_recovery_code(recovery_code)?;
        let now = Utc::now();
        let fingerprint = keys.fingerprint().to_string();

        let prev_auto_libs = self
            .inner
            .read()
            .await
            .config
            .as_ref()
            .map(|c| c.auto_encrypt_library_ids.clone())
            .unwrap_or_default();

        let cfg = VaultStoredConfig {
            enabled: true,
            master_key_hex: keys.master_key_hex(),
            key_fingerprint: fingerprint.clone(),
            created_at: now,
            auto_encrypt_library_ids: prev_auto_libs,
            encrypt_filenames: true,
            encrypt_sidecars: true,
            original_file_action: default_original_action(),
        };

        self.persist_config(&cfg).await?;
        {
            let mut guard = self.inner.write().await;
            guard.config = Some(cfg);
            guard.keys = Some(keys);
        }
        self.header_cache.write().await.clear();

        debug_log::push(
            "vault",
            "INFO",
            format!("Encryption Vault dipulihkan dari Recovery Code (fingerprint={fingerprint})"),
        );

        self.status().await
    }

    /// Returns the active Vault's Recovery Code for admin backup/export.
    pub async fn export_recovery_code(&self) -> AppResult<(String, String, DateTime<Utc>)> {
        let guard = self.inner.read().await;
        let Some(keys) = guard.keys.as_ref() else {
            return Err(AppError::NotFound(
                "Encryption Vault belum diinisialisasi".into(),
            ));
        };
        let created_at = guard
            .config
            .as_ref()
            .map(|c| c.created_at)
            .unwrap_or_else(Utc::now);
        Ok((
            keys.to_recovery_code(),
            keys.fingerprint().to_string(),
            created_at,
        ))
    }

    pub async fn update_config(&self, req: UpdateVaultConfigRequest) -> AppResult<VaultStatusDto> {
        let updated = {
            let mut guard = self.inner.write().await;
            let Some(cfg) = guard.config.as_mut() else {
                return Err(AppError::BadRequest(
                    "Buat atau pulihkan Encryption Vault terlebih dahulu sebelum mengubah pengaturan."
                        .into(),
                ));
            };
            if let Some(en) = req.enabled {
                cfg.enabled = en;
            }
            if let Some(libs) = req.auto_encrypt_library_ids {
                cfg.auto_encrypt_library_ids = libs;
            }
            if let Some(ef) = req.encrypt_filenames {
                cfg.encrypt_filenames = ef;
            }
            if let Some(es) = req.encrypt_sidecars {
                cfg.encrypt_sidecars = es;
            }
            if let Some(action) = req.original_file_action {
                let norm = action.trim().to_lowercase();
                if norm == "trash" || norm == "delete" {
                    cfg.original_file_action = norm;
                } else {
                    return Err(AppError::BadRequest(
                        "original_file_action harus 'trash' atau 'delete'".into(),
                    ));
                }
            }
            cfg.clone()
        };

        self.persist_config(&updated).await?;
        debug_log::push(
            "vault",
            "INFO",
            format!(
                "Konfigurasi Vault diperbarui (enabled={}, auto_libs={}, encrypt_filenames={}, action={})",
                updated.enabled,
                updated.auto_encrypt_library_ids.len(),
                updated.encrypt_filenames,
                updated.original_file_action
            ),
        );
        self.status().await
    }

    async fn persist_config(&self, cfg: &VaultStoredConfig) -> AppResult<()> {
        let raw = serde_json::to_string(cfg)
            .map_err(|e| AppError::Internal(format!("Serialize vault config failed: {e}")))?;
        sqlx::query(
            r#"
            INSERT INTO server_meta (key, value) VALUES (?, ?)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            "#,
        )
        .bind(VAULT_META_KEY)
        .bind(&raw)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn status(&self) -> AppResult<VaultStatusDto> {
        let (encrypted_items_count,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM media_items WHERE is_encrypted = 1",
        )
        .fetch_one(&self.pool)
        .await
        .unwrap_or((0,));

        let (plaintext_gdrive_items_count,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM media_items WHERE is_encrypted = 0 AND file_path LIKE 'gdrive://%'",
        )
        .fetch_one(&self.pool)
        .await
        .unwrap_or((0,));

        let mut progress = self.progress.read().await.clone();
        progress.queued_count = self.queue.lock().await.len();

        let guard = self.inner.read().await;
        match guard.config.as_ref() {
            Some(cfg) => Ok(VaultStatusDto {
                initialized: guard.keys.is_some(),
                enabled: cfg.enabled,
                key_fingerprint: Some(cfg.key_fingerprint.clone()),
                created_at: Some(cfg.created_at),
                auto_encrypt_library_ids: cfg.auto_encrypt_library_ids.clone(),
                encrypt_filenames: cfg.encrypt_filenames,
                encrypt_sidecars: cfg.encrypt_sidecars,
                original_file_action: cfg.original_file_action.clone(),
                encrypted_items_count,
                plaintext_gdrive_items_count,
                progress,
            }),
            None => Ok(VaultStatusDto {
                initialized: false,
                enabled: false,
                key_fingerprint: None,
                created_at: None,
                auto_encrypt_library_ids: Vec::new(),
                encrypt_filenames: true,
                encrypt_sidecars: true,
                original_file_action: default_original_action(),
                encrypted_items_count,
                plaintext_gdrive_items_count,
                progress,
            }),
        }
    }

    /// Attempts to decrypt a Drive file/folder name if Vault is initialized and the name starts with `jrv1_`.
    pub async fn try_decrypt_name(&self, drive_name: &str) -> Option<String> {
        if !is_encrypted_name(drive_name) {
            return None;
        }
        let keys = self.active_keys().await?;
        keys.try_decrypt_name(drive_name)
    }

    /// Probes & caches whether a Google Drive file starts with the 32-byte `JRV1ENCR` header.
    /// Cached in memory so subsequent HTTP 206 Range seeks add 0 extra Drive API requests.
    pub async fn probe_drive_header(
        &self,
        gdrive: &GoogleDriveService,
        file_id: &str,
    ) -> AppResult<Option<Jrv1Header>> {
        if self.active_keys().await.is_none() {
            return Ok(None);
        }

        if let Some(cached) = self.header_cache.read().await.get(file_id).copied() {
            return Ok(cached);
        }

        // Fetch first 32 bytes from Google Drive
        let header = match gdrive.download_range_bytes(file_id, 0, JRV1_HEADER_LEN - 1).await {
            Ok(bytes) => Jrv1Header::from_bytes(&bytes),
            Err(_) => None,
        };

        let mut cache = self.header_cache.write().await;
        if cache.len() >= MAX_HEADER_CACHE_ENTRIES {
            cache.clear();
        }
        cache.insert(file_id.to_string(), header);
        Ok(header)
    }

    pub async fn cache_drive_header(&self, file_id: &str, header: Option<Jrv1Header>) {
        let mut cache = self.header_cache.write().await;
        if cache.len() >= MAX_HEADER_CACHE_ENTRIES {
            cache.clear();
        }
        cache.insert(file_id.to_string(), header);
    }

    /// Decrypts downloaded bytes (`.srt`, `.vtt`, `.nfo`, poster `.jpg`) if they carry the `JRV1ENCR` header.
    pub async fn decrypt_bytes_if_encrypted(&self, bytes: Vec<u8>) -> Vec<u8> {
        let Some(keys) = self.active_keys().await else {
            return bytes;
        };
        keys.try_decrypt_buffer(&bytes).unwrap_or(bytes)
    }

    /// Enqueues a single plaintext Google Drive media item for background streaming encryption.
    pub async fn enqueue_job(&self, job: VaultEncryptJob) -> bool {
        let mut seen = self.queued_drive_ids.lock().await;
        if !seen.insert(job.drive_file_id.clone()) {
            return false;
        }
        self.queue.lock().await.push_back(job);
        self.wakeup.notify_one();
        true
    }

    /// Enqueues all unencrypted Google Drive media items in `library_id` for immediate background encryption.
    pub async fn enqueue_library_plaintext_items(
        &self,
        gdrive: &GoogleDriveService,
        library_id: &str,
    ) -> AppResult<usize> {
        if self.active_keys().await.is_none() {
            return Err(AppError::BadRequest(
                "Encryption Vault belum aktif. Buat atau pulihkan Vault terlebih dahulu.".into(),
            ));
        }

        let rows = sqlx::query_as::<_, (String, String, String, i64, Option<String>)>(
            r#"
            SELECT id, title, file_path, size_bytes, original_filename
            FROM media_items
            WHERE library_id = ? AND is_encrypted = 0 AND file_path LIKE 'gdrive://%'
            ORDER BY size_bytes ASC
            "#,
        )
        .bind(library_id)
        .fetch_all(&self.pool)
        .await?;

        let mut added = 0usize;
        for (item_id, title, file_path, size_bytes, orig_name) in rows {
            let Some(drive_id) = crate::gdrive::extract_gdrive_file_id(&file_path) else {
                continue;
            };
            // Resolve exact parent folder & Drive filename via lightweight files.get metadata call.
            let meta = match gdrive.get_file_metadata(drive_id).await {
                Ok(m) => m,
                Err(err) => {
                    tracing::warn!(drive_id, error = %err, "Skip enqueue: failed to fetch Drive metadata");
                    continue;
                }
            };
            if is_encrypted_name(&meta.name) {
                // Already encrypted on Drive — update DB flag cleanly.
                let _ = sqlx::query("UPDATE media_items SET is_encrypted = 1 WHERE id = ?")
                    .bind(&item_id)
                    .execute(&self.pool)
                    .await;
                continue;
            }
            let Some(parent_id) = meta.parents.as_ref().and_then(|p| p.first()).cloned() else {
                continue;
            };
            let actual_size = meta
                .size
                .as_deref()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(size_bytes.max(0) as u64);
            if actual_size == 0 {
                continue;
            }
            let real_name = orig_name.filter(|s| !s.is_empty()).unwrap_or(meta.name);
            let job = VaultEncryptJob {
                item_id,
                library_id: library_id.to_string(),
                drive_file_id: drive_id.to_string(),
                parent_folder_id: parent_id,
                original_name: real_name,
                size_bytes: actual_size,
                title,
            };
            if self.enqueue_job(job).await {
                added += 1;
            }
        }

        if added > 0 {
            debug_log::push(
                "vault",
                "INFO",
                format!("Menambahkan {added} file ke antrean enkripsi background (library={library_id})"),
            );
        }

        Ok(added)
    }

    pub async fn clear_queue(&self) -> usize {
        let mut q = self.queue.lock().await;
        let dropped = q.len();
        q.clear();
        self.queued_drive_ids.lock().await.clear();
        let mut p = self.progress.write().await;
        p.queued_count = 0;
        dropped
    }

    /// Spawns the single-concurrency background Auto-Encrypt worker on Tokio.
    /// Streams 4 MiB chunks directly Drive -> AES-256-CTR (RAM) -> Drive Resumable Upload (0 disk!).
    pub fn spawn_background_worker(self: Arc<Self>, gdrive: Arc<GoogleDriveService>) {
        tokio::spawn(async move {
            loop {
                let next_job = { self.queue.lock().await.pop_front() };
                let Some(job) = next_job else {
                    self.wakeup.notified().await;
                    continue;
                };

                let res = self.process_single_job(&gdrive, &job).await;
                self.queued_drive_ids
                    .lock()
                    .await
                    .remove(&job.drive_file_id);

                match res {
                    Ok(summary) => {
                        let mut p = self.progress.write().await;
                        p.is_running = false;
                        p.current_title = None;
                        p.current_filename = None;
                        p.bytes_done = 0;
                        p.bytes_total = 0;
                        p.completed_count += 1;
                        p.needs_write_reauth = false;
                        p.last_error = None;
                        push_recent_event(
                            &mut p.recent_events,
                            VaultRecentEvent {
                                timestamp: Utc::now(),
                                item_title: job.title.clone(),
                                status: "ok".into(),
                                message: summary,
                            },
                        );
                    }
                    Err(err) => {
                        let err_msg = err.to_string();
                        let is_scope_err = err_msg.contains("403")
                            || err_msg.contains("insufficientPermissions")
                            || err_msg.contains("Insufficient Permission")
                            || err_msg.contains("READ_ONLY");
                        debug_log::push(
                            "vault",
                            "ERROR",
                            format!("Gagal mengenkripsi '{}': {err_msg}", job.original_name),
                        );
                        let mut p = self.progress.write().await;
                        p.is_running = false;
                        p.current_title = None;
                        p.current_filename = None;
                        p.bytes_done = 0;
                        p.bytes_total = 0;
                        p.failed_count += 1;
                        if is_scope_err {
                            p.needs_write_reauth = true;
                        }
                        p.last_error = Some(err_msg.clone());
                        push_recent_event(
                            &mut p.recent_events,
                            VaultRecentEvent {
                                timestamp: Utc::now(),
                                item_title: job.title.clone(),
                                status: "error".into(),
                                message: err_msg,
                            },
                        );
                        drop(p);

                        if is_scope_err {
                            // Clear remaining queued items until admin re-authorizes with write scope.
                            self.queue.lock().await.clear();
                            self.queued_drive_ids.lock().await.clear();
                        } else {
                            tokio::time::sleep(Duration::from_secs(3)).await;
                        }
                    }
                }
            }
        });
    }

    async fn process_single_job(
        &self,
        gdrive: &GoogleDriveService,
        job: &VaultEncryptJob,
    ) -> AppResult<String> {
        let Some(keys) = self.active_keys().await else {
            return Err(AppError::BadRequest("Vault belum aktif".into()));
        };
        let cfg = self
            .config_snapshot()
            .await
            .ok_or_else(|| AppError::BadRequest("Konfigurasi Vault tidak ditemukan".into()))?;

        // Check if file was already encrypted (header check on first 32 bytes).
        if let Ok(head) = gdrive
            .download_range_bytes(&job.drive_file_id, 0, JRV1_HEADER_LEN - 1)
            .await
        {
            if let Some(hdr) = Jrv1Header::from_bytes(&head) {
                self.cache_drive_header(&job.drive_file_id, Some(hdr)).await;
                let _ = sqlx::query("UPDATE media_items SET is_encrypted = 1 WHERE id = ?")
                    .bind(&job.item_id)
                    .execute(&self.pool)
                    .await;
                return Ok("File sudah terenkripsi sebelumnya".into());
            }
        }

        // Determine actual plaintext size from Drive metadata.
        let meta = gdrive.get_file_metadata(&job.drive_file_id).await?;
        let plaintext_size = meta
            .size
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(job.size_bytes);
        if plaintext_size == 0 {
            return Err(AppError::BadRequest(
                "Ukuran file 0 byte, dilewati".into(),
            ));
        }

        let target_name = if cfg.encrypt_filenames {
            keys.encrypt_name(&job.original_name)?
        } else {
            format!("{}.jrv1", job.original_name)
        };

        let header = Jrv1Header::new(plaintext_size);
        let total_encrypted_size = header.encrypted_total_size();

        {
            let mut p = self.progress.write().await;
            p.is_running = true;
            p.current_title = Some(job.title.clone());
            p.current_filename = Some(job.original_name.clone());
            p.bytes_done = 0;
            p.bytes_total = plaintext_size;
            p.last_error = None;
        }

        debug_log::push(
            "vault",
            "INFO",
            format!(
                "Mulai enkripsi streaming '{}' ({:.1} MB) -> {}",
                job.original_name,
                plaintext_size as f64 / (1024.0 * 1024.0),
                target_name
            ),
        );

        // 1. Initiate Google Drive Resumable Upload session in the EXACT same parent folder.
        let session_uri = gdrive
            .initiate_resumable_upload(
                &job.parent_folder_id,
                &target_name,
                "application/octet-stream",
                total_encrypted_size,
            )
            .await?;

        // 2. Open streaming download of original file from Google Drive & encrypt chunk-by-chunk in RAM.
        let upstream = gdrive.open_media_stream(&job.drive_file_id, None).await?;
        let mut byte_stream = upstream.bytes_stream();
        let mut cipher = keys.cipher_at(&header.iv, 0);

        let mut pending = Vec::with_capacity(RESUMABLE_UPLOAD_CHUNK_BYTES + 65536);
        pending.extend_from_slice(&header.to_bytes());

        let mut uploaded_offset: u64 = 0;
        let mut plaintext_processed: u64 = 0;
        let mut final_uploaded = None;

        while let Some(chunk_res) = byte_stream.next().await {
            let chunk = chunk_res.map_err(|e| {
                AppError::ServiceUnavailable(format!(
                    "Koneksi baca Google Drive terputus saat enkripsi: {e}"
                ))
            })?;
            if chunk.is_empty() {
                continue;
            }
            let mut buf = chunk.to_vec();
            cipher.apply_keystream(&mut buf);
            plaintext_processed += buf.len() as u64;
            pending.extend_from_slice(&buf);

            // Flush full 4 MiB aligned chunks as soon as available (strictly O(1) RAM!).
            while pending.len() >= RESUMABLE_UPLOAD_CHUNK_BYTES {
                let to_send: Vec<u8> = pending.drain(..RESUMABLE_UPLOAD_CHUNK_BYTES).collect();
                let chunk_len = to_send.len() as u64;
                if let Some(done) = gdrive
                    .upload_resumable_chunk(
                        &session_uri,
                        uploaded_offset,
                        total_encrypted_size,
                        to_send,
                    )
                    .await?
                {
                    final_uploaded = Some(done);
                }
                uploaded_offset += chunk_len;

                let mut p = self.progress.write().await;
                p.bytes_done = plaintext_processed.min(plaintext_size);
            }
        }

        // Flush final remaining bytes (< 4 MiB).
        if !pending.is_empty() {
            let chunk_len = pending.len() as u64;
            let to_send = std::mem::take(&mut pending);
            if let Some(done) = gdrive
                .upload_resumable_chunk(
                    &session_uri,
                    uploaded_offset,
                    total_encrypted_size,
                    to_send,
                )
                .await?
            {
                final_uploaded = Some(done);
            }
            uploaded_offset += chunk_len;
        }

        if uploaded_offset != total_encrypted_size {
            return Err(AppError::Internal(format!(
                "Verifikasi ukuran enkripsi tidak cocok (terkirim {uploaded_offset}, seharusnya {total_encrypted_size}). File asli tetap aman tidak disentuh."
            )));
        }

        let uploaded = final_uploaded.ok_or_else(|| {
            AppError::Internal(
                "Google Drive tidak mengembalikan ID file hasil upload. File asli tetap aman."
                    .into(),
            )
        })?;

        if let Some(reported_size) = uploaded.size.as_deref().and_then(|s| s.parse::<u64>().ok()) {
            if reported_size != total_encrypted_size {
                return Err(AppError::Internal(format!(
                    "Ukuran file di Google Drive ({reported_size}) != ekspektasi ({total_encrypted_size}). File asli tetap aman."
                )));
            }
        }

        // 3. Atomically swap media_items.file_path to the new encrypted Google Drive file ID!
        // Preserves item ID, TMDB poster, overview, watch progress, and subtitle preferences 100%.
        let new_uri = format!("{GDRIVE_PREFIX}{}", uploaded.id);
        sqlx::query(
            r#"
            UPDATE media_items
            SET file_path = ?,
                size_bytes = ?,
                is_encrypted = 1,
                original_filename = COALESCE(original_filename, ?),
                updated_at = ?
            WHERE id = ?
            "#,
        )
        .bind(&new_uri)
        .bind(plaintext_size as i64)
        .bind(&job.original_name)
        .bind(Utc::now().to_rfc3339())
        .bind(&job.item_id)
        .execute(&self.pool)
        .await?;

        self.cache_drive_header(&uploaded.id, Some(header)).await;

        // 4. Encrypt external Google Drive sidecar subtitles attached to this item (if enabled).
        let mut encrypted_subs = 0usize;
        if cfg.encrypt_sidecars {
            let sub_rows = sqlx::query_as::<_, (String, Option<String>)>(
                "SELECT id, file_path FROM subtitles WHERE item_id = ? AND is_external = 1 AND file_path LIKE 'gdrive://%'",
            )
            .bind(&job.item_id)
            .fetch_all(&self.pool)
            .await
            .unwrap_or_default();

            for (sub_row_id, sub_path_opt) in sub_rows {
                let Some(sub_drive_id) = sub_path_opt
                    .as_deref()
                    .and_then(crate::gdrive::extract_gdrive_file_id)
                else {
                    continue;
                };
                if let Ok(sub_meta) = gdrive.get_file_metadata(sub_drive_id).await {
                    if is_encrypted_name(&sub_meta.name) {
                        continue;
                    }
                    let Some(sub_parent) = sub_meta.parents.as_ref().and_then(|p| p.first()) else {
                        continue;
                    };
                    if let Ok((raw_sub, _)) = gdrive.download_bytes(sub_drive_id, 2 * 1024 * 1024).await
                    {
                        if Jrv1Header::from_bytes(&raw_sub).is_some() {
                            continue;
                        }
                        let enc_sub = keys.encrypt_buffer(&raw_sub);
                        let enc_sub_name = if cfg.encrypt_filenames {
                            keys.encrypt_name(&sub_meta.name)
                                .unwrap_or_else(|_| format!("{}.jrv1", sub_meta.name))
                        } else {
                            format!("{}.jrv1", sub_meta.name)
                        };
                        if let Ok(up_sub) = gdrive
                            .upload_small_bytes(
                                sub_parent,
                                &enc_sub_name,
                                "application/octet-stream",
                                enc_sub,
                            )
                            .await
                        {
                            let new_sub_uri = format!("{GDRIVE_PREFIX}{}", up_sub.id);
                            let _ = sqlx::query("UPDATE subtitles SET file_path = ? WHERE id = ?")
                                .bind(&new_sub_uri)
                                .bind(&sub_row_id)
                                .execute(&self.pool)
                                .await;
                            let _ = cleanup_original_drive_file(
                                gdrive,
                                sub_drive_id,
                                &cfg.original_file_action,
                            )
                            .await;
                            encrypted_subs += 1;
                        }
                    }
                }
            }
        }

        // 5. Safely clean up original plaintext video file on Google Drive (Trash or Permanent Delete).
        cleanup_original_drive_file(gdrive, &job.drive_file_id, &cfg.original_file_action).await?;

        let action_label = if cfg.original_file_action == "delete" {
            "asli dihapus permanen"
        } else {
            "asli dipindah ke Trash Drive"
        };
        let summary = format!(
            "Terenkripsi ({:.1} MB, {}, +{} subtitle)",
            plaintext_size as f64 / (1024.0 * 1024.0),
            action_label,
            encrypted_subs
        );
        debug_log::push("vault", "INFO", format!("Selesai '{}': {summary}", job.original_name));
        Ok(summary)
    }
}

async fn cleanup_original_drive_file(
    gdrive: &GoogleDriveService,
    file_id: &str,
    action: &str,
) -> AppResult<()> {
    if action.eq_ignore_ascii_case("delete") {
        gdrive.delete_file_permanently(file_id).await
    } else {
        gdrive.trash_file(file_id).await
    }
}

fn push_recent_event(list: &mut Vec<VaultRecentEvent>, ev: VaultRecentEvent) {
    list.insert(0, ev);
    if list.len() > 20 {
        list.truncate(20);
    }
}

/// Offline emergency CLI decryptor: decrypts any local `JRV1` encrypted file back to its
/// original plaintext bytes & original filename using only the `JRV1-...` Recovery Code.
pub fn decrypt_local_file_with_recovery_code(
    recovery_code: &str,
    input_path: &Path,
    output_dir_or_file: Option<&Path>,
) -> AppResult<PathBuf> {
    use std::io::{Read, Write};

    let keys = VaultKeys::from_recovery_code(recovery_code)?;
    let mut infile = std::fs::File::open(input_path)
        .map_err(|e| AppError::BadRequest(format!("Gagal membuka file input: {e}")))?;

    let mut hdr_bytes = [0u8; JRV1_HEADER_LEN as usize];
    infile
        .read_exact(&mut hdr_bytes)
        .map_err(|e| AppError::BadRequest(format!("File terlalu kecil / bukan format JRV1: {e}")))?;
    let header = Jrv1Header::from_bytes(&hdr_bytes)
        .ok_or_else(|| AppError::BadRequest("Header JRV1ENCR tidak ditemukan".into()))?;

    let input_name = input_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("decrypted.bin");
    let restored_name = keys
        .try_decrypt_name(input_name)
        .unwrap_or_else(|| input_name.trim_end_matches(".jrv1").to_string());

    let out_path = match output_dir_or_file {
        Some(p) if p.is_dir() => p.join(&restored_name),
        Some(p) => p.to_path_buf(),
        None => input_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(&restored_name),
    };

    let mut outfile = std::fs::File::create(&out_path)
        .map_err(|e| AppError::Internal(format!("Gagal membuat file output: {e}")))?;

    let mut cipher = keys.cipher_at(&header.iv, 0);
    let mut buf = vec![0u8; 256 * 1024];
    let mut remaining = header.plaintext_size;

    while remaining > 0 {
        let want = (remaining as usize).min(buf.len());
        let n = infile
            .read(&mut buf[..want])
            .map_err(|e| AppError::Internal(format!("Gagal membaca file terenkripsi: {e}")))?;
        if n == 0 {
            break;
        }
        cipher.apply_keystream(&mut buf[..n]);
        outfile
            .write_all(&buf[..n])
            .map_err(|e| AppError::Internal(format!("Gagal menulis file dekripsi: {e}")))?;
        remaining -= n as u64;
    }

    Ok(out_path)
}
