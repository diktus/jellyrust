use jellyrust_core::{PlaybackInfoDto, StreamMode};

/// Modular media playback controller for the Windows Slint native app.
///
/// Architecture note:
/// - Tracks active stream URL (Direct Play HTTP Range vs FFmpeg HLS), subtitle index, and position.
/// - Ready to bind to native Windows Media Foundation (`windows` crate `IMFMediaEngine`) or
///   `libmpv` / `gstreamer` frame textures rendered directly into `slint::Image`.
#[derive(Debug, Clone)]
pub struct NativePlayerState {
    pub playback: PlaybackInfoDto,
    pub mode: StreamMode,
    pub subtitle_index: Option<usize>,
    pub position_secs: f64,
    pub is_playing: bool,
}

impl NativePlayerState {
    pub fn start(playback: PlaybackInfoDto) -> Self {
        let mode = playback.recommended_mode;
        let position_secs = playback.item.playback_position_secs;
        let subtitle_index = if playback.subtitle_urls.is_empty() {
            None
        } else {
            Some(0)
        };
        Self {
            playback,
            mode,
            subtitle_index,
            position_secs,
            is_playing: true,
        }
    }

    pub fn active_stream_url(&self) -> &str {
        match self.mode {
            StreamMode::Direct => &self.playback.direct_stream_url,
            StreamMode::Hls => &self.playback.hls_playlist_url,
        }
    }

    pub fn mode_label(&self) -> &'static str {
        match self.mode {
            StreamMode::Direct => "Direct Play",
            StreamMode::Hls => "HLS Transcode",
        }
    }

    pub fn subtitle_label(&self) -> String {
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

    pub fn cycle_subtitle(&mut self) {
        if self.playback.subtitle_urls.is_empty() {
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
        self.mode = match self.mode {
            StreamMode::Direct => StreamMode::Hls,
            StreamMode::Hls => StreamMode::Direct,
        };
    }

    pub fn duration_secs(&self) -> f64 {
        self.playback.item.duration_secs.unwrap_or(0.0)
    }

    pub fn progress_ratio(&self) -> f32 {
        let dur = self.duration_secs();
        if dur > 0.0 {
            (self.position_secs / dur).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    }

    pub fn formatted_time(&self) -> String {
        format!(
            "{} / {}",
            format_secs(self.position_secs),
            format_secs(self.duration_secs())
        )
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
