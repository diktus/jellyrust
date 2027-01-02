use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, OnceLock,
    },
    time::Duration,
};

use futures_util::StreamExt;
use slint::{Image, SharedPixelBuffer, Weak};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::{mpsc, Mutex},
};

use crate::AppWindow;

const MPV_WINDOWS_ZIP_URL: &str =
    "https://github.com/diktus/jellyrust/releases/download/v0.1.0/mpv-windows-x86_64.zip";

static IPC_COUNTER: AtomicU64 = AtomicU64::new(1);
static MPV_INSTALL_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

#[derive(Debug, Clone)]
pub enum PlayerEvent {
    StatusUpdate {
        position_secs: f64,
        duration_secs: Option<f64>,
        paused: bool,
    },
    Ended {
        final_position_secs: f64,
    },
    Error(String),
}

#[derive(Debug, Clone)]
pub struct MpvLaunchConfig {
    pub title: String,
    pub stream_url: String,
    pub fallback_stream_url: Option<String>,
    pub start_secs: f64,
    pub is_live: bool,
    pub http_headers: Vec<(String, String)>,
    pub initial_subtitle_url: Option<String>,
}

enum MpvControlCmd {
    SetPaused(bool),
    Seek(f64),
    SetExternalSubtitle(Option<String>),
    SetSubtitleDelay(f64),
    Quit,
}

/// Handle returned by [`spawn_mpv_player`] to control an active native `mpv` theater session.
pub struct VideoPipelineHandle {
    cmd_tx: mpsc::UnboundedSender<MpvControlCmd>,
    stopped: Arc<AtomicBool>,
}

impl VideoPipelineHandle {
    pub fn set_paused(&self, paused: bool) {
        let _ = self.cmd_tx.send(MpvControlCmd::SetPaused(paused));
    }

    pub fn seek(&self, secs: f64) {
        let _ = self.cmd_tx.send(MpvControlCmd::Seek(secs.max(0.0)));
    }

    pub fn set_external_subtitle(&self, url: Option<String>) {
        let _ = self.cmd_tx.send(MpvControlCmd::SetExternalSubtitle(url));
    }

    pub fn set_subtitle_delay(&self, secs: f64) {
        let _ = self.cmd_tx.send(MpvControlCmd::SetSubtitleDelay(secs));
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let _ = self.cmd_tx.send(MpvControlCmd::Quit);
    }
}

impl Drop for VideoPipelineHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Spawns a native `mpv` hardware-accelerated video/audio player session with live 2-way JSON IPC.
/// Automatically locates `mpv.exe` (bundled, local cache, or system PATH) and on Windows downloads
/// the official prebuilt `mpv-windows-x86_64.zip` into `%LOCALAPPDATA%\JellyRust\mpv\` on first use.
pub fn spawn_mpv_player(
    weak: Weak<AppWindow>,
    cfg: MpvLaunchConfig,
    event_tx: mpsc::UnboundedSender<PlayerEvent>,
) -> VideoPipelineHandle {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<MpvControlCmd>();
    let stopped = Arc::new(AtomicBool::new(false));
    let stopped_flag = stopped.clone();

    tokio::spawn(async move {
        let mpv_path = match find_or_bootstrap_mpv(&weak).await {
            Ok(p) => p,
            Err(err) => {
                let _ = event_tx.send(PlayerEvent::Error(err));
                return;
            }
        };

        if stopped_flag.load(Ordering::SeqCst) {
            return;
        }

        let _ = weak.upgrade_in_event_loop(|win| {
            win.set_decoder_badge("Native mpv Engine (D3D11 / Hardware Decode)".into());
        });

        run_mpv_session(mpv_path, cfg, cmd_rx, stopped_flag, event_tx, weak).await;
    });

    VideoPipelineHandle { cmd_tx, stopped }
}

