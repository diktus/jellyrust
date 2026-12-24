use std::path::Path;

use tokio::process::Command;

use crate::error::{AppError, AppResult};

/// Converts SubRip (`.srt`) text into browser/player-ready WebVTT (`.vtt`).
pub fn srt_to_vtt(srt_input: &str) -> String {
    let normalized = srt_input
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");

    let mut out = String::with_capacity(normalized.len() + 16);
    out.push_str("WEBVTT\n\n");

    for line in normalized.lines() {
        if line.contains("-->") {
            out.push_str(&line.replace(',', "."));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }

    out
}

/// Loads an external `.vtt` or `.srt` subtitle file and returns WebVTT content.
pub async fn load_external_subtitle_as_vtt(path: &Path) -> AppResult<String> {
    let raw = tokio::fs::read_to_string(path).await?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    if ext == "vtt" {
        if raw.trim_start_matches('\u{feff}').starts_with("WEBVTT") {
            Ok(raw)
        } else {
            Ok(format!("WEBVTT\n\n{raw}"))
        }
    } else {
        Ok(srt_to_vtt(&raw))
    }
}

/// Extracts an embedded subtitle stream from a media container into WebVTT using `ffmpeg`.
pub async fn extract_embedded_subtitle_vtt(
    ffmpeg_bin: &str,
    media_path: &Path,
    stream_index: i32,
) -> AppResult<String> {
    let map_arg = format!("0:{stream_index}");
    let output = Command::new(ffmpeg_bin)
        .args(["-v", "error", "-i"])
        .arg(media_path)
        .args(["-map", &map_arg, "-f", "webvtt", "pipe:1"])
        .output()
        .await
        .map_err(|e| {
            AppError::ServiceUnavailable(format!(
                "FFmpeg is required to extract embedded subtitles: {e}"
            ))
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::Internal(format!(
            "Subtitle extraction failed: {stderr}"
        )));
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

#[cfg(test)]
mod tests {
    use super::srt_to_vtt;

    #[test]
    fn converts_srt_timestamps_to_webvtt() {
        let srt = "1\r\n00:00:01,250 --> 00:00:04,500\r\nHalo dunia!\r\n\r\n2\r\n00:00:05,000 --> 00:00:07,100\r\nBaris kedua\r\n";
        let vtt = srt_to_vtt(srt);
        assert!(vtt.starts_with("WEBVTT\n\n"));
        assert!(vtt.contains("00:00:01.250 --> 00:00:04.500"));
        assert!(vtt.contains("00:00:05.000 --> 00:00:07.100"));
        assert!(vtt.contains("Halo dunia!"));
    }
}
