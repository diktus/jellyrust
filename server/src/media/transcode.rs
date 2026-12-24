use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

use tokio::{
    process::{Child, Command},
    sync::Mutex,
};

use crate::error::{AppError, AppResult};

struct ActiveTranscode {
    _output_dir: PathBuf,
    _child: Child,
}

/// Manages on-the-fly FFmpeg HLS transcoding sessions in a dedicated cache directory.
pub struct TranscodeManager {
    ffmpeg_bin: String,
    base_dir: PathBuf,
    sessions: Mutex<HashMap<String, ActiveTranscode>>,
}

impl TranscodeManager {
    pub fn new(ffmpeg_bin: String, base_dir: PathBuf) -> Self {
        Self {
            ffmpeg_bin,
            base_dir,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    pub fn session_dir(&self, item_id: &str) -> PathBuf {
        self.base_dir.join(item_id)
    }

    /// Ensures an HLS transcoding pipeline is active for `item_id` and returns the generated `index.m3u8` contents.
    pub async fn ensure_hls_playlist(
        &self,
        item_id: &str,
        source_path: &Path,
        token: Option<&str>,
    ) -> AppResult<String> {
        let out_dir = self.session_dir(item_id);
        let playlist_path = out_dir.join("index.m3u8");

        {
            let mut guard = self.sessions.lock().await;
            if !guard.contains_key(item_id) {
                tokio::fs::create_dir_all(&out_dir).await?;
                let segment_pattern = out_dir.join("seg_%05d.ts");

                let child = Command::new(&self.ffmpeg_bin)
                    .args(["-hide_banner", "-loglevel", "warning", "-i"])
                    .arg(source_path)
                    .args([
                        "-c:v",
                        "libx264",
                        "-preset",
                        "veryfast",
                        "-crf",
                        "23",
                        "-pix_fmt",
                        "yuv420p",
                        "-c:a",
                        "aac",
                        "-b:a",
                        "192k",
                        "-ac",
                        "2",
                        "-f",
                        "hls",
                        "-hls_time",
                        "4",
                        "-hls_list_size",
                        "0",
                        "-hls_flags",
                        "independent_segments",
                        "-hls_segment_filename",
                    ])
                    .arg(&segment_pattern)
                    .arg(&playlist_path)
                    .kill_on_drop(true)
                    .spawn()
                    .map_err(|e| {
                        AppError::ServiceUnavailable(format!(
                            "FFmpeg binary '{}' could not be started for HLS transcoding: {e}",
                            self.ffmpeg_bin
                        ))
                    })?;

                guard.insert(
                    item_id.to_string(),
                    ActiveTranscode {
                        _output_dir: out_dir.clone(),
                        _child: child,
                    },
                );
            }
        }

        // Wait up to 8 seconds for FFmpeg to emit the first playlist segment.
        for _ in 0..40 {
            if tokio::fs::try_exists(&playlist_path).await.unwrap_or(false) {
                if let Ok(content) = tokio::fs::read_to_string(&playlist_path).await {
                    if content.contains("#EXTM3U") && content.contains(".ts") {
                        return Ok(rewrite_playlist_urls(&content, item_id, token));
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }

        Err(AppError::ServiceUnavailable(
            "Timed out waiting for FFmpeg HLS playlist generation".into(),
        ))
    }

    pub fn resolve_segment_path(&self, item_id: &str, segment: &str) -> AppResult<PathBuf> {
        // Guard strictly against path traversal.
        if segment.contains('/') || segment.contains('\\') || segment.contains("..") {
            return Err(AppError::BadRequest("Invalid HLS segment name".into()));
        }
        Ok(self.session_dir(item_id).join(segment))
    }
}

fn rewrite_playlist_urls(raw: &str, item_id: &str, token: Option<&str>) -> String {
    let suffix = match token {
        Some(tok) if !tok.is_empty() => format!("?api_key={tok}"),
        _ => String::new(),
    };

    raw.lines()
        .map(|line| {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                format!("/Videos/{item_id}/hls/{trimmed}{suffix}")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
