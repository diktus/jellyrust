use jellyrust_core::{IptvChannelDto, MediaItemDto, MediaKind, PlaybackInfoDto, StreamMode};

/// Modular media playback controller for the Windows Slint native app.
/// Always defaults to Direct Play when the server has transcoding disabled (1GB RAM STB).
#[derive(Debug, Clone)]
pub struct NativePlayerState {
    pub playback: PlaybackInfoDto,
    pub mode: StreamMode,
    pub subtitle_index: Option<usize>,
    pub subtitle_delay_secs: f64,
    pub position_secs: f64,
    pub is_playing: bool,
    pub is_live: bool,
    pub live_channel_id: Option<String>,
    pub live_headers: Vec<(String, String)>,
}

impl NativePlayerState {
    pub fn start(playback: PlaybackInfoDto, resume: bool, transcoding_enabled: bool) -> Self {
        let mode = if transcoding_enabled {
            playback.recommended_mode
        } else {
            StreamMode::Direct
        };
        let position_secs = if resume && !playback.item.played && playback.item.playback_position_secs > 5.0 {
            playback.item.playback_position_secs
        } else {
            0.0
        };
        let subtitle_index = match playback.item.preferred_subtitle.as_deref().map(str::trim) {
            Some("off") | Some("none") => None,
            Some(pref) if !pref.is_empty() => playback
                .subtitle_urls
                .iter()
                .position(|s| s.id == pref)
                .or_else(|| if playback.subtitle_urls.is_empty() { None } else { Some(0) }),
            _ => {
                if playback.subtitle_urls.is_empty() {
                    None
                } else {
                    Some(0)
                }
            }
        };
        Self {
            playback,
            mode,
            subtitle_index,
            subtitle_delay_secs: 0.0,
            position_secs,
            is_playing: true,
            is_live: false,
            live_channel_id: None,
            live_headers: Vec::new(),
        }
    }

    pub fn start_live(channel: &IptvChannelDto, stream_url: String) -> Self {
        let mut headers = Vec::new();
        if let Some(ref ua) = channel.http_user_agent {
            let trimmed = ua.trim();
            if !trimmed.is_empty() {
                headers.push(("User-Agent".to_string(), trimmed.to_string()));
            }
        }
        if let Some(ref referer) = channel.http_referrer {
            let trimmed = referer.trim();
            if !trimmed.is_empty() {
                headers.push(("Referer".to_string(), trimmed.to_string()));
                if let Some(origin) = extract_origin(trimmed) {
                    headers.push(("Origin".to_string(), origin));
                }
            }
        }

        let live_item = MediaItemDto {
            id: channel.id.clone(),
            library_id: channel.library_id.clone(),
            title: channel.name.clone(),
            kind: MediaKind::Video,
            container: "HLS LIVE".into(),
            size_bytes: 0,
            duration_secs: None,
            width: None,
            height: None,
            video_codec: Some("LIVE IPTV".into()),
            audio_codec: Some(channel.category.clone()),
            bitrate: None,
            subtitles: Vec::new(),
            playback_position_secs: 0.0,
            played: false,
            updated_at: channel.updated_at,
            series_id: None,
            series_name: None,
            season_number: None,
            episode_number: None,
            episode_title: None,
            overview: channel.now_playing.clone(),
            has_poster: false,
            poster_url: None,
            preferred_subtitle: None,
        };

        let playback = PlaybackInfoDto {
            item: live_item,
            direct_stream_url: stream_url.clone(),
            hls_playlist_url: stream_url,
            subtitle_urls: Vec::new(),
            recommended_mode: StreamMode::Direct,
        };

        Self {
            playback,
            mode: StreamMode::Direct,
            subtitle_index: None,
            subtitle_delay_secs: 0.0,
            position_secs: 0.0,
            is_playing: true,
            is_live: true,
            live_channel_id: Some(channel.id.clone()),
            live_headers: headers,
        }
    }

    pub fn adjust_subtitle_delay(&mut self, delta: f64) -> f64 {
        let next = ((self.subtitle_delay_secs + delta) * 10.0).round() / 10.0;
        self.subtitle_delay_secs = next.clamp(-600.0, 600.0);
        self.subtitle_delay_secs
    }

    pub fn reset_subtitle_delay(&mut self) -> f64 {
        self.subtitle_delay_secs = 0.0;
        0.0
    }

    pub fn subtitle_delay_label(&self) -> String {
        if self.subtitle_delay_secs.abs() < 0.05 {
            "0.0s".into()
        } else {
            format!("{:+.1}s", self.subtitle_delay_secs)
        }
    }

    pub fn active_stream_url(&self) -> &str {
        match self.mode {
            StreamMode::Direct => &self.playback.direct_stream_url,
            StreamMode::Hls => &self.playback.hls_playlist_url,
        }
    }

