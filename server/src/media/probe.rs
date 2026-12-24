use std::path::Path;

use serde::Deserialize;
use tokio::process::Command;

#[derive(Debug, Default, Clone)]
pub struct EmbeddedSubtitle {
    pub stream_index: i32,
    pub language: String,
    pub title: String,
    pub codec_name: String,
}

#[derive(Debug, Default, Clone)]
pub struct ProbeMetadata {
    pub duration_secs: Option<f64>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub bitrate: Option<i64>,
    pub embedded_subtitles: Vec<EmbeddedSubtitle>,
}

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    format: Option<FfprobeFormat>,
    #[serde(default)]
    streams: Vec<FfprobeStream>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
    bit_rate: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    index: i32,
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<i32>,
    height: Option<i32>,
    #[serde(default)]
    tags: std::collections::HashMap<String, String>,
}

/// Runs `ffprobe` to extract technical media metadata and embedded subtitle streams.
/// Gracefully returns `ProbeMetadata::default()` if `ffprobe` is missing or fails.
pub async fn probe_media(ffprobe_bin: &str, path: &Path) -> ProbeMetadata {
    let output = match Command::new(ffprobe_bin)
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .await
    {
        Ok(out) if out.status.success() => out,
        Ok(out) => {
            tracing::debug!(
                path = %path.display(),
                code = ?out.status.code(),
                "ffprobe returned non-zero status; falling back to basic file metadata"
            );
            return ProbeMetadata::default();
        }
        Err(err) => {
            tracing::debug!(
                error = %err,
                "ffprobe unavailable; falling back to basic file metadata"
            );
            return ProbeMetadata::default();
        }
    };

    let parsed: FfprobeOutput = match serde_json::from_slice(&output.stdout) {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!(error = %err, path = %path.display(), "Failed to parse ffprobe JSON");
            return ProbeMetadata::default();
        }
    };

    let mut meta = ProbeMetadata::default();

    if let Some(fmt) = parsed.format {
        meta.duration_secs = fmt.duration.and_then(|d| d.parse::<f64>().ok());
        meta.bitrate = fmt.bit_rate.and_then(|b| b.parse::<i64>().ok());
    }

    for stream in parsed.streams {
        match stream.codec_type.as_deref() {
            Some("video") if meta.video_codec.is_none() => {
                meta.video_codec = stream.codec_name;
                meta.width = stream.width;
                meta.height = stream.height;
            }
            Some("audio") if meta.audio_codec.is_none() => {
                meta.audio_codec = stream.codec_name;
            }
            Some("subtitle") => {
                let lang = stream
                    .tags
                    .get("language")
                    .cloned()
                    .unwrap_or_else(|| "und".to_string());
                let title = stream
                    .tags
                    .get("title")
                    .cloned()
                    .unwrap_or_else(|| format!("Subtitle ({lang})"));
                meta.embedded_subtitles.push(EmbeddedSubtitle {
                    stream_index: stream.index,
                    language: lang,
                    title,
                    codec_name: stream.codec_name.unwrap_or_else(|| "subrip".into()),
                });
            }
            _ => {}
        }
    }

    meta
}
