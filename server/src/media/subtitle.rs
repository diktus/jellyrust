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

/// Decodes subtitle bytes tolerating UTF-8 (with/without BOM), UTF-16LE/BE, and Windows-1252/Latin-1.
pub fn decode_subtitle_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

/// Loads an external `.vtt` or `.srt` subtitle file and returns WebVTT content.
pub async fn load_external_subtitle_as_vtt(path: &Path) -> AppResult<String> {
    let bytes = tokio::fs::read(path).await?;
    let raw = decode_subtitle_bytes(&bytes);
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

fn parse_vtt_timestamp_secs(raw: &str) -> Option<f64> {
    let cleaned = raw.trim().replace(',', ".");
    let parts: Vec<&str> = cleaned.split(':').collect();
    match parts.as_slice() {
        [mm, ss] => {
            let m: f64 = mm.parse().ok()?;
            let s: f64 = ss.parse().ok()?;
            Some(m * 60.0 + s)
        }
        [hh, mm, ss] => {
            let h: f64 = hh.parse().ok()?;
            let m: f64 = mm.parse().ok()?;
            let s: f64 = ss.parse().ok()?;
            Some(h * 3600.0 + m * 60.0 + s)
        }
        _ => None,
    }
}

fn format_vtt_timestamp_secs(secs: f64) -> String {
    let total_ms = (secs.max(0.0) * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_s = total_ms / 1000;
    let s = total_s % 60;
    let total_m = total_s / 60;
    let m = total_m % 60;
    let h = total_m / 60;
    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

/// Shifts all WebVTT cue timestamps by `offset_secs` (positive = later/slower, negative = earlier/faster).
pub fn shift_webvtt_timestamps(vtt_input: &str, offset_secs: f64) -> String {
    if !offset_secs.is_finite() || offset_secs.abs() < 0.0005 {
        return vtt_input.to_string();
    }
    let clamped_offset = offset_secs.clamp(-3600.0, 3600.0);
    let normalized = vtt_input.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(normalized.len() + 32);

    for line in normalized.lines() {
        if let Some((left, right)) = line.split_once("-->") {
            let start_token = left.trim();
            let right_trimmed = right.trim_start();
            let (end_token, rest) = match right_trimmed.find(char::is_whitespace) {
                Some(idx) => (&right_trimmed[..idx], &right_trimmed[idx..]),
                None => (right_trimmed, ""),
            };
            if let (Some(start_s), Some(end_s)) = (
                parse_vtt_timestamp_secs(start_token),
                parse_vtt_timestamp_secs(end_token),
            ) {
                let shifted_end = end_s + clamped_offset;
                let (new_start, new_end) = if shifted_end <= 0.0 {
                    (0.0, 0.001)
                } else {
                    let s = (start_s + clamped_offset).max(0.0);
                    let e = shifted_end.max(s + 0.05);
                    (s, e)
                };
                out.push_str(&format_vtt_timestamp_secs(new_start));
                out.push_str(" --> ");
                out.push_str(&format_vtt_timestamp_secs(new_end));
                out.push_str(rest);
                out.push('\n');
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }

    out
}

#[cfg(test)]
mod tests {
    use super::{shift_webvtt_timestamps, srt_to_vtt};

    #[test]
    fn converts_srt_timestamps_to_webvtt() {
        let srt = "1\r\n00:00:01,250 --> 00:00:04,500\r\nHalo dunia!\r\n\r\n2\r\n00:00:05,000 --> 00:00:07,100\r\nBaris kedua\r\n";
        let vtt = srt_to_vtt(srt);
        assert!(vtt.starts_with("WEBVTT\n\n"));
        assert!(vtt.contains("00:00:01.250 --> 00:00:04.500"));
        assert!(vtt.contains("00:00:05.000 --> 00:00:07.100"));
        assert!(vtt.contains("Halo dunia!"));
    }

    #[test]
    fn shifts_webvtt_timestamps_positive_and_negative() {
        let vtt = "WEBVTT\n\n00:00:01.250 --> 00:00:04.500 align:middle\nHalo!\n\n01:02.000 --> 01:05.500\nKedua\n";

        let later = shift_webvtt_timestamps(vtt, 1.5);
        assert!(later.contains("00:00:02.750 --> 00:00:06.000 align:middle"));
        assert!(later.contains("00:01:03.500 --> 00:01:07.000"));

        let earlier = shift_webvtt_timestamps(vtt, -2.0);
        assert!(earlier.contains("00:00:00.000 --> 00:00:02.500 align:middle"));
        assert!(earlier.contains("00:01:00.000 --> 00:01:03.500"));
    }
}