    pub fn mode_label(&self) -> &'static str {
        if self.is_live {
            return "LIVE TV";
        }
        match self.mode {
            StreamMode::Direct => "Direct Play",
            StreamMode::Hls => "HLS Transcode",
        }
    }

    pub fn subtitle_label(&self) -> String {
        if self.is_live {
            return "Live".into();
        }
        match self.subtitle_index {
            Some(idx) => self
                .playback
                .subtitle_urls
                .get(idx)
                .map(|s| format!("{} ({})", s.title, s.language))
                .unwrap_or_else(|| "Off".into()),
            None => "Off".into(),
        }
    }

    pub fn preferred_subtitle_value(&self) -> Option<String> {
        if self.is_live {
            return None;
        }
        match self.subtitle_index {
            Some(idx) => self.playback.subtitle_urls.get(idx).map(|s| s.id.clone()),
            None => Some("off".into()),
        }
    }

    pub fn active_subtitle_url(&self) -> Option<String> {
        if self.is_live {
            return None;
        }
        self.subtitle_index
            .and_then(|idx| self.playback.subtitle_urls.get(idx))
            .map(|s| s.url.clone())
    }

    pub fn cycle_subtitle(&mut self) {
        if self.is_live || self.playback.subtitle_urls.is_empty() {
            self.subtitle_index = None;
            return;
        }
        self.subtitle_index = match self.subtitle_index {
            None => Some(0),
            Some(i) if i + 1 < self.playback.subtitle_urls.len() => Some(i + 1),
            Some(_) => None,
        };
    }

    pub fn toggle_mode(&mut self) {
        if self.is_live {
            return;
        }
        self.mode = match self.mode {
            StreamMode::Direct => StreamMode::Hls,
            StreamMode::Hls => StreamMode::Direct,
        };
    }

    pub fn duration_secs(&self) -> f64 {
        if self.is_live {
            0.0
        } else {
            self.playback.item.duration_secs.unwrap_or(0.0)
        }
    }

    pub fn progress_ratio(&self) -> f32 {
        if self.is_live {
            return 1.0;
        }
        let dur = self.duration_secs();
        if dur > 0.0 {
            (self.position_secs / dur).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    }

    pub fn formatted_time(&self) -> String {
        if self.is_live {
            return format!("LIVE | {}", format_secs(self.position_secs));
        }
        format!(
            "{} / {}",
            format_secs(self.position_secs),
            format_secs(self.duration_secs())
        )
    }
}

fn extract_origin(url: &str) -> Option<String> {
    let scheme_end = url.find("://")?;
    let rest = &url[scheme_end + 3..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    let host = &rest[..host_end];
    if host.is_empty() {
        None
    } else {
        Some(format!("{}://{}", &url[..scheme_end], host))
    }
}

pub fn format_secs(secs: f64) -> String {
    let total = secs.max(0.0) as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn format_resolution(width: Option<i32>, height: Option<i32>) -> String {
    match (width, height) {
        (Some(w), Some(h)) if h >= 2000 || w >= 3800 => "4K".into(),
        (_, Some(h)) if h >= 1000 => "1080p".into(),
        (_, Some(h)) if h >= 700 => "720p".into(),
        (_, Some(h)) if h > 0 => format!("{h}p"),
        _ => String::new(),
    }
}

pub fn format_resolution_detail(width: Option<i32>, height: Option<i32>) -> String {
    let tag = format_resolution(width, height);
    match (width, height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => {
            if tag.is_empty() {
                format!("{w}x{h}")
            } else {
                format!("{w}x{h} ({tag})")
            }
        }
        _ if !tag.is_empty() => tag,
        _ => "Otomatis".into(),
    }
}

pub fn format_codec(raw: Option<&str>) -> String {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let l = s.to_lowercase();
    if l == "hevc" {
        "HEVC (H.265)".into()
    } else if l.starts_with("hevc ") {
        format!("HEVC (H.265) {}", &s[5..])
    } else if l == "h264" {
        "H.264 (AVC)".into()
    } else if l.starts_with("h264 ") {
        format!("H.264 (AVC) {}", &s[5..])
    } else if l == "eac3" {
        "EAC3 (DD+)".into()
    } else if l.starts_with("eac3 ") {
        format!("EAC3 (DD+) {}", &s[5..])
    } else if l == "ac3" {
        "AC3 (Dolby)".into()
    } else if l.starts_with("ac3 ") {
        format!("AC3 (Dolby) {}", &s[4..])
    } else {
        s.to_uppercase()
    }
}

pub fn format_bitrate(bps: Option<i64>) -> String {
    match bps {
        Some(b) if b >= 1_000_000 => format!("{:.1} Mbps", b as f64 / 1_000_000.0),
        Some(b) if b > 0 => format!("{} kbps", b / 1000),
        _ => "-".into(),
    }
}

pub fn format_bytes(bytes: i64) -> String {
    if bytes <= 0 {
        return "-".into();
    }
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut idx = 0;
    while v >= 1024.0 && idx < units.len() - 1 {
        v /= 1024.0;
        idx += 1;
    }
    if v >= 10.0 || idx < 2 {
        format!("{v:.0} {}", units[idx])
    } else {
        format!("{v:.1} {}", units[idx])
    }
}
