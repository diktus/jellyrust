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

#[derive(Debug, Default, Clone, PartialEq)]
pub struct InferredMediaSpecs {
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub duration_secs: Option<f64>,
    pub bitrate: Option<i64>,
}

fn normalize_video_codec(raw: &str) -> Option<String> {
    let lower = raw.trim().to_lowercase();
    if lower.is_empty() {
        return None;
    }
    if lower.contains("hevc") || lower.contains("h265") || lower.contains("h.265") || lower.contains("x265") || lower == "hvc1" || lower == "hev1" {
        return Some("hevc".to_string());
    }
    if lower.contains("av1") || lower == "av01" {
        return Some("av1".to_string());
    }
    if lower.contains("vp9") || lower == "vp09" {
        return Some("vp9".to_string());
    }
    if lower.contains("vp8") {
        return Some("vp8".to_string());
    }
    if lower.contains("h264") || lower.contains("h.264") || lower.contains("x264") || lower.contains("avc") {
        return Some("h264".to_string());
    }
    if lower.contains("mpeg4") || lower.contains("xvid") || lower.contains("divx") {
        return Some("mpeg4".to_string());
    }
    if lower.contains("mpeg2") {
        return Some("mpeg2video".to_string());
    }
    Some(lower)
}

fn normalize_audio_codec(raw: &str) -> Option<String> {
    let lower = raw.trim().to_lowercase();
    if lower.is_empty() {
        return None;
    }
    if lower.contains("truehd") {
        return Some("truehd".to_string());
    }
    if lower.contains("eac3") || lower.contains("ec-3") || lower.contains("ddp") || lower.contains("dd+") {
        return Some("eac3".to_string());
    }
    if lower.contains("ac3") || lower.contains("ac-3") || lower == "dd5.1" || lower == "dd51" || lower == "dd2.0" {
        return Some("ac3".to_string());
    }
    if lower.contains("dts-hd") || lower.contains("dtshd") || lower.contains("dts") {
        return Some("dts".to_string());
    }
    if lower.contains("flac") {
        return Some("flac".to_string());
    }
    if lower.contains("opus") {
        return Some("opus".to_string());
    }
    if lower.contains("vorbis") {
        return Some("vorbis".to_string());
    }
    if lower.contains("mp3") {
        return Some("mp3".to_string());
    }
    if lower.contains("aac") {
        return Some("aac".to_string());
    }
    if lower.contains("pcm") || lower.contains("lpcm") {
        return Some("pcm".to_string());
    }
    Some(lower)
}

