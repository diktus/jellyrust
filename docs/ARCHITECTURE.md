# Arsitektur Ekosistem JellyRust

## Diagram Arsitektur

```mermaid
flowchart TB
    subgraph Server["JellyRust Native Server (Rust / Axum / SQLite)"]
        API["REST & Streaming Router"]
        Auth["Argon2 + JWT + API Key Auth"]
        Scan["Media Scanner + ffprobe"]
        Direct["Direct Play (HTTP 206 Range)"]
        HLS["FFmpeg HLS TranscodeManager"]
        Sub["SRT -> WebVTT + Embedded Sub Extractor"]
        DB[("SQLite (users, libraries, media_items, subtitles, playback_progress)")]
        API --> Auth
        API --> Scan --> DB
        API --> Direct
        API --> HLS
        API --> Sub
        Auth --> DB
    end

    subgraph SharedRust["Shared Rust Crates"]
        Core["jellyrust-core (DTOs & URL Builders)"]
        Client["jellyrust-client (Typed Async HTTP SDK)"]
        Client --> Core
    end

    subgraph Players["Native & Desktop Players"]
        Tauri["Pure Tauri v2 Player\n(src-tauri Rust IPC + Webview HLS.js)"]
        Slint["Windows Native Player\n(Rust + Slint UI)"]
        Android["Android Native Player\n(Kotlin + Compose + Media3 ExoPlayer)"]
        MacOS["macOS Native Player\n(Swift + SwiftUI + AVKit AVPlayer)"]
    end

    Tauri --> Client
    Slint --> Client
    Client --> API
    Android --> API
    MacOS --> API
```

## Kontrak REST & Streaming API

| Method | Path | Deskripsi |
|---|---|---|
| `GET` | `/health` | Health check server |
| `GET` | `/System/Info/Public` | Info publik server, versi, ketersediaan `ffmpeg`/`ffprobe` |
| `POST` | `/Users/Register` | Registrasi user (user pertama otomatis Admin) |
| `POST` | `/Users/AuthenticateByName` | Login user & menerbitkan JWT Bearer token |
| `GET` | `/Users/Me` | Profil user terautentikasi |
| `POST` | `/Users/ApiKeys` | Membuat API key persisten (`X-Emby-Token` / `?api_key=`) |
| `GET` / `POST` | `/Libraries` | Daftar & tambah folder library media (Admin) |
| `POST` | `/Libraries/:id/Scan` | Trigger scan folder + ekstraksi `ffprobe` + indeks subtitle |
| `GET` | `/Items` | Katalog media (`?library_id=&series_id=&season_number=&search=`) + progres tonton user |
| `GET` | `/Items/Resume` | Daftar media yang sedang ditonton (Continue Watching) |
| `GET` | `/Items/:id` | Detail media, info episode/season & daftar subtitle |
| `GET` | `/Shows` | Daftar TV Series terdeteksi beserta jumlah Season & Episode |
| `GET` | `/Shows/:id` | Detail TV Series lengkap dengan pengelompokan Season & Episode terurut |
| `GET` | `/Shows/:id/Seasons` | Daftar Season milik suatu TV Series |
| `GET` | `/Shows/:id/Seasons/:num/Episodes` | Daftar Episode terurut dalam satu Season |
| `GET` | `/Items/:id/Images/Primary` | Thumbnail / poster media tersimpan dari cache lokal |
| `POST` | `/Items/:id/Images/Refresh` | Ekstraksi thumbnail & sinopsis dari sumber publik (TVMaze / iTunes / TMDB / sidecar / FFmpeg) |
| `GET` | `/Shows/:id/Images/Primary` | Poster TV Series dari cache lokal |
| `POST` | `/Shows/:id/Images/Refresh` | Ekstraksi poster & sinopsis TV Series dari sumber publik |
| `GET` | `/Videos/:id/stream` | Direct Play dengan dukungan penuh HTTP `206 Partial Content` |
| `GET` | `/Videos/:id/master.m3u8` | Memulai sesi FFmpeg HLS on-the-fly dan mengembalikan playlist |
| `GET` | `/Videos/:id/hls/:segment` | Mengirim segmen HLS `.ts`/`.m4s` dengan proteksi path traversal |
| `GET` | `/Videos/:id/Subtitles/:sub_id/Stream.vtt` | Mengirim subtitle `.vtt` (konversi `.srt`→`.vtt` atau ekstrak embedded) |
| `POST` | `/Sessions/Playing/Progress` | Menyimpan posisi tonton & menandai selesai otomatis (>=90%) |
| `GET` | `/Users/Items/:id/Progress` | Mengambil posisi tonton terakhir untuk item tertentu |

## Roadmap Pengembangan Bertahap

1. **Fase 1 (Selesai — Pondasi & Scaffolding Lengkap)**: Monorepo Rust, server fungsional dengan semua fitur inti + test otomatis, shared SDK, dan 4 proyek player terstruktur.
2. **Fase 2 (Hardware Decoding & Native Video Surface)**:
   - Windows Slint: Binding frame video `IMFMediaEngine` (Windows Media Foundation) atau `libmpv` ke tekstur `slint::Image`.
   - Server: Hardware acceleration (`nvenc`, `vaapi`, `videotoolbox`) untuk `TranscodeManager`.
3. **Fase 3 (Metadata & Artwork)**:
   - Integrasi scraper TMDB/MusicBrainz opsional, ekstraksi thumbnail frame via `ffmpeg`, dan endpoint `/Items/:id/Images/Primary`.
4. **Fase 4 (Ekspansi Ekosistem)**:
   - SyncPlay (nonton bareng via WebSocket), koleksi/playlist, dukungan TV Shows (Season/Episode hierarchy), dan offline download untuk Android & macOS.
