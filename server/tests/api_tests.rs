use axum::{
    body::Body,
    http::{header, Request, StatusCode},
};
use http_body_util::BodyExt;
use jellyrust_core::{
    AuthResponse, CreateLibraryRequest, ItemsResponse, LibraryDto, LibraryKind,
    PlaybackProgressDto, PlaybackProgressRequest, RegisterRequest, ScanReport, SeriesDetailDto,
    SeriesListResponse,
};
use jellyrust_server::{build_app, config::ServerConfig};
use tower::ServiceExt;

#[tokio::test]
async fn end_to_end_auth_scan_range_stream_subtitle_and_progress() {
    let media_dir = tempfile::tempdir().unwrap();
    let transcode_dir = tempfile::tempdir().unwrap();
    let artwork_dir = tempfile::tempdir().unwrap();

    // Create a synthetic MP4 payload + sidecar Indonesian SRT subtitle + local poster thumbnail.
    let video_path = media_dir.path().join("Sintel.2026.mp4");
    let payload = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    tokio::fs::write(&video_path, payload).await.unwrap();

    let srt_path = media_dir.path().join("Sintel.2026.id.srt");
    tokio::fs::write(
        &srt_path,
        "1\r\n00:00:01,000 --> 00:00:03,500\r\nSelamat datang di JellyRust!\r\n",
    )
    .await
    .unwrap();

    // Synthetic JPEG header bytes for sidecar thumbnail verification
    let thumb_path = media_dir.path().join("Sintel.2026.jpg");
    tokio::fs::write(&thumb_path, b"\xFF\xD8\xFF\xE0JFIF-MOCK")
        .await
        .unwrap();

    let config = ServerConfig {
        bind_addr: "127.0.0.1:0".into(),
        server_name: "Test JellyRust STB".into(),
        database_url: "sqlite::memory:".into(),
        jwt_secret: "test-secret".into(),
        transcode_dir: transcode_dir.path().to_path_buf(),
        artwork_dir: artwork_dir.path().to_path_buf(),
        fetch_public_artwork: false, // Deterministic offline test
        tmdb_api_key: None,
        transcoding_enabled: false,
        worker_threads: 2,
        db_max_connections: 4,
        max_concurrent_streams: 6,
        stream_chunk_bytes: 32 * 1024,
        ffmpeg_bin: "ffmpeg".into(),
        ffprobe_bin: "ffprobe".into(),
        auto_scan_enabled: false,
        auto_scan_interval_secs: 300,
    };

    let (app, _) = build_app(config).await.unwrap();

    // 0. Verify GET / returns 200 OK (JSON by default, HTML for browsers) & /System/Info/Public reports transcoding_enabled = false
    let root_json_resp = app
        .clone()
        .oneshot(Request::builder().method("GET").uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(root_json_resp.status(), StatusCode::OK);

    let root_html_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/")
                .header(header::ACCEPT, "text/html")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(root_html_resp.status(), StatusCode::OK);
    let html_body = String::from_utf8(
        root_html_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(html_body.contains("JellyRust — Media Player"));

    let info_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/System/Info/Public")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(info_resp.status(), StatusCode::OK);
    let sys_info: jellyrust_core::PublicSystemInfo =
        serde_json::from_slice(&info_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(!sys_info.transcoding_enabled);

    // 1. Register initial admin user
    let reg_req = Request::builder()
        .method("POST")
        .uri("/Users/Register")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            serde_json::to_vec(&RegisterRequest {
                username: "admin".into(),
                password: "password123".into(),
            })
            .unwrap(),
        ))
        .unwrap();
    let reg_resp = app.clone().oneshot(reg_req).await.unwrap();
    assert_eq!(reg_resp.status(), StatusCode::OK);
    let auth: AuthResponse =
        serde_json::from_slice(&reg_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(auth.user.is_admin);
    let bearer = format!("Bearer {}", auth.access_token);

    // 2. Create library pointing to temp media dir
    let lib_req = Request::builder()
        .method("POST")
        .uri("/Libraries")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, &bearer)
        .body(Body::from(
            serde_json::to_vec(&CreateLibraryRequest {
                name: "Movies".into(),
                path: media_dir.path().to_string_lossy().to_string(),
                kind: LibraryKind::Movies,
            })
            .unwrap(),
        ))
        .unwrap();
    let lib_resp = app.clone().oneshot(lib_req).await.unwrap();
    assert_eq!(lib_resp.status(), StatusCode::OK);
    let lib: LibraryDto =
        serde_json::from_slice(&lib_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();

    // 3. Trigger library scan
    let scan_req = Request::builder()
        .method("POST")
        .uri(format!("/Libraries/{}/Scan", lib.id))
        .header(header::AUTHORIZATION, &bearer)
        .body(Body::empty())
        .unwrap();
    let scan_resp = app.clone().oneshot(scan_req).await.unwrap();
    assert_eq!(scan_resp.status(), StatusCode::OK);
    let report: ScanReport =
        serde_json::from_slice(&scan_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(report.added_items, 1);
    assert_eq!(report.subtitles_indexed, 1);
    assert_eq!(report.artwork_fetched, 1);

    // 4. List items and inspect indexed subtitle & poster
    let items_req = Request::builder()
        .method("GET")
        .uri("/Items")
        .header(header::AUTHORIZATION, &bearer)
        .body(Body::empty())
        .unwrap();
    let items_resp = app.clone().oneshot(items_req).await.unwrap();
    assert_eq!(items_resp.status(), StatusCode::OK);
    let items: ItemsResponse =
        serde_json::from_slice(&items_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(items.items.len(), 1);
    let item = &items.items[0];
    assert_eq!(item.subtitles.len(), 1);
    assert_eq!(item.subtitles[0].language, "id");
    assert!(item.has_poster);

    // 4b. Verify Primary Thumbnail endpoint
    let img_req = Request::builder()
        .method("GET")
        .uri(format!(
            "/Items/{}/Images/Primary?api_key={}",
            item.id, auth.access_token
        ))
        .body(Body::empty())
        .unwrap();
    let img_resp = app.clone().oneshot(img_req).await.unwrap();
    assert_eq!(img_resp.status(), StatusCode::OK);
    assert_eq!(
        img_resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "image/jpeg"
    );
    let img_bytes = img_resp.into_body().collect().await.unwrap().to_bytes();
    assert!(img_bytes.starts_with(b"\xFF\xD8\xFF"));

    // 5. Verify HTTP 206 Range Direct Play streaming
    let stream_req = Request::builder()
        .method("GET")
        .uri(format!(
            "/Videos/{}/stream?api_key={}",
            item.id, auth.access_token
        ))
        .header(header::RANGE, "bytes=10-19")
        .body(Body::empty())
        .unwrap();
    let stream_resp = app.clone().oneshot(stream_req).await.unwrap();
    assert_eq!(stream_resp.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        stream_resp
            .headers()
            .get(header::CONTENT_RANGE)
            .unwrap()
            .to_str()
            .unwrap(),
        format!("bytes 10-19/{}", payload.len())
    );
    let chunk = stream_resp.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&chunk[..], b"ABCDEFGHIJ");

    // 5b. Verify HLS transcoding endpoint returns 501 Not Implemented when transcoding is disabled
    let hls_req = Request::builder()
        .method("GET")
        .uri(format!(
            "/Videos/{}/master.m3u8?api_key={}",
            item.id, auth.access_token
        ))
        .body(Body::empty())
        .unwrap();
    let hls_resp = app.clone().oneshot(hls_req).await.unwrap();
    assert_eq!(hls_resp.status(), StatusCode::NOT_IMPLEMENTED);

    // 6. Verify SRT -> WebVTT subtitle endpoint
    let sub_req = Request::builder()
        .method("GET")
        .uri(format!(
            "/Videos/{}/Subtitles/{}/Stream.vtt?api_key={}",
            item.id, item.subtitles[0].id, auth.access_token
        ))
        .body(Body::empty())
        .unwrap();
    let sub_resp = app.clone().oneshot(sub_req).await.unwrap();
    assert_eq!(sub_resp.status(), StatusCode::OK);
    let vtt_text = String::from_utf8(
        sub_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(vtt_text.starts_with("WEBVTT"));
    assert!(vtt_text.contains("00:00:01.000 --> 00:00:03.500"));
    assert!(vtt_text.contains("Selamat datang di JellyRust!"));

    // 7. Report watch progress and verify /Items/Resume
    let prog_req = Request::builder()
        .method("POST")
        .uri("/Sessions/Playing/Progress")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, &bearer)
        .body(Body::from(
            serde_json::to_vec(&PlaybackProgressRequest {
                item_id: item.id.clone(),
                position_secs: 142.5,
                is_paused: false,
                played: Some(false),
            })
            .unwrap(),
        ))
        .unwrap();
    let prog_resp = app.clone().oneshot(prog_req).await.unwrap();
    assert_eq!(prog_resp.status(), StatusCode::OK);
    let prog: PlaybackProgressDto =
        serde_json::from_slice(&prog_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!((prog.position_secs - 142.5).abs() < 0.01);

    let resume_req = Request::builder()
        .method("GET")
        .uri("/Items/Resume")
        .header(header::AUTHORIZATION, &bearer)
        .body(Body::empty())
        .unwrap();
    let resume_resp = app.clone().oneshot(resume_req).await.unwrap();
    assert_eq!(resume_resp.status(), StatusCode::OK);
    let resume: ItemsResponse =
        serde_json::from_slice(&resume_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(resume.items.len(), 1);
    assert!((resume.items[0].playback_position_secs - 142.5).abs() < 0.01);
}

#[tokio::test]
async fn scans_tv_series_seasons_and_ordered_episodes() {
    let shows_dir = tempfile::tempdir().unwrap();
    let transcode_dir = tempfile::tempdir().unwrap();
    let artwork_dir = tempfile::tempdir().unwrap();

    // Create a multi-season TV show directory layout
    let s1 = shows_dir.path().join("Severance").join("Season 01");
    let s2 = shows_dir.path().join("Severance").join("Season 02");
    tokio::fs::create_dir_all(&s1).await.unwrap();
    tokio::fs::create_dir_all(&s2).await.unwrap();

    tokio::fs::write(shows_dir.path().join("Severance").join("poster.jpg"), b"\xFF\xD8\xFFPOSTER")
        .await
        .unwrap();
    tokio::fs::write(s1.join("S01E02 - Half Loop.mp4"), b"ep2")
        .await
        .unwrap();
    tokio::fs::write(s1.join("S01E01 - Good News About Hell.mp4"), b"ep1")
        .await
        .unwrap();
    tokio::fs::write(s2.join("S02E01 - Hello Ms Cobel.mp4"), b"s2e1")
        .await
        .unwrap();

    let config = ServerConfig {
        bind_addr: "127.0.0.1:0".into(),
        server_name: "Test TV Shows".into(),
        database_url: "sqlite::memory:".into(),
        jwt_secret: "test-secret".into(),
        transcode_dir: transcode_dir.path().to_path_buf(),
        artwork_dir: artwork_dir.path().to_path_buf(),
        fetch_public_artwork: false,
        tmdb_api_key: None,
        transcoding_enabled: false,
        worker_threads: 2,
        db_max_connections: 4,
        max_concurrent_streams: 6,
        stream_chunk_bytes: 32 * 1024,
        ffmpeg_bin: "ffmpeg".into(),
        ffprobe_bin: "ffprobe".into(),
        auto_scan_enabled: false,
        auto_scan_interval_secs: 300,
    };
    let (app, _) = build_app(config).await.unwrap();

    // Register admin
    let reg = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Users/Register")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&RegisterRequest {
                        username: "tvadmin".into(),
                        password: "secret".into(),
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let auth: AuthResponse =
        serde_json::from_slice(&reg.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let bearer = format!("Bearer {}", auth.access_token);

    // Add & scan TV library
    let lib_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Libraries")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::to_vec(&CreateLibraryRequest {
                        name: "TV Shows".into(),
                        path: shows_dir.path().to_string_lossy().to_string(),
                        kind: LibraryKind::Shows,
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let lib: LibraryDto =
        serde_json::from_slice(&lib_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();

    let scan_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/Libraries/{}/Scan", lib.id))
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let report: ScanReport =
        serde_json::from_slice(&scan_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(report.added_items, 3);
    assert_eq!(report.series_indexed, 1);

    // List TV Shows
    let shows_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/Shows")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(shows_resp.status(), StatusCode::OK);
    let shows: SeriesListResponse =
        serde_json::from_slice(&shows_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(shows.series.len(), 1);
    let series = &shows.series[0];
    assert_eq!(series.name, "Severance");
    assert_eq!(series.season_count, 2);
    assert_eq!(series.episode_count, 3);
    assert!(series.has_poster);

    // Fetch Show Detail with ordered Seasons & Episodes
    let detail_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/Shows/{}", series.id))
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(detail_resp.status(), StatusCode::OK);
    let detail: SeriesDetailDto =
        serde_json::from_slice(&detail_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(detail.seasons.len(), 2);
    assert_eq!(detail.seasons[0].season_number, 1);
    assert_eq!(detail.seasons[0].episodes.len(), 2);
    assert_eq!(detail.seasons[0].episodes[0].episode_number, Some(1));
    assert_eq!(detail.seasons[0].episodes[1].episode_number, Some(2));
    assert_eq!(detail.seasons[1].season_number, 2);
    assert_eq!(detail.seasons[1].episodes.len(), 1);

    // Verify Series Primary Poster endpoint
    let poster_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!(
                    "/Shows/{}/Images/Primary?api_key={}",
                    series.id, auth.access_token
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(poster_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn google_drive_config_and_library_uri_normalization() {
    let transcode_dir = tempfile::tempdir().unwrap();
    let artwork_dir = tempfile::tempdir().unwrap();

    let config = ServerConfig {
        bind_addr: "127.0.0.1:0".into(),
        server_name: "Test GDrive STB".into(),
        database_url: "sqlite::memory:".into(),
        jwt_secret: "test-secret".into(),
        transcode_dir: transcode_dir.path().to_path_buf(),
        artwork_dir: artwork_dir.path().to_path_buf(),
        fetch_public_artwork: false,
        tmdb_api_key: None,
        transcoding_enabled: false,
        worker_threads: 2,
        db_max_connections: 4,
        max_concurrent_streams: 6,
        stream_chunk_bytes: 32 * 1024,
        ffmpeg_bin: "ffmpeg".into(),
        ffprobe_bin: "ffprobe".into(),
        auto_scan_enabled: false,
        auto_scan_interval_secs: 300,
    };
    let (app, _) = build_app(config).await.unwrap();

    // Register admin
    let reg = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Users/Register")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&RegisterRequest {
                        username: "gdadmin".into(),
                        password: "secret".into(),
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let auth: AuthResponse =
        serde_json::from_slice(&reg.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let bearer = format!("Bearer {}", auth.access_token);

    // 1. Initially unconfigured
    let st_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/Integrations/GoogleDrive")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(st_resp.status(), StatusCode::OK);
    let st: jellyrust_core::GoogleDriveStatusDto =
        serde_json::from_slice(&st_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(!st.configured);

    // 2. Save OAuth2 credentials (offline verify=false)
    let cfg_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Integrations/GoogleDrive")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::json!({
                        "mode": "oauth2",
                        "client_id": "test-client-id.apps.googleusercontent.com",
                        "client_secret": "test-secret",
                        "refresh_token": "1//test-refresh-token",
                        "verify": false
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cfg_resp.status(), StatusCode::OK);
    let st2: jellyrust_core::GoogleDriveStatusDto =
        serde_json::from_slice(&cfg_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(st2.configured);
    assert_eq!(st2.auth_mode, "oauth2");

    // 3. Create library by pasting a standard Google Drive folder URL
    let lib_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Libraries")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::to_vec(&CreateLibraryRequest {
                        name: "GDrive Movies".into(),
                        path: "https://drive.google.com/drive/folders/1DriveTestFolderId?usp=sharing"
                            .into(),
                        kind: LibraryKind::Movies,
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(lib_resp.status(), StatusCode::OK);
    let lib: LibraryDto =
        serde_json::from_slice(&lib_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(lib.path, "gdrive://1DriveTestFolderId");

    // 4. Disconnect clears credentials
    let del_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/Integrations/GoogleDrive")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
    let st3: jellyrust_core::GoogleDriveStatusDto =
        serde_json::from_slice(&del_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(!st3.configured);
}

#[tokio::test]
async fn webui_player_and_admin_routes() {
    let transcode_dir = tempfile::tempdir().unwrap();
    let artwork_dir = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        bind_addr: "127.0.0.1:0".into(),
        server_name: "Test JellyRust STB".into(),
        database_url: "sqlite::memory:".into(),
        jwt_secret: "test-secret".into(),
        transcode_dir: transcode_dir.path().to_path_buf(),
        artwork_dir: artwork_dir.path().to_path_buf(),
        fetch_public_artwork: false,
        tmdb_api_key: None,
        transcoding_enabled: false,
        worker_threads: 2,
        db_max_connections: 4,
        max_concurrent_streams: 6,
        stream_chunk_bytes: 32 * 1024,
        ffmpeg_bin: "ffmpeg".into(),
        ffprobe_bin: "ffprobe".into(),
        auto_scan_enabled: false,
        auto_scan_interval_secs: 300,
    };
    let (app, _) = build_app(config).await.unwrap();

    // CLI/curl GET / still returns JSON status payload
    let json_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/")
                .header(header::ACCEPT, "*/*")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(json_resp.status(), StatusCode::OK);
    let json_val: serde_json::Value =
        serde_json::from_slice(&json_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(json_val["service"], "jellyrust-server");
    assert_eq!(json_val["web_ui"], "/web");

    // Browser GET /, /web, /player all return the embedded Jellyfin-style WebUI HTML
    for uri in ["/", "/web", "/player"] {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .header(header::ACCEPT, "text/html")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "expected 200 for {uri}");
        let html = String::from_utf8(
            resp.into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();
        assert!(html.contains("JellyRust — Media Player"));
        assert!(html.contains("player-dialog"));
        assert!(html.contains("player-codec-panel"));
        assert!(html.contains("Kelola Pengguna"));
    }

    // /admin serves the cinema-matched Admin Console
    let admin_resp = app
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/admin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(admin_resp.status(), StatusCode::OK);
    let admin_html = String::from_utf8(
        admin_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(admin_html.contains("JellyRust — Admin Console"));
    assert!(admin_html.contains("Kelola Pengguna"));
    assert!(admin_html.contains("/web"));
}

#[tokio::test]
async fn delete_library_and_relink_same_folder() {
    let media_dir = tempfile::tempdir().unwrap();
    let transcode_dir = tempfile::tempdir().unwrap();
    let artwork_dir = tempfile::tempdir().unwrap();

    let video_path = media_dir.path().join("Movie.One.2026.mp4");
    tokio::fs::write(&video_path, b"0123456789ABCDEF")
        .await
        .unwrap();

    let config = ServerConfig {
        bind_addr: "127.0.0.1:0".into(),
        server_name: "Test Delete Library".into(),
        database_url: "sqlite::memory:".into(),
        jwt_secret: "test-secret".into(),
        transcode_dir: transcode_dir.path().to_path_buf(),
        artwork_dir: artwork_dir.path().to_path_buf(),
        fetch_public_artwork: false,
        tmdb_api_key: None,
        transcoding_enabled: false,
        worker_threads: 2,
        db_max_connections: 4,
        max_concurrent_streams: 6,
        stream_chunk_bytes: 32 * 1024,
        ffmpeg_bin: "ffmpeg".into(),
        ffprobe_bin: "ffprobe".into(),
        auto_scan_enabled: false,
        auto_scan_interval_secs: 300,
    };
    let (app, _) = build_app(config).await.unwrap();

    // Register admin
    let reg_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Users/Register")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&RegisterRequest {
                        username: "admin".into(),
                        password: "password123".into(),
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let auth: AuthResponse =
        serde_json::from_slice(&reg_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let bearer = format!("Bearer {}", auth.access_token);

    // Create + scan library
    let lib_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Libraries")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::to_vec(&CreateLibraryRequest {
                        name: "Movies".into(),
                        path: media_dir.path().to_string_lossy().to_string(),
                        kind: LibraryKind::Movies,
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(lib_resp.status(), StatusCode::OK);
    let lib: LibraryDto =
        serde_json::from_slice(&lib_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();

    let scan_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/Libraries/{}/Scan", lib.id))
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(scan_resp.status(), StatusCode::OK);

    // Delete the library
    let del_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/Libraries/{}", lib.id))
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
    let del_json: serde_json::Value =
        serde_json::from_slice(&del_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(del_json["deleted"], true);
    assert_eq!(del_json["removed_items"], 1);

    // Verify original media file on disk is untouched
    assert!(video_path.exists());

    // Verify items list is now empty
    let items_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/Items")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let items: ItemsResponse =
        serde_json::from_slice(&items_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(items.items.len(), 0);

    // Re-linking the exact same folder succeeds cleanly
    let relink_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Libraries")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::to_vec(&CreateLibraryRequest {
                        name: "Movies Baru".into(),
                        path: media_dir.path().to_string_lossy().to_string(),
                        kind: LibraryKind::Movies,
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(relink_resp.status(), StatusCode::OK);

    // Deleting a non-existent library returns 404
    let missing_resp = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/Libraries/non-existent-id")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_resp.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn tmdb_config_identify_manual_edit_and_nfo_download() {
    let media_dir = tempfile::tempdir().unwrap();
    let transcode_dir = tempfile::tempdir().unwrap();
    let artwork_dir = tempfile::tempdir().unwrap();

    tokio::fs::write(media_dir.path().join("Agak.Laen.mp4"), b"0123456789ABCDEF")
        .await
        .unwrap();

    let config = ServerConfig {
        bind_addr: "127.0.0.1:0".into(),
        server_name: "Test Metadata Manager".into(),
        database_url: "sqlite::memory:".into(),
        jwt_secret: "test-secret".into(),
        transcode_dir: transcode_dir.path().to_path_buf(),
        artwork_dir: artwork_dir.path().to_path_buf(),
        fetch_public_artwork: false,
        tmdb_api_key: None,
        transcoding_enabled: false,
        worker_threads: 2,
        db_max_connections: 4,
        max_concurrent_streams: 6,
        stream_chunk_bytes: 32 * 1024,
        ffmpeg_bin: "ffmpeg".into(),
        ffprobe_bin: "ffprobe".into(),
        auto_scan_enabled: false,
        auto_scan_interval_secs: 300,
    };
    let (app, _) = build_app(config).await.unwrap();

    // Register admin
    let reg_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Users/Register")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&RegisterRequest {
                        username: "admin".into(),
                        password: "password123".into(),
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let auth: AuthResponse =
        serde_json::from_slice(&reg_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let bearer = format!("Bearer {}", auth.access_token);

    // 1. Configure TMDB key (without live network verification) and verify persistence
    let tmdb_post = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Integrations/Tmdb")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::json!({
                        "api_key": "tmdb_test_key_1234567890",
                        "language": "id-ID",
                        "verify": false
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(tmdb_post.status(), StatusCode::OK);
    let tmdb_st: serde_json::Value =
        serde_json::from_slice(&tmdb_post.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(tmdb_st["configured"], true);
    assert_eq!(tmdb_st["language"], "id-ID");

    // 2. Create & scan Movies library
    let lib_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Libraries")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::to_vec(&CreateLibraryRequest {
                        name: "Movies".into(),
                        path: media_dir.path().to_string_lossy().to_string(),
                        kind: LibraryKind::Movies,
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let lib: LibraryDto =
        serde_json::from_slice(&lib_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();

    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/Libraries/{}/Scan", lib.id))
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    let items_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/Items")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let items: ItemsResponse =
        serde_json::from_slice(&items_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    let item_id = &items.items[0].id;

    // 3. Identify metadata (using offline payload without remote TMDB fetch)
    let id_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/Items/{item_id}/Metadata/Identify"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::json!({
                        "provider": "manual",
                        "external_id": "1156593",
                        "title": "Agak Laen",
                        "year": "2024",
                        "overview": "Empat sekawan mengelola wahana rumah hantu di pasar malam.",
                        "rating": 7.6,
                        "genres": ["Comedy", "Horror"],
                        "save_nfo": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(id_resp.status(), StatusCode::OK);
    let updated: serde_json::Value =
        serde_json::from_slice(&id_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(updated["title"], "Agak Laen (2024)");
    assert_eq!(updated["nfo_cached_locally"], true);
    assert!(updated["nfo_xml"].as_str().unwrap().contains("<title>Agak Laen (2024)</title>"));

    // 4. Download generated .nfo file via GET /Items/:id/Metadata/Nfo
    let nfo_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/Items/{item_id}/Metadata/Nfo?token={}", auth.access_token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(nfo_resp.status(), StatusCode::OK);
    assert_eq!(
        nfo_resp.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/xml; charset=utf-8"
    );
    let nfo_body = String::from_utf8(
        nfo_resp
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(nfo_body.contains("<movie>"));
    assert!(nfo_body.contains("<title>Agak Laen (2024)</title>"));
    assert!(nfo_body.contains("Empat sekawan mengelola wahana rumah hantu"));

    // 5. Manual metadata edit via PUT /Items/:id/Metadata
    let put_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/Items/{item_id}/Metadata"))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::json!({
                        "title": "Agak Laen (2024) Director Cut",
                        "overview": "Sinopsis terbaru yang diedit manual.",
                        "save_nfo": true
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_resp.status(), StatusCode::OK);
    let put_json: serde_json::Value =
        serde_json::from_slice(&put_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(put_json["title"], "Agak Laen (2024) Director Cut");

    // 6. Clean disconnect TMDB config
    let del_tmdb = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/Integrations/Tmdb")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_tmdb.status(), StatusCode::OK);
    let st_after: serde_json::Value =
        serde_json::from_slice(&del_tmdb.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(st_after["configured"], false);
}

#[tokio::test]
async fn admin_manage_users_crud_and_guards() {
    let transcode_dir = tempfile::tempdir().unwrap();
    let artwork_dir = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        bind_addr: "127.0.0.1:0".into(),
        server_name: "Test Manage Users".into(),
        database_url: "sqlite::memory:".into(),
        jwt_secret: "test-secret".into(),
        transcode_dir: transcode_dir.path().to_path_buf(),
        artwork_dir: artwork_dir.path().to_path_buf(),
        fetch_public_artwork: false,
        tmdb_api_key: None,
        transcoding_enabled: false,
        worker_threads: 2,
        db_max_connections: 4,
        max_concurrent_streams: 6,
        stream_chunk_bytes: 32 * 1024,
        ffmpeg_bin: "ffmpeg".into(),
        ffprobe_bin: "ffprobe".into(),
        auto_scan_enabled: false,
        auto_scan_interval_secs: 300,
    };
    let (app, _) = build_app(config).await.unwrap();

    // 1. Register first user (admin)
    let reg = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Users/Register")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&RegisterRequest {
                        username: "boss".into(),
                        password: "password123".into(),
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let admin_auth: AuthResponse =
        serde_json::from_slice(&reg.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let admin_bearer = format!("Bearer {}", admin_auth.access_token);

    // 2. Admin cannot demote the sole admin or delete self
    let demote_self = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/Users/{}", admin_auth.user.id))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &admin_bearer)
                .body(Body::from(serde_json::json!({ "is_admin": false }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(demote_self.status(), StatusCode::BAD_REQUEST);

    let delete_self = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/Users/{}", admin_auth.user.id))
                .header(header::AUTHORIZATION, &admin_bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(delete_self.status(), StatusCode::BAD_REQUEST);

    // 3. Admin creates a standard user via POST /Users
    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Users")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &admin_bearer)
                .body(Body::from(
                    serde_json::json!({
                        "username": "keluarga1",
                        "password": "user1234",
                        "is_admin": false
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let created_user: jellyrust_core::UserDto =
        serde_json::from_slice(&create_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(created_user.username, "keluarga1");
    assert!(!created_user.is_admin);

    // 4. Standard user logs in and gets 403 Forbidden on GET /Users
    let login_user = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Users/AuthenticateByName")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "username": "keluarga1", "password": "user1234" })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_user.status(), StatusCode::OK);
    let user_auth: AuthResponse =
        serde_json::from_slice(&login_user.into_body().collect().await.unwrap().to_bytes())
            .unwrap();

    let forbidden = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/Users")
                .header(header::AUTHORIZATION, format!("Bearer {}", user_auth.access_token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    // 5. Admin lists users (2 users), promotes keluarga1 & resets password
    let list_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/Users")
                .header(header::AUTHORIZATION, &admin_bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let all_users: Vec<jellyrust_core::UserDto> =
        serde_json::from_slice(&list_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(all_users.len(), 2);

    let upd_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/Users/{}", created_user.id))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &admin_bearer)
                .body(Body::from(
                    serde_json::json!({ "is_admin": true, "password": "newpass99" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(upd_resp.status(), StatusCode::OK);
    let upd_user: jellyrust_core::UserDto =
        serde_json::from_slice(&upd_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(upd_user.is_admin);

    // 6. Verify reset password works for login
    let login_new = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Users/AuthenticateByName")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::json!({ "username": "keluarga1", "password": "newpass99" })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(login_new.status(), StatusCode::OK);

    // 7. Admin deletes keluarga1
    let del_resp = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/Users/{}", created_user.id))
                .header(header::AUTHORIZATION, &admin_bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn end_to_end_iptv_library_scan_channels_filter_and_status() {
    let m3u_dir = tempfile::tempdir().unwrap();
    let transcode_dir = tempfile::tempdir().unwrap();
    let artwork_dir = tempfile::tempdir().unwrap();

    let m3u_path = m3u_dir.path().join("playlist.m3u");
    let m3u_content = r#"#EXTM3U
#EXTINF:-1 tvg-id="AlImanTV.id" tvg-logo="https://example.com/aliman.png" group-title="Religious",Al-Iman TV (Indonesia) (720p)
https://tv.aliman.id/aliman/live.m3u8
#EXTINF:-1 tvg-id="RCTI.id" group-title="General",RCTI HD (1080p)
#EXTVLCOPT:http-referrer=https://rctiplus.com/
#EXTVLCOPT:http-user-agent=CustomUA/1.0
http://202.150.172.59/RCTIHD/index.m3u8
#EXTINF:-1 tvg-id="CNN.us" group-title="News",CNN International
https://example.com/cnn/index.m3u8
"#;
    tokio::fs::write(&m3u_path, m3u_content).await.unwrap();

    let config = ServerConfig {
        bind_addr: "127.0.0.1:0".into(),
        server_name: "Test IPTV STB".into(),
        database_url: "sqlite::memory:".into(),
        jwt_secret: "test-secret".into(),
        transcode_dir: transcode_dir.path().to_path_buf(),
        artwork_dir: artwork_dir.path().to_path_buf(),
        fetch_public_artwork: false,
        tmdb_api_key: None,
        transcoding_enabled: false,
        worker_threads: 2,
        db_max_connections: 4,
        max_concurrent_streams: 6,
        stream_chunk_bytes: 32 * 1024,
        ffmpeg_bin: "ffmpeg".into(),
        ffprobe_bin: "ffprobe".into(),
        auto_scan_enabled: false,
        auto_scan_interval_secs: 300,
    };
    let (app, _) = build_app(config).await.unwrap();

    // 1. Register admin
    let reg = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Users/Register")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&RegisterRequest {
                        username: "iptvadmin".into(),
                        password: "password123".into(),
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let auth: AuthResponse =
        serde_json::from_slice(&reg.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let bearer = format!("Bearer {}", auth.access_token);

    // 2. Create IPTV library pointing to local M3U
    let create_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Libraries")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::to_vec(&CreateLibraryRequest {
                        name: "Test Live TV".into(),
                        path: m3u_path.to_string_lossy().to_string(),
                        kind: LibraryKind::Iptv,
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(create_resp.status(), StatusCode::OK);
    let lib: LibraryDto =
        serde_json::from_slice(&create_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(lib.kind, LibraryKind::Iptv);

    // 3. Scan IPTV library
    let scan_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/Libraries/{}/Scan", lib.id))
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(scan_resp.status(), StatusCode::OK);
    let report: ScanReport =
        serde_json::from_slice(&scan_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(report.scanned_files, 3);

    // 4. Verify GET /Libraries reports item_count == 3 for our IPTV library
    let libs_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/Libraries")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(libs_resp.status(), StatusCode::OK);
    let libs: Vec<LibraryDto> =
        serde_json::from_slice(&libs_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    let our_lib = libs.iter().find(|l| l.id == lib.id).unwrap();
    assert_eq!(our_lib.item_count, 3);

    // 5. Verify GET /Iptv/Channels with library_id (exact query params used by macOS & Android)
    let ch_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/Iptv/Channels?limit=120&offset=0&library_id={}", lib.id))
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ch_resp.status(), StatusCode::OK);
    let raw_bytes = ch_resp.into_body().collect().await.unwrap().to_bytes();
    let payload: jellyrust_core::IptvChannelsResponse =
        serde_json::from_slice(&raw_bytes).unwrap();
    assert_eq!(payload.total_count, 3);
    assert_eq!(payload.channels.len(), 3);
    assert!(payload.categories.len() >= 3);
    assert!(payload.countries.iter().any(|c| c.name == "ID" && c.count == 2));

    // Verify Indonesia channels are sorted first
    assert_eq!(payload.channels[0].country.as_deref(), Some("ID"));
    assert_eq!(payload.channels[1].country.as_deref(), Some("ID"));

    // 6. Report RCTI offline & Al-Iman online, then verify hide_offline=true filters RCTI out
    let rcti = payload.channels.iter().find(|c| c.name.contains("RCTI")).unwrap();
    let aliman = payload.channels.iter().find(|c| c.name.contains("Al-Iman")).unwrap();

    let st_off = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/Iptv/Channels/{}/Status", rcti.id))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(r#"{"status":"offline"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(st_off.status(), StatusCode::OK);

    let st_on = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/Iptv/Channels/{}/Status", aliman.id))
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(r#"{"status":"online"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(st_on.status(), StatusCode::OK);

    let filtered_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!(
                    "/Iptv/Channels?limit=120&offset=0&library_id={}&hide_offline=true",
                    lib.id
                ))
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(filtered_resp.status(), StatusCode::OK);
    let filtered: jellyrust_core::IptvChannelsResponse =
        serde_json::from_slice(&filtered_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(filtered.total_count, 2);
    assert_eq!(filtered.channels.len(), 2);
    assert_eq!(filtered.channels[0].id, aliman.id);
    assert_eq!(filtered.channels[0].status.as_deref(), Some("online"));

    // 7. Verify online_only=true returns ONLY channels verified online (excludes offline AND unknown)
    let online_only_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!(
                    "/Iptv/Channels?limit=120&offset=0&library_id={}&online_only=true",
                    lib.id
                ))
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(online_only_resp.status(), StatusCode::OK);
    let online_only: jellyrust_core::IptvChannelsResponse =
        serde_json::from_slice(&online_only_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(online_only.total_count, 1);
    assert_eq!(online_only.channels.len(), 1);
    assert_eq!(online_only.channels[0].id, aliman.id);

    // 8. Verify GET /Iptv/Presets returns curated public FTA sources
    let presets_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/Iptv/Presets")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(presets_resp.status(), StatusCode::OK);
    let presets: Vec<serde_json::Value> =
        serde_json::from_slice(&presets_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert!(presets.len() >= 3);

    // 9. Verify GET/PUT /Iptv/HealthCheck/Config persists scheduled auto health-check settings
    let put_hc = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/Iptv/HealthCheck/Config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    r#"{"enabled":true,"country":"ID","interval_mins":180,"max_channels":150}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(put_hc.status(), StatusCode::OK);
    let hc_json: serde_json::Value =
        serde_json::from_slice(&put_hc.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(hc_json["country"], "ID");
    assert_eq!(hc_json["interval_mins"], 180);

    // 10. Verify POST /Iptv/Upload saves local M3U playlist and scans channels immediately
    let upload_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Iptv/Upload")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::json!({
                        "name": "Upload Lokal",
                        "filename": "lokal.m3u",
                        "content": "#EXTM3U\n#EXTINF:-1 tvg-id=\"TVRI.id\" group-title=\"News\",TVRI Nasional\nhttps://example.com/tvri/live.m3u8\n"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(upload_resp.status(), StatusCode::OK);
    let uploaded: serde_json::Value =
        serde_json::from_slice(&upload_resp.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(uploaded["library"]["name"], "Upload Lokal");
    assert_eq!(uploaded["scan"]["scanned_files"], 1);
}

#[tokio::test]
async fn native_encryption_vault_init_config_restore_and_offline_decrypt() {
    let transcode_dir = tempfile::tempdir().unwrap();
    let artwork_dir = tempfile::tempdir().unwrap();
    let work_dir = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        bind_addr: "127.0.0.1:0".into(),
        server_name: "Test Vault Server".into(),
        database_url: "sqlite::memory:".into(),
        jwt_secret: "test-secret".into(),
        transcode_dir: transcode_dir.path().to_path_buf(),
        artwork_dir: artwork_dir.path().to_path_buf(),
        fetch_public_artwork: false,
        tmdb_api_key: None,
        transcoding_enabled: false,
        worker_threads: 2,
        db_max_connections: 4,
        max_concurrent_streams: 6,
        stream_chunk_bytes: 32 * 1024,
        ffmpeg_bin: "ffmpeg".into(),
        ffprobe_bin: "ffprobe".into(),
        auto_scan_enabled: false,
        auto_scan_interval_secs: 300,
    };
    let (app, _state) = build_app(config).await.unwrap();

    // Register admin user
    let reg = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Users/Register")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    serde_json::to_vec(&RegisterRequest {
                        username: "vaultadmin".into(),
                        password: "secret".into(),
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::OK);
    let auth: AuthResponse =
        serde_json::from_slice(&reg.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let bearer = format!("Bearer {}", auth.access_token);

    // 1. Initially uninitialized
    let st0_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/Admin/Vault")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(st0_resp.status(), StatusCode::OK);
    let st0: serde_json::Value =
        serde_json::from_slice(&st0_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(st0["initialized"], false);

    // 2. Initialize Vault -> receives JRV1 Recovery Code & fingerprint
    let init_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Admin/Vault/Init")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(init_resp.status(), StatusCode::OK);
    let init_json: serde_json::Value =
        serde_json::from_slice(&init_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let recovery_code = init_json["recovery_code"].as_str().unwrap().to_string();
    let fingerprint = init_json["key_fingerprint"].as_str().unwrap().to_string();
    assert!(recovery_code.starts_with("JRV1-"));
    assert_eq!(init_json["status"]["initialized"], true);

    // 3. Export Recovery Code endpoint matches
    let rc_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/Admin/Vault/RecoveryCode")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rc_resp.status(), StatusCode::OK);
    let rc_json: serde_json::Value =
        serde_json::from_slice(&rc_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(rc_json["recovery_code"], recovery_code);
    assert_eq!(rc_json["key_fingerprint"], fingerprint);

    // 4. Update Auto-Encrypt config
    let cfg_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/Admin/Vault/Config")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::json!({
                        "enabled": true,
                        "auto_encrypt_library_ids": ["lib-movies-1"],
                        "encrypt_filenames": true,
                        "encrypt_sidecars": true,
                        "original_file_action": "delete"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cfg_resp.status(), StatusCode::OK);
    let cfg_json: serde_json::Value =
        serde_json::from_slice(&cfg_resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(cfg_json["original_file_action"], "delete");
    assert_eq!(cfg_json["auto_encrypt_library_ids"][0], "lib-movies-1");

    // 5. Reject typoed Recovery Code, accept valid Recovery Code
    let bad_restore = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Admin/Vault/Restore")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::json!({ "recovery_code": "JRV1-AAAA-BBBB-CCCC" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_restore.status(), StatusCode::BAD_REQUEST);

    let ok_restore = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/Admin/Vault/Restore")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, &bearer)
                .body(Body::from(
                    serde_json::json!({ "recovery_code": recovery_code }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_restore.status(), StatusCode::OK);
    let restored_json: serde_json::Value =
        serde_json::from_slice(&ok_restore.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(restored_json["key_fingerprint"], fingerprint);

    // 6. Offline emergency CLI decryptor restores both original filename AND exact bytes
    let keys = jellyrust_server::vault::crypto::VaultKeys::from_recovery_code(&recovery_code)
        .expect("valid recovery code");
    let orig_name = "Agak Laen (2024) 1080p HEVC.mkv";
    let enc_name = keys.encrypt_name(orig_name).unwrap();
    let sample_video: Vec<u8> = (0..131_072u32).map(|i| ((i * 31) % 256) as u8).collect();
    let enc_bytes = keys.encrypt_buffer(&sample_video);

    let enc_path = work_dir.path().join(&enc_name);
    std::fs::write(&enc_path, &enc_bytes).unwrap();

    let out_dir = work_dir.path().join("restored");
    std::fs::create_dir_all(&out_dir).unwrap();
    let decrypted_path = jellyrust_server::vault::decrypt_local_file_with_recovery_code(
        &recovery_code,
        &enc_path,
        Some(&out_dir),
    )
    .expect("offline decrypt must succeed");

    assert_eq!(
        decrypted_path.file_name().and_then(|s| s.to_str()),
        Some(orig_name)
    );
    let restored_bytes = std::fs::read(&decrypted_path).unwrap();
    assert_eq!(restored_bytes, sample_video);
}