async fn run_mpv_session(
    mpv_path: PathBuf,
    cfg: MpvLaunchConfig,
    mut cmd_rx: mpsc::UnboundedReceiver<MpvControlCmd>,
    stopped: Arc<AtomicBool>,
    event_tx: mpsc::UnboundedSender<PlayerEvent>,
    weak: Weak<AppWindow>,
) {
    let urls_to_try: Vec<String> = match &cfg.fallback_stream_url {
        Some(fb) if fb != &cfg.stream_url => vec![cfg.stream_url.clone(), fb.clone()],
        _ => vec![cfg.stream_url.clone()],
    };

    let mut last_pos = cfg.start_secs.max(0.0);

    for (attempt_idx, url) in urls_to_try.iter().enumerate() {
        if stopped.load(Ordering::SeqCst) {
            return;
        }
        if attempt_idx > 0 {
            let _ = weak.upgrade_in_event_loop(|win| {
                win.set_status_message("Stream langsung gagal, mencoba via Proxy STB...".into());
            });
        }

        let nonce = IPC_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        #[cfg(windows)]
        let ipc_path = format!(r"\\.\pipe\jellyrust-mpv-{pid}-{nonce}");
        #[cfg(not(windows))]
        let ipc_path = format!("/tmp/jellyrust-mpv-{pid}-{nonce}.sock");

        let mut cmd = Command::new(&mpv_path);
        #[cfg(windows)]
        {
            // Hide extra console window; mpv creates its own native D3D11 video window
            cmd.creation_flags(0x0800_0000);
        }

        cmd.arg("--force-window=immediate")
            .arg("--hwdec=auto-safe")
            .arg("--keep-open=no")
            .arg("--osc=yes")
            .arg("--osd-level=1")
            .arg("--cache=yes")
            .arg(format!("--title=JellyRust - {}", cfg.title))
            .arg(format!("--input-ipc-server={ipc_path}"));

        if cfg.is_live {
            cmd.arg("--demuxer-max-bytes=64MiB")
                .arg("--hls-bitrate=max")
                .arg("--network-timeout=20");
        } else {
            cmd.arg("--demuxer-max-bytes=128MiB");
            if cfg.start_secs > 5.0 {
                cmd.arg(format!("--start={:.1}", cfg.start_secs));
            }
            if let Some(ref sub_url) = cfg.initial_subtitle_url {
                cmd.arg(format!("--sub-file={sub_url}"));
            } else {
                cmd.arg("--sid=no");
            }
        }

        // Forward per-channel HTTP headers (Referer, Origin, User-Agent) for IPTV / protected streams
        let mut header_fields: Vec<String> = Vec::new();
        for (k, v) in &cfg.http_headers {
            let key = k.trim();
            let val = v.trim();
            if key.is_empty() || val.is_empty() {
                continue;
            }
            if key.eq_ignore_ascii_case("user-agent") {
                cmd.arg(format!("--user-agent={val}"));
            } else {
                header_fields.push(format!("{key}: {val}"));
            }
        }
        if !header_fields.is_empty() {
            cmd.arg(format!("--http-header-fields={}", header_fields.join(",")));
        }

        cmd.arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        let started_at = tokio::time::Instant::now();
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                let _ = event_tx.send(PlayerEvent::Error(format!(
                    "Gagal menjalankan mpv ({}): {err}",
                    mpv_path.display()
                )));
                return;
            }
        };

        let _ = weak.upgrade_in_event_loop(|win| {
            win.set_status_message("".into());
        });

        // Connect to mpv IPC pipe (retry briefly while mpv initializes its window)
        let (ipc_exit_pos, exited_early_fail) = drive_mpv_ipc_and_wait(
            &mut child,
            &ipc_path,
            &mut cmd_rx,
            &stopped,
            &event_tx,
            last_pos,
            cfg.is_live,
        )
        .await;
        last_pos = ipc_exit_pos;

        // If live IPTV direct stream died quickly (< 8s) with error, try proxy fallback
        if cfg.is_live
            && exited_early_fail
            && attempt_idx + 1 < urls_to_try.len()
            && !stopped.load(Ordering::SeqCst)
            && started_at.elapsed() < Duration::from_secs(12)
        {
            continue;
        }

        let _ = event_tx.send(PlayerEvent::Ended {
            final_position_secs: last_pos,
        });
        return;
    }
}

