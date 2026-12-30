use std::{
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use slint::{Image, Rgb8Pixel, SharedPixelBuffer, Weak};
use tokio::{io::AsyncReadExt, process::Command};

use crate::AppWindow;

/// Target dimensions for the native Slint RGB24 video texture pipeline.
pub const FRAME_WIDTH: u32 = 960;
pub const FRAME_HEIGHT: u32 = 540;
pub const TARGET_FPS: u64 = 24;

/// Trait abstraction for plugging in OS-native video decoders (Windows Media Foundation
/// `IMFMediaEngine`, `libmpv` GL/D3D11 texture, or FFmpeg hardware-accelerated RGB24 pipe).
#[allow(dead_code)]
pub trait NativeFrameDecoder: Send {
    fn backend_name(&self) -> &'static str;
}

/// Handle returned by [`spawn_video_frame_pipeline`] to control pause/stop lifecycle cleanly.
pub struct VideoPipelineHandle {
    paused: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
}

impl VideoPipelineHandle {
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

impl Drop for VideoPipelineHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Spawns an asynchronous native video decoding task that pushes decoded RGB24 frames directly
/// into Slint's `AppWindow::set_video_frame(slint::Image::from_rgb8(...))`.
///
/// Strategy:
/// 1. Attempts hardware-accelerated FFmpeg (`-hwaccel auto`) decoding of the JellyRust Direct Play
///    or HLS stream into raw RGB24 frames sized to [`FRAME_WIDTH`]x[`FRAME_HEIGHT`] at 24fps.
/// 2. If `ffmpeg` is not installed or the media is audio-only, gracefully falls back to a live
///    24fps procedural RGB24 cinema visualizer rendered via the exact same `SharedPixelBuffer` path.
pub fn spawn_video_frame_pipeline(
    weak: Weak<AppWindow>,
    stream_url: String,
    start_secs: f64,
    is_audio_only: bool,
    is_live: bool,
    http_headers: Vec<(String, String)>,
) -> VideoPipelineHandle {
    let paused = Arc::new(AtomicBool::new(false));
    let stopped = Arc::new(AtomicBool::new(false));

    let p_flag = paused.clone();
    let s_flag = stopped.clone();

    tokio::spawn(async move {
        if !is_audio_only {
            let ok = run_ffmpeg_rgb24_loop(
                weak.clone(),
                &stream_url,
                start_secs,
                is_live,
                &http_headers,
                p_flag.clone(),
                s_flag.clone(),
            )
            .await;
            if ok || s_flag.load(Ordering::SeqCst) {
                return;
            }
        }

        // Fallback / audio-only live native RGB24 canvas renderer
        run_visualizer_fallback_loop(weak, is_audio_only, p_flag, s_flag).await;
    });

    VideoPipelineHandle { paused, stopped }
}

async fn run_ffmpeg_rgb24_loop(
    weak: Weak<AppWindow>,
    stream_url: &str,
    start_secs: f64,
    is_live: bool,
    http_headers: &[(String, String)],
    paused: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
) -> bool {
    let ffmpeg_bin = std::env::var("JELLYRUST_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let scale_filter = format!(
        "scale={FRAME_WIDTH}:{FRAME_HEIGHT}:force_original_aspect_ratio=decrease,pad={FRAME_WIDTH}:{FRAME_HEIGHT}:(ow-iw)/2:(oh-ih)/2,fps={TARGET_FPS}"
    );
    let seek_arg = format!("{:.2}", start_secs.max(0.0));

    let mut cmd = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        // Prevent console window flash on Windows GUI builds
        cmd.creation_flags(0x0800_0000);
    }

    cmd.args(["-hide_banner", "-loglevel", "error", "-hwaccel", "auto"]);
    if is_live {
        cmd.args([
            "-reconnect",
            "1",
            "-reconnect_streamed",
            "1",
            "-reconnect_delay_max",
            "5",
        ]);
    }

    let mut header_lines = String::new();
    for (k, v) in http_headers {
        let key = k.trim();
        let val = v.trim();
        if key.is_empty() || val.is_empty() {
            continue;
        }
        if key.eq_ignore_ascii_case("user-agent") {
            cmd.args(["-user_agent", val]);
        } else {
            header_lines.push_str(key);
            header_lines.push_str(": ");
            header_lines.push_str(val);
            header_lines.push_str("\r\n");
        }
    }
    if !header_lines.is_empty() {
        cmd.args(["-headers", &header_lines]);
    }

    if !is_live && start_secs > 1.0 {
        cmd.args(["-ss", &seek_arg]);
    }
    cmd.args([
        "-i",
        stream_url,
        "-an",
        "-vf",
        &scale_filter,
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgb24",
        "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .kill_on_drop(true);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!(error = %err, "FFmpeg not found for native RGB24 decode; switching to live fallback canvas");
            return false;
        }
    };

    let Some(mut stdout) = child.stdout.take() else {
        return false;
    };

    let badge_text = if is_live {
        format!("LIVE TV · Native RGB24 · {FRAME_WIDTH}x{FRAME_HEIGHT} · {TARGET_FPS}fps (FFmpeg)")
    } else {
        format!("Native RGB24 · {FRAME_WIDTH}x{FRAME_HEIGHT} · {TARGET_FPS}fps (FFmpeg)")
    };
    let _ = weak.upgrade_in_event_loop(move |win| {
        win.set_decoder_badge(badge_text.into());
    });

    let frame_bytes = (FRAME_WIDTH as usize) * (FRAME_HEIGHT as usize) * 3;
    let mut buf = vec![0u8; frame_bytes];
    let frame_period = Duration::from_millis(1000 / TARGET_FPS);
    let mut got_any_frame = false;

    loop {
        if stopped.load(Ordering::SeqCst) {
            let _ = child.kill().await;
            return got_any_frame;
        }

        while paused.load(Ordering::SeqCst) {
            if stopped.load(Ordering::SeqCst) {
                let _ = child.kill().await;
                return got_any_frame;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }

        let start = tokio::time::Instant::now();
        match stdout.read_exact(&mut buf).await {
            Ok(_) => {
                got_any_frame = true;
                let pixel_buf = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
                    &buf,
                    FRAME_WIDTH,
                    FRAME_HEIGHT,
                );
                let _ = weak.upgrade_in_event_loop(move |win| {
                    win.set_video_frame(Image::from_rgb8(pixel_buf));
                });

                let elapsed = start.elapsed();
                if elapsed < frame_period {
                    tokio::time::sleep(frame_period - elapsed).await;
                }
            }
            Err(_) => break,
        }
    }

    got_any_frame
}

/// Renders a smooth 24fps warm-amber cinema spectrum directly into `SharedPixelBuffer<Rgb8Pixel>`
/// when playing audio tracks or when `ffmpeg` is not installed on the local machine.
async fn run_visualizer_fallback_loop(
    weak: Weak<AppWindow>,
    is_audio_only: bool,
    paused: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
) {
    let badge = if is_audio_only {
        "Native Audio Visualizer · RGB24 24fps"
    } else {
        "Native RGB24 Canvas (Install ffmpeg for live video decode)"
    };
    let _ = weak.upgrade_in_event_loop(move |win| {
        win.set_decoder_badge(badge.into());
    });

    let w: u32 = 480;
    let h: u32 = 270;
    let mut buf = vec![0u8; (w * h * 3) as usize];
    let mut frame_idx: u64 = 0;
    let mut interval = tokio::time::interval(Duration::from_millis(1000 / TARGET_FPS));

    loop {
        interval.tick().await;
        if stopped.load(Ordering::SeqCst) {
            break;
        }
        if paused.load(Ordering::SeqCst) {
            continue;
        }

        let t = frame_idx as f32 * 0.08;
        for y in 0..h {
            let yn = y as f32 / h as f32;
            let bg_r = (13.0 + yn * 12.0) as u8;
            let bg_g = (15.0 + yn * 14.0) as u8;
            let bg_b = (20.0 + yn * 18.0) as u8;

            for x in 0..w {
                let idx = ((y * w + x) * 3) as usize;
                let xn = x as f32 / w as f32;
                let wave = 0.5
                    + 0.16 * (xn * 12.0 + t).sin()
                    + 0.08 * (xn * 25.0 - t * 1.4).cos();
                let dist = (yn - wave).abs();

                if dist < 0.018 {
                    // Warm amber JellyRust signature wave
                    let glow = 1.0 - (dist / 0.018);
                    buf[idx] = (bg_r as f32 + (229.0 - bg_r as f32) * glow) as u8;
                    buf[idx + 1] = (bg_g as f32 + (154.0 - bg_g as f32) * glow) as u8;
                    buf[idx + 2] = (bg_b as f32 + (60.0 - bg_b as f32) * glow) as u8;
                } else {
                    buf[idx] = bg_r;
                    buf[idx + 1] = bg_g;
                    buf[idx + 2] = bg_b;
                }
            }
        }

        let pixel_buf = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&buf, w, h);
        let _ = weak.upgrade_in_event_loop(move |win| {
            win.set_video_frame(Image::from_rgb8(pixel_buf));
        });

        frame_idx = frame_idx.wrapping_add(1);
    }
}

/// Decodes JPEG/PNG/WebP thumbnail bytes fetched from the server into a Slint `Image`.
pub fn decode_poster_image(bytes: &[u8]) -> Option<Image> {
    let dyn_img = image::load_from_memory(bytes).ok()?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let buf = SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(rgba.as_raw(), w, h);
    Some(Image::from_rgba8(buf))
}
