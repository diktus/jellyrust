# JellyRust — Native Rust Media Server & Cross-Platform Players

**JellyRust** adalah rewrite modular ala Jellyfin menggunakan **native Rust** untuk server inti dan shared SDK, dilengkapi empat player lintas-platform:

| Komponen | Lokasi | Stack | Media Engine |
|---|---|---|---|
| **Core & Client SDK** | `crates/jellyrust-core`, `crates/jellyrust-client` | Rust (`serde`, `reqwest`) | Shared DTOs, URL builders, typed async HTTP client |
| **Media Server** | `server/` | Rust (`axum`, `tokio`, `sqlx` SQLite, `argon2`, `jsonwebtoken`) | HTTP 206 Range Direct Play, FFmpeg HLS Transcoding, `ffprobe`, SRT→WebVTT |
| **Web / Desktop (Tauri)** | `clients/tauri-web/` | Pure **Tauri v2** (Rust IPC + Vite/TS/CSS Webview) | HTML5 `<video>` + `hls.js` + `<track>` WebVTT |
| **Windows Native (Slint)** | `clients/windows-slint/` | Rust + **Slint 1.9** (`jellyrust-client` + Tokio worker) | Native playback controller (siap integrasi Windows Media Foundation / libmpv) |
| **Android Native** | `clients/android-kotlin/` | **Kotlin** + Jetpack Compose Material 3 | AndroidX **Media3 (ExoPlayer)** + HLS + WebVTT |
| **macOS Native** | `clients/macos-swift/` | **Swift** + SwiftUI (`NavigationSplitView`, `@Observable`) | **AVKit / AVFoundation** (`AVPlayer` + `AVURLAsset`) |

---

## Fitur Inti Server

1. **Direct Play & HTTP Range Streaming (`206 Partial Content`)** — Streaming chunked O(1) RAM menggunakan `tokio::fs::File` + `ReaderStream` untuk seeking instan pada file video/audio berukuran besar.
2. **Autentikasi User (Argon2id + JWT + API Key)** — Mendukung `Authorization: Bearer`, `X-Emby-Token`, `MediaBrowser Token="..."`, serta `?api_key=` untuk player native & HLS. User pertama otomatis menjadi Admin.
3. **Media Folder Scanner & Ekstraksi Metadata (`ffprobe`)** — Scan folder rekursif, ekstraksi durasi, resolusi, codec video/audio, bitrate, serta indeks subtitle eksternal (`.srt`/`.vtt`) dan embedded.
4. **On-the-fly HLS Transcoding (`ffmpeg`)** — Endpoint `/Videos/:id/master.m3u8` & `/Videos/:id/hls/:segment` menjalankan transcode H.264/AAC HLS on demand dengan rewrite URL token otomatis.
5. **Konversi Subtitle `.srt` → WebVTT** — Endpoint `/Videos/:id/Subtitles/:sub_id/Stream.vtt` mengonversi `.srt` ke `WEBVTT` secara on-the-fly atau mengekstrak subtitle embedded via `ffmpeg`.
6. **Sinkronisasi Progres Tonton (Resume)** — `POST /Sessions/Playing/Progress` & `GET /Items/Resume` menyinkronkan posisi tonton antar seluruh perangkat.

---

## Cara Menjalankan

### 1. Native Rust Server (Dioptimalkan untuk STB Armbian 1GB RAM · Transcoding OFF)
Secara default, fitur **transcoding dimatikan** (`default = []` di `server/Cargo.toml` dan `JELLYRUST_ENABLE_TRANSCODING=false`) agar server bisa berjalan sangat ringan (**~6.1 MB RAM RSS live**, binary **~5.5 MB**) di **STB Armbian 1GB RAM** (`HG680P`, `B860H`, `S905X/W`, `RK3318`, `Orange Pi`, dsb.) menggunakan Direct Play HTTP Range murni.

**Install langsung di STB Armbian (otomatis deteksi `aarch64` / `armv7l` / `x86_64`, pasang binary hasil compile + aktifkan `systemctl`):**
```bash
# Opsi A: Satu baris langsung dari GitHub
curl -fsSL https://raw.githubusercontent.com/diktus/jellyrust/main/installer.sh | sudo bash

# Opsi B: Clone repo lalu jalankan installer (pakai binary di folder ./prebuilt/)
git clone https://github.com/diktus/jellyrust.git && cd jellyrust
sudo ./installer.sh
```

Build dari source (opsional):
```bash
cargo test --workspace
./deploy/armbian/build-armbian.sh aarch64   # atau armv7 / native
```

Environment variables utama (lihat `deploy/armbian/jellyrust.env.example`):
- `JELLYRUST_ENABLE_TRANSCODING=false` (default mati; untuk mengaktifkan kembali perlu kompilasi `--features transcoding` + `JELLYRUST_ENABLE_TRANSCODING=true`)
- `JELLYRUST_WORKER_THREADS=2` (default `2` worker thread dengan stack `1 MiB`)
- `JELLYRUST_DB_MAX_CONNS=4` (SQLite WAL + `cache_size = -4000` / 4 MiB + `mmap_size = 0`)
- `JELLYRUST_MAX_CONCURRENT_STREAMS=6`, `JELLYRUST_STREAM_CHUNK_BYTES=32768`
- `JELLYRUST_FETCH_ARTWORK=true` (ekstrak thumbnail publik TVMaze/iTunes tanpa API key, batas unduh 2 MiB)

### 2. Pure Tauri v2 Player (`clients/tauri-web`)
```bash
cd clients/tauri-web
npm install
npm run tauri dev
```

### 3. Windows Native Player dengan Slint (`clients/windows-slint`)
```bash
cd clients/windows-slint
cargo run --release
```

### 4. Android Native Player dengan Kotlin (`clients/android-kotlin`)
Buka folder `clients/android-kotlin` di **Android Studio** (AGP 8.7+, JDK 17+, compileSdk 35) lalu jalankan di emulator (`http://10.0.2.2:8096`) atau perangkat fisik.

### 5. macOS Native Player dengan Swift (`clients/macos-swift`)
Di macOS 14+ (Sonoma atau lebih baru) dengan Xcode 15+:
```bash
cd clients/macos-swift
swift run
# atau buka Package.swift langsung di Xcode
```

Lihat [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) untuk diagram arsitektur dan spesifikasi endpoint lengkap.