async fn drive_mpv_ipc_and_wait(
    child: &mut tokio::process::Child,
    ipc_path: &str,
    cmd_rx: &mut mpsc::UnboundedReceiver<MpvControlCmd>,
    stopped: &Arc<AtomicBool>,
    event_tx: &mpsc::UnboundedSender<PlayerEvent>,
    initial_pos: f64,
    is_live: bool,
) -> (f64, bool) {
    let mut cur_pos = initial_pos;
    let mut cur_dur: Option<f64> = None;
    let mut cur_paused = false;

    // Wait up to 3.5s for mpv to create its IPC pipe
    let mut ipc_conn = None;
    for _ in 0..35 {
        if stopped.load(Ordering::SeqCst) {
            let _ = child.kill().await;
            return (cur_pos, false);
        }
        if let Ok(Some(status)) = child.try_wait() {
            return (cur_pos, !status.success());
        }
        if let Ok(stream) = connect_ipc(ipc_path).await {
            ipc_conn = Some(stream);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let Some(stream) = ipc_conn else {
        // IPC pipe couldn't connect, still wait for mpv process lifecycle & handle Stop
        loop {
            tokio::select! {
                status = child.wait() => {
                    let failed = status.map(|s| !s.success()).unwrap_or(true);
                    return (cur_pos, failed);
                }
                Some(ctrl) = cmd_rx.recv() => {
                    if matches!(ctrl, MpvControlCmd::Quit) {
                        let _ = child.kill().await;
                        return (cur_pos, false);
                    }
                }
            }
        }
    };

    let (read_half, mut write_half) = tokio::io::split(stream);
    let _ = write_half
        .write_all(
            b"{\"command\":[\"observe_property\",1,\"time-pos\"]}\n\
              {\"command\":[\"observe_property\",2,\"duration\"]}\n\
              {\"command\":[\"observe_property\",3,\"pause\"]}\n",
        )
        .await;

    let mut lines = BufReader::new(read_half).lines();
    let mut has_received_video_progress = false;

    loop {
        if stopped.load(Ordering::SeqCst) {
            let _ = write_half.write_all(b"{\"command\":[\"quit\"]}\n").await;
            tokio::time::sleep(Duration::from_millis(150)).await;
            let _ = child.kill().await;
            return (cur_pos, false);
        }

        tokio::select! {
            status = child.wait() => {
                let failed = status.map(|s| !s.success()).unwrap_or(true) && !has_received_video_progress;
                return (cur_pos, failed);
            }
            line_res = lines.next_line() => {
                match line_res {
                    Ok(Some(line)) => {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&line) {
                            if val.get("event").and_then(|v| v.as_str()) == Some("property-change") {
                                let name = val.get("name").and_then(|v| v.as_str()).unwrap_or("");
                                match name {
                                    "time-pos" => {
                                        if let Some(pos) = val.get("data").and_then(|v| v.as_f64()) {
                                            cur_pos = pos.max(0.0);
                                            if cur_pos > 0.2 {
                                                has_received_video_progress = true;
                                            }
                                            let _ = event_tx.send(PlayerEvent::StatusUpdate {
                                                position_secs: cur_pos,
                                                duration_secs: cur_dur,
                                                paused: cur_paused,
                                            });
                                        }
                                    }
                                    "duration" => {
                                        if !is_live {
                                            if let Some(d) = val.get("data").and_then(|v| v.as_f64()) {
                                                if d > 0.0 {
                                                    cur_dur = Some(d);
                                                }
                                            }
                                        }
                                    }
                                    "pause" => {
                                        if let Some(p) = val.get("data").and_then(|v| v.as_bool()) {
                                            cur_paused = p;
                                            let _ = event_tx.send(PlayerEvent::StatusUpdate {
                                                position_secs: cur_pos,
                                                duration_secs: cur_dur,
                                                paused: cur_paused,
                                            });
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    _ => {
                        // Pipe closed — wait briefly for child exit status
                        let status = child.wait().await;
                        let failed = status.map(|s| !s.success()).unwrap_or(true) && !has_received_video_progress;
                        return (cur_pos, failed);
                    }
                }
            }
            Some(ctrl) = cmd_rx.recv() => {
                match ctrl {
                    MpvControlCmd::SetPaused(p) => {
                        cur_paused = p;
                        let payload = serde_json::json!({"command": ["set_property", "pause", p]});
                        let _ = write_half.write_all(format!("{payload}\n").as_bytes()).await;
                    }
                    MpvControlCmd::Seek(secs) => {
                        cur_pos = secs;
                        let payload = serde_json::json!({"command": ["seek", secs, "absolute"]});
                        let _ = write_half.write_all(format!("{payload}\n").as_bytes()).await;
                    }
                    MpvControlCmd::SetExternalSubtitle(url_opt) => {
                        let off = serde_json::json!({"command": ["set_property", "sid", "no"]});
                        let _ = write_half.write_all(format!("{off}\n").as_bytes()).await;
                        if let Some(url) = url_opt {
                            let add = serde_json::json!({"command": ["sub-add", url, "select"]});
                            let _ = write_half.write_all(format!("{add}\n").as_bytes()).await;
                        }
                    }
                    MpvControlCmd::SetSubtitleDelay(secs) => {
                        let set_delay = serde_json::json!({"command": ["set_property", "sub-delay", secs]});
                        let _ = write_half.write_all(format!("{set_delay}\n").as_bytes()).await;
                        let osd_text = if secs.abs() < 0.05 {
                            "Delay Subtitle: 0.0s".to_string()
                        } else if secs < 0.0 {
                            format!("Subtitle lebih cepat {:.1}s ({:+.1}s)", secs.abs(), secs)
                        } else {
                            format!("Subtitle lebih lambat +{:.1}s", secs)
                        };
                        let osd = serde_json::json!({"command": ["show-text", osd_text, 1800]});
                        let _ = write_half.write_all(format!("{osd}\n").as_bytes()).await;
                    }
                    MpvControlCmd::Quit => {
                        let _ = write_half.write_all(b"{\"command\":[\"quit\"]}\n").await;
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        let _ = child.kill().await;
                        return (cur_pos, false);
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
async fn connect_ipc(
    pipe_path: &str,
) -> std::io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    tokio::net::windows::named_pipe::ClientOptions::new().open(pipe_path)
}

#[cfg(not(windows))]
async fn connect_ipc(pipe_path: &str) -> std::io::Result<tokio::net::UnixStream> {
    tokio::net::UnixStream::connect(pipe_path).await
}

async fn find_or_bootstrap_mpv(weak: &Weak<AppWindow>) -> Result<PathBuf, String> {
    if let Some(found) = find_existing_mpv().await {
        return Ok(found);
    }

    #[cfg(windows)]
    {
        let lock = MPV_INSTALL_LOCK.get_or_init(|| Mutex::new(()));
        let _guard = lock.lock().await;
        // Re-check after acquiring lock in case another click already finished downloading
        if let Some(found) = find_existing_mpv().await {
            return Ok(found);
        }
        return download_and_extract_windows_mpv(weak).await;
    }

    #[cfg(not(windows))]
    {
        let _ = weak;
        Err("mpv belum terpasang di sistem. Install dengan: sudo apt install mpv".into())
    }
}

async fn find_existing_mpv() -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("JELLYRUST_MPV") {
        let p = PathBuf::from(env_path.trim());
        if p.is_file() {
            return Some(p);
        }
    }

    let bin_name = if cfg!(windows) { "mpv.exe" } else { "mpv" };

    // 1. Next to current executable (portable JellyRust-Windows-x86_64.zip layout)
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for rel in [bin_name, "mpv/mpv.exe", "bin/mpv.exe"] {
                let candidate = dir.join(rel);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    // 2. Cached auto-downloaded mpv in %LOCALAPPDATA%\JellyRust\mpv\
    if let Some(cache_dir) = mpv_cache_dir() {
        let cached = cache_dir.join(bin_name);
        if cached.is_file() {
            return Some(cached);
        }
    }

    // 3. Common Windows installation folders
    #[cfg(windows)]
    {
        let mut candidates: Vec<PathBuf> = vec![
            PathBuf::from(r"C:\Program Files\mpv\mpv.exe"),
            PathBuf::from(r"C:\Program Files (x86)\mpv\mpv.exe"),
            PathBuf::from(r"C:\mpv\mpv.exe"),
        ];
        if let Ok(profile) = std::env::var("USERPROFILE") {
            candidates.push(PathBuf::from(&profile).join(r"scoop\apps\mpv\current\mpv.exe"));
            candidates.push(PathBuf::from(&profile).join(r"scoop\shims\mpv.exe"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(PathBuf::from(&local).join(r"Microsoft\WinGet\Links\mpv.exe"));
        }
        for c in candidates {
            if c.is_file() {
                return Some(c);
            }
        }
    }

    // 4. PATH lookup
    let mut probe = Command::new(bin_name);
    #[cfg(windows)]
    {
        probe.creation_flags(0x0800_0000);
    }
    if let Ok(status) = probe
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
    {
        if status.success() {
            return Some(PathBuf::from(bin_name));
        }
    }

    None
}

fn mpv_cache_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var("LOCALAPPDATA")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(|base| PathBuf::from(base).join("JellyRust").join("mpv"))
    }
    #[cfg(not(windows))]
    {
        std::env::var("HOME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(|base| PathBuf::from(base).join(".local/share/jellyrust/mpv"))
    }
}

#[cfg(windows)]
async fn download_and_extract_windows_mpv(weak: &Weak<AppWindow>) -> Result<PathBuf, String> {
    let dir = mpv_cache_dir()
        .ok_or_else(|| "Folder LOCALAPPDATA tidak ditemukan untuk menyimpan mesin mpv.".to_string())?;
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("Gagal membuat folder mpv: {e}"))?;

    let zip_path = dir.join("mpv-windows-x86_64.zip");
    let _ = weak.upgrade_in_event_loop(|win| {
        win.set_status_message(
            "Menyiapkan mesin pemutar video (mpv) pertama kali... mengunduh dari GitHub Release.".into(),
        );
    });

    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| format!("Gagal membuat HTTP client: {e}"))?;

    let resp = http
        .get(MPV_WINDOWS_ZIP_URL)
        .send()
        .await
        .map_err(|e| format!("Gagal mengunduh mesin pemutar video (mpv): {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Gagal mengunduh mpv (HTTP {}). Unduh paket JellyRust-Windows-x86_64.zip atau install mpv.",
            resp.status()
        ));
    }

    let total = resp.content_length().unwrap_or(0);
    let mut downloaded: u64 = 0;
    let mut last_pct: u64 = 0;
    let mut file = tokio::fs::File::create(&zip_path)
        .await
        .map_err(|e| format!("Gagal menulis file mpv.zip: {e}"))?;

    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| format!("Koneksi terputus saat mengunduh mpv: {e}"))?;
        file.write_all(&bytes)
            .await
            .map_err(|e| format!("Gagal menyimpan mpv.zip: {e}"))?;
        downloaded += bytes.len() as u64;
        if total > 0 {
            let pct = (downloaded * 100) / total;
            if pct >= last_pct + 5 || pct == 100 {
                last_pct = pct;
                let msg = format!("Mengunduh mesin pemutar video (mpv)... {pct}%");
                let _ = weak.upgrade_in_event_loop(move |win| {
                    win.set_status_message(msg.into());
                });
            }
        }
    }
    file.flush()
        .await
        .map_err(|e| format!("Gagal flush mpv.zip: {e}"))?;
    drop(file);

    let _ = weak.upgrade_in_event_loop(|win| {
        win.set_status_message("Mengekstrak mesin pemutar video (mpv)...".into());
    });

    // Extract with Windows 10/11 built-in tar.exe (fast), fallback to PowerShell Expand-Archive
    let mut tar_cmd = Command::new("tar.exe");
    tar_cmd
        .creation_flags(0x0800_0000)
        .args([
            "-xf",
            zip_path.to_string_lossy().as_ref(),
            "-C",
            dir.to_string_lossy().as_ref(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    let tar_ok = tar_cmd.status().await.map(|s| s.success()).unwrap_or(false);
    if !tar_ok {
        let ps_script = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            zip_path.to_string_lossy().replace('\'', "''"),
            dir.to_string_lossy().replace('\'', "''"),
        );
        let mut ps_cmd = Command::new("powershell.exe");
        ps_cmd
            .creation_flags(0x0800_0000)
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps_script])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let ps_ok = ps_cmd.status().await.map(|s| s.success()).unwrap_or(false);
        if !ps_ok {
            return Err("Gagal mengekstrak mpv-windows-x86_64.zip. Unduh JellyRust-Windows-x86_64.zip.".into());
        }
    }

    let _ = tokio::fs::remove_file(&zip_path).await;

    let exe_path = find_file_recursive(&dir, "mpv.exe").ok_or_else(|| {
        "mpv.exe tidak ditemukan setelah ekstraksi. Unduh paket JellyRust-Windows-x86_64.zip.".to_string()
    })?;

    let _ = weak.upgrade_in_event_loop(|win| {
        win.set_status_message("Mesin pemutar video (mpv) siap! Memutar video...".into());
    });

    Ok(exe_path)
}

#[cfg(windows)]
fn find_file_recursive(dir: &Path, filename: &str) -> Option<PathBuf> {
    let direct = dir.join(filename);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(found) = find_file_recursive(&p, filename) {
                return Some(found);
            }
        } else if p
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case(filename))
            .unwrap_or(false)
        {
            return Some(p);
        }
    }
    None
}

/// Decodes JPEG/PNG/WebP thumbnail bytes fetched from the server into a Slint `Image`.
pub fn decode_poster_image(bytes: &[u8]) -> Option<Image> {
    let dyn_img = image::load_from_memory(bytes).ok()?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let buf = SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(rgba.as_raw(), w, h);
    Some(Image::from_rgba8(buf))
}
