use std::{
    collections::{hash_map::DefaultHasher, HashMap},
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use chrono::{DateTime, Utc};
use jellyrust_core::LibraryKind;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tokio::sync::{Mutex, Notify, RwLock};

use crate::{
    error::AppResult,
    gdrive,
    scanner,
    state::AppState,
};

const SCHEDULER_META_KEY: &str = "auto_scan_config_json";
const GDRIVE_PAGE_TOKEN_META_KEY: &str = "gdrive_changes_page_token";

pub const MIN_INTERVAL_SECS: u64 = 60;
pub const MAX_INTERVAL_SECS: u64 = 86_400;
pub const DEFAULT_INTERVAL_SECS: u64 = 300; // 5 minutes

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchedulerConfig {
    pub enabled: bool,
    pub interval_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchedulerStatusDto {
    pub enabled: bool,
    pub interval_secs: u64,
    pub is_scanning: bool,
    pub last_check_at: Option<DateTime<Utc>>,
    pub last_scan_at: Option<DateTime<Utc>>,
    pub last_result: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateSchedulerRequest {
    pub enabled: bool,
    pub interval_secs: u64,
}

#[derive(Debug, Clone)]
struct RuntimeStatus {
    is_scanning: bool,
    last_check_at: Option<DateTime<Utc>>,
    last_scan_at: Option<DateTime<Utc>>,
    last_result: String,
}

/// Lightweight background library change detector & auto-scan scheduler tuned for 1GB RAM STBs:
/// - Google Drive libraries: polls Drive Changes API v3 (`changes.list`, 1 small request) and only
///   traverses/scans libraries when relevant media/folder/subtitle changes are detected.
/// - Local folders: compares lightweight recursive directory fingerprints (path + size + mtime)
///   and only scans libraries whose folder contents changed.
pub struct ScanScheduler {
    pool: SqlitePool,
    config: RwLock<SchedulerConfig>,
    runtime: RwLock<RuntimeStatus>,
    local_fingerprints: Mutex<HashMap<String, u64>>,
    scan_lock: Arc<Mutex<()>>,
    wakeup: Notify,
}

impl ScanScheduler {
    pub async fn init(
        pool: SqlitePool,
        default_enabled: bool,
        default_interval_secs: u64,
    ) -> AppResult<Self> {
        let saved: Option<(String,)> =
            sqlx::query_as("SELECT value FROM server_meta WHERE key = ?")
                .bind(SCHEDULER_META_KEY)
                .fetch_optional(&pool)
                .await?;

        let cfg = saved
            .and_then(|(raw,)| serde_json::from_str::<SchedulerConfig>(&raw).ok())
            .map(|mut c| {
                c.interval_secs = c.interval_secs.clamp(MIN_INTERVAL_SECS, MAX_INTERVAL_SECS);
                c
            })
            .unwrap_or(SchedulerConfig {
                enabled: default_enabled,
                interval_secs: default_interval_secs.clamp(MIN_INTERVAL_SECS, MAX_INTERVAL_SECS),
            });

        Ok(Self {
            pool,
            config: RwLock::new(cfg),
            runtime: RwLock::new(RuntimeStatus {
                is_scanning: false,
                last_check_at: None,
                last_scan_at: None,
                last_result: "Menunggu jadwal pengecekan pertama".into(),
            }),
            local_fingerprints: Mutex::new(HashMap::new()),
            scan_lock: Arc::new(Mutex::new(())),
            wakeup: Notify::new(),
        })
    }

    pub fn scan_lock(&self) -> Arc<Mutex<()>> {
        self.scan_lock.clone()
    }

    pub async fn status(&self) -> SchedulerStatusDto {
        let cfg = self.config.read().await.clone();
        let rt = self.runtime.read().await.clone();
        SchedulerStatusDto {
            enabled: cfg.enabled,
            interval_secs: cfg.interval_secs,
            is_scanning: rt.is_scanning,
            last_check_at: rt.last_check_at,
            last_scan_at: rt.last_scan_at,
            last_result: rt.last_result,
        }
    }

    pub async fn update_config(
        &self,
        enabled: bool,
        interval_secs: u64,
    ) -> AppResult<SchedulerStatusDto> {
        let clamped = interval_secs.clamp(MIN_INTERVAL_SECS, MAX_INTERVAL_SECS);
        let new_cfg = SchedulerConfig {
            enabled,
            interval_secs: clamped,
        };
        let encoded = serde_json::to_string(&new_cfg).unwrap_or_default();

        sqlx::query(
            r#"
            INSERT INTO server_meta (key, value) VALUES (?, ?)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            "#,
        )
        .bind(SCHEDULER_META_KEY)
        .bind(&encoded)
        .execute(&self.pool)
        .await?;

        {
            let mut guard = self.config.write().await;
            *guard = new_cfg;
        }
        {
            let mut rt = self.runtime.write().await;
            if !enabled {
                rt.last_result = "Auto-scan dinonaktifkan oleh admin".into();
            } else {
                rt.last_result = format!(
                    "Auto-scan aktif (cek perubahan setiap {} menit)",
                    clamped / 60
                );
            }
        }
        self.wakeup.notify_one();
        Ok(self.status().await)
    }

    /// Spawns the lightweight background auto-scan task and IPTV auto health-check loop on the Tokio runtime.
    pub fn spawn_background_loop(state: AppState) {
        let iptv_state = state.clone();
        tokio::spawn(async move {
            // Wait 45s after startup so initial M3U scan completes before probing channels.
            tokio::time::sleep(Duration::from_secs(45)).await;
            loop {
                let cfg = crate::iptv::get_health_check_config(&iptv_state.pool)
                    .await
                    .unwrap_or_default();
                if cfg.enabled {
                    let country_opt = if cfg.country.trim().is_empty() {
                        None
                    } else {
                        Some(cfg.country.as_str())
                    };
                    if let Err(err) = crate::routes::iptv::run_health_check_batch(
                        &iptv_state.pool,
                        None,
                        country_opt,
                        None,
                        None,
                        cfg.max_channels,
                        8,
                        "Auto-Schedule",
                    )
                    .await
                    {
                        tracing::warn!(error = %err, "Scheduled IPTV health check failed");
                    }
                }
                let latest_cfg = crate::iptv::get_health_check_config(&iptv_state.pool)
                    .await
                    .unwrap_or_default();
                let wait_mins = if latest_cfg.enabled {
                    latest_cfg.interval_mins.clamp(15, 1440)
                } else {
                    30
                };
                tokio::time::sleep(Duration::from_secs(wait_mins * 60)).await;
            }
        });

        tokio::spawn(async move {
            // Brief startup delay so HTTP serving starts immediately on 1GB RAM STB.
            tokio::time::sleep(Duration::from_secs(20)).await;

            loop {
                let cfg = state.scheduler.config.read().await.clone();
                if cfg.enabled {
                    if let Err(err) = state.scheduler.check_and_scan_once(&state, false).await {
                        tracing::warn!(error = %err, "Auto-scan scheduler tick failed");
                    }
                }

                let wait_secs = {
                    let latest = state.scheduler.config.read().await;
                    if latest.enabled {
                        latest.interval_secs.clamp(MIN_INTERVAL_SECS, MAX_INTERVAL_SECS)
                    } else {
                        3600
                    }
                };

                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(wait_secs)) => {}
                    _ = state.scheduler.wakeup.notified() => {}
                }
            }
        });
    }

    /// Checks Google Drive Changes API and local folder fingerprints, then scans only libraries
    /// that changed (or all libraries when `force == true`).
    pub async fn check_and_scan_once(
        &self,
        state: &AppState,
        force: bool,
    ) -> AppResult<SchedulerStatusDto> {
        // Avoid overlapping with manual or in-progress scans on 1GB STB.
        let Ok(_scan_guard) = self.scan_lock.try_lock() else {
            return Ok(self.status().await);
        };

        let now = Utc::now();
        {
            let mut rt = self.runtime.write().await;
            rt.last_check_at = Some(now);
            rt.is_scanning = true;
        }

        let outcome = self.run_check_inner(state, force).await;

        {
            let mut rt = self.runtime.write().await;
            rt.is_scanning = false;
            match &outcome {
                Ok((scanned_libs, msg)) => {
                    if *scanned_libs > 0 {
                        rt.last_scan_at = Some(Utc::now());
                    }
                    rt.last_result = msg.clone();
                }
                Err(err) => {
                    rt.last_result = format!("Gagal cek perubahan: {err}");
                }
            }
        }

        outcome?;
        Ok(self.status().await)
    }

    async fn run_check_inner(
        &self,
        state: &AppState,
        force: bool,
    ) -> AppResult<(usize, String)> {
        let libs: Vec<(String, String, String, String)> = sqlx::query_as(
            "SELECT id, name, path, kind FROM libraries ORDER BY name ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        if libs.is_empty() {
            return Ok((0, "Belum ada library terdaftar".into()));
        }

        let mut gdrive_libs = Vec::new();
        let mut iptv_libs = Vec::new();
        let mut local_libs = Vec::new();
        for (id, name, path, kind_str) in libs {
            let kind = LibraryKind::from_str_lossy(&kind_str);
            if kind == LibraryKind::Iptv || crate::iptv::is_iptv_source(&path) {
                iptv_libs.push((id, name, path));
            } else if let Some(folder_id) = gdrive::parse_gdrive_folder_id(&path) {
                gdrive_libs.push((id, name, folder_id, kind));
            } else {
                local_libs.push((id, name, PathBuf::from(path), kind));
            }
        }

        let mut total_scanned_libs = 0usize;
        let mut total_added = 0usize;
        let mut total_updated = 0usize;
        let mut scanned_names: Vec<String> = Vec::new();
        let mut notes: Vec<String> = Vec::new();

        // 1. Google Drive change detection via Changes API v3
        if !gdrive_libs.is_empty() && state.gdrive.is_configured().await {
            let saved_token: Option<(String,)> =
                sqlx::query_as("SELECT value FROM server_meta WHERE key = ?")
                    .bind(GDRIVE_PAGE_TOKEN_META_KEY)
                    .fetch_optional(&self.pool)
                    .await?;

            let mut should_scan_gdrive = force;
            let mut next_token: Option<String> = None;

            match saved_token {
                None => {
                    // First run: record startPageToken baseline without forcing a heavy scan unless requested.
                    match state.gdrive.get_changes_start_page_token().await {
                        Ok(tok) => {
                            self.save_gdrive_page_token(&tok).await?;
                            if !force {
                                notes.push("GDrive watcher aktif (baseline tersimpan)".into());
                            }
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, "Could not fetch GDrive startPageToken");
                            notes.push(format!("GDrive belum siap: {err}"));
                        }
                    }
                }
                Some((prev_tok,)) => match state.gdrive.check_changes_since(&prev_tok).await {
                    Ok((has_changes, new_tok)) => {
                        next_token = Some(new_tok);
                        if has_changes {
                            should_scan_gdrive = true;
                        }
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "GDrive changes.list failed, resetting token");
                        if let Ok(fresh_tok) = state.gdrive.get_changes_start_page_token().await {
                            let _ = self.save_gdrive_page_token(&fresh_tok).await;
                        }
                        notes.push(format!("GDrive cek gagal sementara: {err}"));
                    }
                },
            }

            if should_scan_gdrive {
                let mut all_ok = true;
                for (lib_id, lib_name, folder_id, lib_kind) in &gdrive_libs {
                    tracing::info!(
                        library = %lib_name,
                        force,
                        "Auto-scan: scanning Google Drive library"
                    );
                    match gdrive::scanner::scan_gdrive_library(
                        &self.pool,
                        &state.gdrive,
                        &state.vault,
                        &state.artwork,
                        lib_id,
                        *lib_kind,
                        folder_id,
                    )
                    .await
                    {
                        Ok(rep) => {
                            total_scanned_libs += 1;
                            total_added += rep.added_items;
                            total_updated += rep.updated_items;
                            scanned_names.push(lib_name.clone());
                        }
                        Err(err) => {
                            all_ok = false;
                            tracing::warn!(
                                library = %lib_name,
                                error = %err,
                                "Auto-scan failed for Google Drive library"
                            );
                        }
                    }
                }
                // Only advance stored page token when scans succeeded so failures retry next tick.
                if all_ok {
                    if let Some(tok) = next_token {
                        self.save_gdrive_page_token(&tok).await?;
                    } else if let Ok(tok) = state.gdrive.get_changes_start_page_token().await {
                        self.save_gdrive_page_token(&tok).await?;
                    }
                }
            } else if let Some(tok) = next_token {
                // No relevant media/folder changes — advance cursor quietly.
                self.save_gdrive_page_token(&tok).await?;
            }
        }

        // 2. IPTV M3U playlist change detection via conditional ETag/Last-Modified/hash check
        for (lib_id, lib_name, source) in &iptv_libs {
            match crate::iptv::check_and_scan_iptv_library(&self.pool, lib_id, source, force).await {
                Ok((true, rep)) => {
                    total_scanned_libs += 1;
                    total_added += rep.added_items;
                    total_updated += rep.updated_items;
                    scanned_names.push(format!("{lib_name} ({} ch)", rep.scanned_files));
                }
                Ok((false, _)) => {}
                Err(err) => {
                    tracing::warn!(
                        library = %lib_name,
                        error = %err,
                        "Auto-scan failed for IPTV library"
                    );
                    notes.push(format!("IPTV {lib_name} gagal cek: {err}"));
                }
            }
        }

        // 3. Local folder change detection via lightweight recursive fingerprint
        for (lib_id, lib_name, root_path, _kind) in &local_libs {
            let path_clone = root_path.clone();
            let fp = tokio::task::spawn_blocking(move || compute_dir_fingerprint(&path_clone))
                .await
                .unwrap_or(0);

            let changed = {
                let mut map = self.local_fingerprints.lock().await;
                match map.get(lib_id).copied() {
                    None => {
                        map.insert(lib_id.clone(), fp);
                        force
                    }
                    Some(prev) => {
                        if prev != fp {
                            map.insert(lib_id.clone(), fp);
                            true
                        } else {
                            force
                        }
                    }
                }
            };

            if changed {
                tracing::info!(library = %lib_name, force, "Auto-scan: scanning local library");
                match scanner::scan_library(
                    &self.pool,
                    &state.config.ffprobe_bin,
                    &state.artwork,
                    lib_id,
                    root_path,
                )
                .await
                {
                    Ok(rep) => {
                        total_scanned_libs += 1;
                        total_added += rep.added_items;
                        total_updated += rep.updated_items;
                        scanned_names.push(lib_name.clone());
                    }
                    Err(err) => {
                        tracing::warn!(
                            library = %lib_name,
                            error = %err,
                            "Auto-scan failed for local library"
                        );
                    }
                }
            }
        }

        let summary = if total_scanned_libs > 0 {
            format!(
                "Auto-scan selesai ({}): {} baru, {} diperbarui",
                scanned_names.join(", "),
                total_added,
                total_updated
            )
        } else if !notes.is_empty() {
            notes.join(" · ")
        } else {
            "Tidak ada perubahan file/folder/channel baru".into()
        };

        tracing::info!(
            scanned_libs = total_scanned_libs,
            added = total_added,
            updated = total_updated,
            summary = %summary,
            "Scheduler check complete"
        );
        Ok((total_scanned_libs, summary))
    }

    async fn save_gdrive_page_token(&self, token: &str) -> AppResult<()> {
        sqlx::query(
            r#"
            INSERT INTO server_meta (key, value) VALUES (?, ?)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            "#,
        )
        .bind(GDRIVE_PAGE_TOKEN_META_KEY)
        .bind(token)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

/// Computes an order-independent lightweight fingerprint of a local directory tree
/// using relative path, file size, and modification timestamp (no file content reads).
pub(crate) fn compute_dir_fingerprint(root: &Path) -> u64 {
    let mut entries: Vec<(String, u64, u64)> = Vec::new();
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .to_string();
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if meta.is_dir() {
                entries.push((rel, 0, mtime));
                stack.push(path);
            } else {
                entries.push((rel, meta.len(), mtime));
            }
        }
    }

    entries.sort_unstable();
    let mut hasher = DefaultHasher::new();
    entries.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::compute_dir_fingerprint;

    #[test]
    fn dir_fingerprint_changes_when_file_added() {
        let tmp = std::env::temp_dir().join(format!("jellyrust_fp_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let fp1 = compute_dir_fingerprint(&tmp);
        let fp1_again = compute_dir_fingerprint(&tmp);
        assert_eq!(fp1, fp1_again);

        std::fs::write(tmp.join("Movie (2026).mkv"), b"hello").unwrap();
        let fp2 = compute_dir_fingerprint(&tmp);
        assert_ne!(fp1, fp2);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