fn extract_nested_xml_tag(xml: &str, section: &str, tag: &str) -> Option<String> {
    let sec_open = format!("<{section}>");
    let sec_close = format!("</{section}>");
    let sec_start = xml.find(&sec_open)? + sec_open.len();
    let sec_end = xml[sec_start..].find(&sec_close)? + sec_start;
    let slice = &xml[sec_start..sec_end];

    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = slice.find(&open)? + open.len();
    let end = slice[start..].find(&close)? + start;
    let val = slice[start..end].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

/// Infers video/audio codecs, resolution, duration, and approximate bitrate from:
/// 1) Kodi/Jellyfin/TMM `.nfo` `<streamdetails>` XML (if provided),
/// 2) Release tags in the filename (e.g. `1080p`, `x265`, `HEVC`, `x264`, `AAC`, `DDP5.1`, `EAC3`, `DTS`),
/// 3) Container/size/duration fallback calculation so players always display rich codec metadata even on low-RAM STB / Google Drive without `ffprobe`.
pub fn infer_media_specs(
    filename: &str,
    container: &str,
    nfo_xml: Option<&str>,
    size_bytes: i64,
    known_width: Option<i32>,
    known_height: Option<i32>,
    known_duration_secs: Option<f64>,
) -> InferredMediaSpecs {
    let mut specs = InferredMediaSpecs {
        width: known_width,
        height: known_height,
        duration_secs: known_duration_secs,
        ..Default::default()
    };

    // 1. Extract authoritative `<streamdetails>` from `.nfo` when available.
    if let Some(xml) = nfo_xml {
        if let Some(vc) = extract_nested_xml_tag(xml, "video", "codec") {
            specs.video_codec = normalize_video_codec(&vc);
        }
        if let Some(ac) = extract_nested_xml_tag(xml, "audio", "codec") {
            let mut label = normalize_audio_codec(&ac).unwrap_or(ac);
            if let Some(ch) = extract_nested_xml_tag(xml, "audio", "channels")
                .and_then(|c| c.parse::<u32>().ok())
            {
                let ch_tag = match ch {
                    8 => " 7.1",
                    6 => " 5.1",
                    2 => " 2.0",
                    1 => " 1.0",
                    _ => "",
                };
                if !ch_tag.is_empty() {
                    label.push_str(ch_tag);
                }
            }
            specs.audio_codec = Some(label);
        }
        if specs.width.is_none() {
            specs.width = extract_nested_xml_tag(xml, "video", "width")
                .and_then(|v| v.parse::<i32>().ok())
                .filter(|&w| w > 0);
        }
        if specs.height.is_none() {
            specs.height = extract_nested_xml_tag(xml, "video", "height")
                .and_then(|v| v.parse::<i32>().ok())
                .filter(|&h| h > 0);
        }
        if specs.duration_secs.is_none() {
            specs.duration_secs = extract_nested_xml_tag(xml, "video", "durationinseconds")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|&d| d > 0.0);
        }
    }

    // 2. Parse normalized tokens from the filename (handles brackets, dots, hyphens, spaces).
    let lower = filename.to_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '+' && c != '.')
        .filter(|t| !t.is_empty())
        .collect();

    let has_any = |needles: &[&str]| -> bool {
        tokens.iter().any(|t| {
            let clean = t.trim_matches('.');
            needles.iter().any(|n| clean == *n || clean.contains(n))
        })
    };

    if specs.video_codec.is_none() {
        let mut vc = if has_any(&["hevc", "x265", "h265", "h.265"]) {
            Some("hevc".to_string())
        } else if has_any(&["av1", "av01"]) {
            Some("av1".to_string())
        } else if has_any(&["vp9"]) {
            Some("vp9".to_string())
        } else if has_any(&["x264", "h264", "h.264", "avc"]) {
            Some("h264".to_string())
        } else if has_any(&["xvid", "divx", "mpeg4"]) {
            Some("mpeg4".to_string())
        } else {
            None
        };

        if let Some(ref mut v) = vc {
            if has_any(&["10bit", "10-bit", "hi10p"]) && !v.contains("10bit") {
                v.push_str(" 10-bit");
            }
            if has_any(&["hdr10+", "hdr10", "hdr"]) {
                v.push_str(" HDR");
            } else if tokens.iter().any(|t| *t == "dv" || *t == "dovi" || *t == "dolbyvision") {
                v.push_str(" DV");
            }
        }
        specs.video_codec = vc;
    }

    if specs.audio_codec.is_none() {
        let mut ac = if has_any(&["truehd"]) {
            Some("truehd".to_string())
        } else if has_any(&["ddp5.1", "ddp51", "ddp2.0", "ddp", "dd+", "eac3", "ec-3", "eac-3"]) {
            Some("eac3".to_string())
        } else if has_any(&["dts-hd", "dtshd", "dts"]) {
            Some("dts".to_string())
        } else if has_any(&["dd5.1", "dd51", "ac3", "ac-3"]) {
            Some("ac3".to_string())
        } else if has_any(&["flac"]) {
            Some("flac".to_string())
        } else if has_any(&["opus"]) {
            Some("opus".to_string())
        } else if has_any(&["aac", "aac2.0", "aac5.1"]) {
            Some("aac".to_string())
        } else if has_any(&["mp3"]) {
            Some("mp3".to_string())
        } else {
            None
        };

        if let Some(ref mut a) = ac {
            if has_any(&["atmos"]) {
                a.push_str(" Atmos");
            } else if has_any(&["7.1", "71ch"]) {
                a.push_str(" 7.1");
            } else if has_any(&["5.1", "51ch", "ddp5.1", "dd5.1", "aac5.1"]) {
                a.push_str(" 5.1");
            } else if has_any(&["2.0", "aac2.0", "ddp2.0"]) {
                a.push_str(" 2.0");
            }
        }
        specs.audio_codec = ac;
    }

    if specs.height.is_none() {
        if has_any(&["2160p", "4k", "uhd"]) {
            specs.width = Some(3840);
            specs.height = Some(2160);
        } else if has_any(&["1080p", "1080i", "fhd"]) {
            specs.width = Some(1920);
            specs.height = Some(1080);
        } else if has_any(&["720p"]) {
            specs.width = Some(1280);
            specs.height = Some(720);
        } else if has_any(&["576p"]) {
            specs.width = Some(1024);
            specs.height = Some(576);
        } else if has_any(&["480p"]) {
            specs.width = Some(854);
            specs.height = Some(480);
        }
    }

    // 3. Container-based audio fallback for pure audio containers.
    let cont = container.to_lowercase();
    if specs.audio_codec.is_none() && matches!(cont.as_str(), "mp3" | "flac" | "opus" | "ogg" | "wav" | "m4a") {
        specs.audio_codec = Some(match cont.as_str() {
            "m4a" => "aac".to_string(),
            "ogg" => "vorbis".to_string(),
            "wav" => "pcm".to_string(),
            other => other.to_string(),
        });
    }

    // 4. Calculate approximate total bitrate from file size and duration if known.
    if size_bytes > 0 {
        if let Some(dur) = specs.duration_secs {
            if dur >= 1.0 {
                specs.bitrate = Some(((size_bytes as f64 * 8.0) / dur) as i64);
            }
        }
    }

    specs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infers_codecs_from_drive_filenames_and_nfo() {
        let s1 = infer_media_specs(
            "[DLNime.web.id] Spider-Man Brand New Day (2026) [1080p AMZN Web-DL x265 DDP5.1].mkv",
            "mkv",
            None,
            2_400_000_000,
            None,
            None,
            Some(7200.0),
        );
        assert_eq!(s1.video_codec.as_deref(), Some("hevc"));
        assert_eq!(s1.audio_codec.as_deref(), Some("eac3 5.1"));
        assert_eq!(s1.height, Some(1080));
        assert!(s1.bitrate.unwrap_or(0) > 2_000_000);

        let s2 = infer_media_specs(
            "F1 (2025) 1080p AAC-v2026-07-24-020854-925.mp4",
            "mp4",
            Some(
                "<movie><fileinfo><streamdetails><video><codec>h264</codec><width>1920</width><height>800</height><durationinseconds>9300</durationinseconds></video><audio><codec>aac</codec><channels>6</channels></audio></streamdetails></fileinfo></movie>",
            ),
            3_500_000_000,
            None,
            None,
            None,
        );
        assert_eq!(s2.video_codec.as_deref(), Some("h264"));
        assert_eq!(s2.audio_codec.as_deref(), Some("aac 5.1"));
        assert_eq!(s2.width, Some(1920));
        assert_eq!(s2.height, Some(800));
        assert_eq!(s2.duration_secs, Some(9300.0));
    }
}

