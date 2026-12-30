use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    time::Instant,
};

use chrono::Utc;
use serde::Serialize;

const MAX_DEBUG_ENTRIES: usize = 350;

#[derive(Debug, Clone, Serialize)]
pub struct DebugLogEntry {
    pub id: u64,
    pub timestamp: String,
    pub source: String,
    pub level: String,
    pub message: String,
}

fn store() -> &'static Mutex<VecDeque<DebugLogEntry>> {
    static STORE: OnceLock<Mutex<VecDeque<DebugLogEntry>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_DEBUG_ENTRIES)))
}

fn next_id() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

fn start_instant() -> &'static Instant {
    static STARTED: OnceLock<Instant> = OnceLock::new();
    STARTED.get_or_init(Instant::now)
}

pub fn uptime_secs() -> u64 {
    start_instant().elapsed().as_secs()
}

/// Records a compact debug log entry in the in-memory ring buffer (~70 KB max on 1 GB RAM STB)
/// and forwards it to `tracing` so `journalctl` stays in sync.
pub fn push(source: &str, level: &str, message: impl Into<String>) {
    let _ = start_instant();
    let mut msg = message.into();
    if msg.len() > 600 {
        msg.truncate(597);
        msg.push_str("...");
    }
    let normalized_level = match level.to_ascii_uppercase().as_str() {
        "ERROR" | "ERR" => "ERROR",
        "WARN" | "WARNING" => "WARN",
        _ => "INFO",
    };

    match normalized_level {
        "ERROR" => tracing::error!(source = %source, "{msg}"),
        "WARN" => tracing::warn!(source = %source, "{msg}"),
        _ => tracing::info!(source = %source, "{msg}"),
    }

    let entry = DebugLogEntry {
        id: next_id(),
        timestamp: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        source: source.to_ascii_lowercase(),
        level: normalized_level.to_string(),
        message: msg,
    };

    if let Ok(mut guard) = store().lock() {
        if guard.len() >= MAX_DEBUG_ENTRIES {
            guard.pop_front();
        }
        guard.push_back(entry);
    }
}

pub fn recent(limit: usize, source_filter: Option<&str>, level_filter: Option<&str>) -> Vec<DebugLogEntry> {
    let cap = limit.clamp(1, MAX_DEBUG_ENTRIES);
    let src = source_filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
        .map(|s| s.to_ascii_lowercase());
    let lvl = level_filter
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
        .map(|s| s.to_ascii_uppercase());

    let Ok(guard) = store().lock() else {
        return Vec::new();
    };

    let mut filtered: Vec<DebugLogEntry> = guard
        .iter()
        .filter(|e| {
            if let Some(ref s) = src {
                if &e.source != s {
                    return false;
                }
            }
            if let Some(ref l) = lvl {
                if &e.level != l {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect();

    if filtered.len() > cap {
        let drop_n = filtered.len() - cap;
        filtered.drain(..drop_n);
    }
    filtered
}

pub fn clear() {
    if let Ok(mut guard) = store().lock() {
        guard.clear();
    }
}
