#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod player;
mod subtitle;
mod video_decoder;

use std::{collections::HashMap, rc::Rc};

use jellyrust_client::JellyRustClient;
use jellyrust_core::{
    LibraryDto, MediaItemDto, MediaKind, PlaybackProgressRequest, SeriesDetailDto, SeriesDto,
};
use player::{format_secs, NativePlayerState};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use subtitle::{active_cue_text, parse_webvtt, SubtitleCue};
use tokio::sync::mpsc;
use video_decoder::{decode_poster_image, spawn_video_frame_pipeline, VideoPipelineHandle};

slint::include_modules!();

enum WorkerCmd {
    Login {
        url: String,
        username: String,
        password: String,
        register: bool,
    },
    Logout,
    LoadCatalog {
        library_id: Option<String>,
        search: Option<String>,
    },
    LoadShows,
    OpenSeries {
        series_id: String,
    },
    SelectSeason {
        season_number: i32,
    },
    RefreshSeriesPoster {
        series_id: String,
    },
    RefreshItemThumb {
        item_id: String,
    },
    ScanLibrary {
        library_id: String,
    },
    PlayItem {
        item_id: String,
    },
    TogglePlay,
    ToggleStreamMode,
    CycleSubtitle,
    SeekRatio(f32),
    StopPlayback,
}

fn to_library_views(libs: &[LibraryDto]) -> Vec<LibraryView> {
    libs.iter()
        .map(|l| LibraryView {
            id: SharedString::from(l.id.as_str()),
            name: SharedString::from(l.name.as_str()),
            item_count: l.item_count as i32,
        })
        .collect()
}

struct MediaViewPayload {
    id: String,
    title: String,
    meta: String,
    kind: String,
    progress_ratio: f32,
    has_resume: bool,
    poster_bytes: Option<Vec<u8>>,
}

struct SeriesViewPayload {
    id: String,
    name: String,
    meta: String,
    overview: String,
    poster_bytes: Option<Vec<u8>>,
}

async fn prepare_media_payloads(
    client: &JellyRustClient,
    items: &[MediaItemDto],
    poster_cache: &mut HashMap<String, Vec<u8>>,
) -> Vec<MediaViewPayload> {
    let mut out = Vec::with_capacity(items.len());
    for m in items {
        let res = match (m.width, m.height) {
            (Some(w), Some(h)) => format!("{w}x{h}"),
            _ => m.container.to_uppercase(),
        };
        let dur = m.duration_secs.map(format_secs).unwrap_or_else(|| "—".into());
        let ep_tag = match (m.season_number, m.episode_number) {
            (Some(s), Some(e)) => format!("S{s:02}E{e:02} · "),
            _ => String::new(),
        };
        let sub_info = if m.subtitles.is_empty() {
            String::new()
        } else {
            format!(" · {} sub", m.subtitles.len())
        };
        let ratio = match m.duration_secs {
            Some(d) if d > 0.0 => (m.playback_position_secs / d).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        };

        let poster_bytes = if let Some(url) = &m.poster_url {
            if let Some(cached) = poster_cache.get(url) {
                Some(cached.clone())
            } else if let Ok(bytes) = client.fetch_bytes(url).await {
                poster_cache.insert(url.clone(), bytes.clone());
                Some(bytes)
            } else {
                None
            }
        } else {
            None
        };

        out.push(MediaViewPayload {
            id: m.id.clone(),
            title: m.title.clone(),
            meta: format!("{ep_tag}{dur} · {res}{sub_info}"),
            kind: format!("{} · {}", m.kind.as_str().to_uppercase(), res),
            progress_ratio: ratio,
            has_resume: m.playback_position_secs > 5.0 && !m.played,
            poster_bytes,
        });
    }
    out
}

fn push_media_payloads_to_ui(weak: &slint::Weak<AppWindow>, payloads: Vec<MediaViewPayload>) {
    let _ = weak.upgrade_in_event_loop(move |win| {
        let views: Vec<MediaItemView> = payloads
            .into_iter()
            .map(|p| {
                let decoded = p.poster_bytes.as_deref().and_then(decode_poster_image);
                let has_poster = decoded.is_some();
                MediaItemView {
                    id: p.id.into(),
                    title: p.title.into(),
                    meta: p.meta.into(),
                    kind: p.kind.into(),
                    progress_ratio: p.progress_ratio,
                    has_resume: p.has_resume,
                    has_poster,
                    poster: decoded.unwrap_or_default(),
                }
            })
            .collect();
        win.set_items(ModelRc::from(Rc::new(VecModel::from(views))));
    });
}

async fn prepare_series_payloads(
    client: &JellyRustClient,
    shows: &[SeriesDto],
    poster_cache: &mut HashMap<String, Vec<u8>>,
) -> Vec<SeriesViewPayload> {
    let mut out = Vec::with_capacity(shows.len());
    for s in shows {
        let poster_bytes = if let Some(url) = &s.poster_url {
            if let Some(cached) = poster_cache.get(url) {
                Some(cached.clone())
            } else if let Ok(bytes) = client.fetch_bytes(url).await {
                poster_cache.insert(url.clone(), bytes.clone());
                Some(bytes)
            } else {
                None
            }
        } else {
            None
        };

        out.push(SeriesViewPayload {
            id: s.id.clone(),
            name: s.name.clone(),
            meta: format!("{} Season · {} Episode", s.season_count, s.episode_count),
            overview: s.overview.clone().unwrap_or_default(),
            poster_bytes,
        });
    }
    out
}

fn push_series_payloads_to_ui(weak: &slint::Weak<AppWindow>, payloads: Vec<SeriesViewPayload>) {
    let _ = weak.upgrade_in_event_loop(move |win| {
        let views: Vec<SeriesView> = payloads
            .into_iter()
            .map(|p| {
                let decoded = p.poster_bytes.as_deref().and_then(decode_poster_image);
                let has_poster = decoded.is_some();
                SeriesView {
                    id: p.id.into(),
                    name: p.name.into(),
                    meta: p.meta.into(),
                    overview: p.overview.into(),
                    has_poster,
                    poster: decoded.unwrap_or_default(),
                }
            })
            .collect();
        win.set_shows(ModelRc::from(Rc::new(VecModel::from(views))));
    });
}

fn push_player_ui(
    weak: &slint::Weak<AppWindow>,
    state: Option<&NativePlayerState>,
    subtitle_cues: &[SubtitleCue],
) {
    let snapshot = state.map(|s| {
        let cue = active_cue_text(subtitle_cues, s.position_secs);
        (
            s.playback.item.title.clone(),
            s.mode_label().to_string(),
            s.subtitle_label(),
            s.formatted_time(),
            s.is_playing,
            s.progress_ratio(),
            cue,
        )
    });
    let _ = weak.upgrade_in_event_loop(move |win| {
        if let Some((title, mode, sub, time, playing, ratio, cue)) = snapshot {
            win.set_player_active(true);
            win.set_player_title(title.into());
            win.set_player_mode_label(mode.into());
            win.set_player_subtitle_label(sub.into());
            win.set_player_time_label(time.into());
            win.set_player_is_playing(playing);
            win.set_player_progress(ratio);
            win.set_active_subtitle_text(cue.into());
        } else {
            win.set_player_active(false);
            win.set_stage_open(false);
            win.set_player_is_playing(false);
            win.set_active_subtitle_text("".into());
            win.set_video_frame(Image::default());
        }
    });
}

async fn load_active_subtitle_cues(
    client: &JellyRustClient,
    state: &NativePlayerState,
) -> Vec<SubtitleCue> {
    let Some(idx) = state.subtitle_index else {
        return Vec::new();
    };
    let Some(sub) = state.playback.subtitle_urls.get(idx) else {
        return Vec::new();
    };
    match client.fetch_text(&sub.url).await {
        Ok(vtt) => parse_webvtt(&vtt),
        Err(_) => Vec::new(),
    }
}

fn main() -> Result<(), slint::PlatformError> {
    tracing_subscriber::fmt::init();

    let app = AppWindow::new()?;
    let (tx, mut rx) = mpsc::unbounded_channel::<WorkerCmd>();
    let weak = app.as_weak();

    // Dedicated background tokio runtime powering API calls, thumbnail decoding, native video frames, & resume sync.
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().expect("Failed to start Tokio runtime");
        rt.block_on(async move {
            let mut client: Option<JellyRustClient> = None;
            let mut active_player: Option<NativePlayerState> = None;
            let mut active_pipeline: Option<VideoPipelineHandle> = None;
            let mut active_cues: Vec<SubtitleCue> = Vec::new();
            let mut active_series: Option<SeriesDetailDto> = None;
            let mut poster_cache: HashMap<String, Vec<u8>> = HashMap::new();
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
            let mut ticks_since_sync: u32 = 0;

            loop {
                tokio::select! {
                    Some(cmd) = rx.recv() => {
                        match cmd {
                            WorkerCmd::Login { url, username, password, register } => {
                                let mut c = JellyRustClient::new(url);
                                let result = if register {
                                    c.register(username, password).await
                                } else {
                                    c.authenticate(username, password).await
                                };
                                match result {
                                    Ok(auth) => {
                                        let libs = c.list_libraries().await.unwrap_or_default();
                                        let items = c.list_items(None, None).await.map(|r| r.items).unwrap_or_default();
                                        let media_payloads = prepare_media_payloads(&c, &items, &mut poster_cache).await;
                                        client = Some(c);
                                        let lib_views = to_library_views(&libs);
                                        let uname = auth.user.username;
                                        let _ = weak.upgrade_in_event_loop(move |win| {
                                            win.set_logged_in(true);
                                            win.set_view_mode("catalog".into());
                                            win.set_current_user(uname.into());
                                            win.set_status_message("".into());
                                            win.set_libraries(ModelRc::from(Rc::new(VecModel::from(lib_views))));
                                        });
                                        push_media_payloads_to_ui(&weak, media_payloads);
                                    }
                                    Err(err) => {
                                        let msg = err.to_string();
                                        let _ = weak.upgrade_in_event_loop(move |win| {
                                            win.set_status_message(msg.into());
                                        });
                                    }
                                }
                            }
                            WorkerCmd::Logout => {
                                active_pipeline = None;
                                active_player = None;
                                active_cues.clear();
                                active_series = None;
                                client = None;
                                push_player_ui(&weak, None, &[]);
                                let _ = weak.upgrade_in_event_loop(|win| {
                                    win.set_logged_in(false);
                                    win.set_status_message("".into());
                                });
                            }
                            WorkerCmd::LoadCatalog { library_id, search } => {
                                if let Some(c) = &client {
                                    if let Ok(resp) = c.list_items(library_id.as_deref(), search.as_deref()).await {
                                        let payloads = prepare_media_payloads(c, &resp.items, &mut poster_cache).await;
                                        push_media_payloads_to_ui(&weak, payloads);
                                    }
                                }
                            }
                            WorkerCmd::LoadShows => {
                                if let Some(c) = &client {
                                    match c.list_shows(None, None).await {
                                        Ok(resp) => {
                                            let payloads = prepare_series_payloads(c, &resp.series, &mut poster_cache).await;
                                            let _ = weak.upgrade_in_event_loop(|win| {
                                                win.set_view_mode("shows".into());
                                            });
                                            push_series_payloads_to_ui(&weak, payloads);
                                        }
                                        Err(e) => {
                                            let msg = e.to_string();
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_status_message(msg.into());
                                            });
                                        }
                                    }
                                }
                            }
                            WorkerCmd::OpenSeries { series_id } => {
                                if let Some(c) = &client {
                                    match c.get_show_detail(&series_id).await {
                                        Ok(detail) => {
                                            let season_tabs: Vec<SeasonTabView> = detail
                                                .seasons
                                                .iter()
                                                .map(|s| SeasonTabView {
                                                    season_number: s.season_number,
                                                    name: SharedString::from(s.name.as_str()),
                                                    episode_count: s.episode_count as i32,
                                                })
                                                .collect();
                                            let first_season_num = detail.seasons.first().map(|s| s.season_number).unwrap_or(1);
                                            let first_eps = detail.seasons.first().map(|s| s.episodes.clone()).unwrap_or_default();
                                            let ep_payloads = prepare_media_payloads(c, &first_eps, &mut poster_cache).await;
                                            let s_id = detail.series.id.clone();
                                            let s_name = detail.series.name.clone();
                                            let s_overview = detail.series.overview.clone().unwrap_or_default();
                                            active_series = Some(detail);

                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_view_mode("series-detail".into());
                                                win.set_active_series_id(s_id.into());
                                                win.set_active_series_name(s_name.into());
                                                win.set_active_series_overview(s_overview.into());
                                                win.set_active_season_number(first_season_num);
                                                win.set_seasons(ModelRc::from(Rc::new(VecModel::from(season_tabs))));
                                            });
                                            push_media_payloads_to_ui(&weak, ep_payloads);
                                        }
                                        Err(e) => {
                                            let msg = e.to_string();
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_status_message(msg.into());
                                            });
                                        }
                                    }
                                }
                            }
                            WorkerCmd::SelectSeason { season_number } => {
                                if let (Some(c), Some(detail)) = (&client, &active_series) {
                                    if let Some(season) = detail.seasons.iter().find(|s| s.season_number == season_number) {
                                        let payloads = prepare_media_payloads(c, &season.episodes, &mut poster_cache).await;
                                        let _ = weak.upgrade_in_event_loop(move |win| {
                                            win.set_active_season_number(season_number);
                                        });
                                        push_media_payloads_to_ui(&weak, payloads);
                                    }
                                }
                            }
                            WorkerCmd::RefreshSeriesPoster { series_id } => {
                                if let Some(c) = &client {
                                    match c.refresh_show_artwork(&series_id).await {
                                        Ok(res) => {
                                            poster_cache.remove(&format!("/Shows/{series_id}/Images/Primary"));
                                            let msg = format!("Poster di-extract dari public source: {}", res.source);
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_status_message(msg.into());
                                            });
                                            if let Ok(shows) = c.list_shows(None, None).await {
                                                let payloads = prepare_series_payloads(c, &shows.series, &mut poster_cache).await;
                                                push_series_payloads_to_ui(&weak, payloads);
                                            }
                                        }
                                        Err(e) => {
                                            let msg = e.to_string();
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_status_message(msg.into());
                                            });
                                        }
                                    }
                                }
                            }
                            WorkerCmd::RefreshItemThumb { item_id } => {
                                if let Some(c) = &client {
                                    match c.refresh_item_artwork(&item_id).await {
                                        Ok(res) => {
                                            poster_cache.remove(&format!("/Items/{item_id}/Images/Primary"));
                                            let msg = format!("Thumbnail diekstrak dari: {}", res.source);
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_status_message(msg.into());
                                            });
                                            if let Ok(resp) = c.list_items(None, None).await {
                                                let payloads = prepare_media_payloads(c, &resp.items, &mut poster_cache).await;
                                                push_media_payloads_to_ui(&weak, payloads);
                                            }
                                        }
                                        Err(e) => {
                                            let msg = e.to_string();
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_status_message(msg.into());
                                            });
                                        }
                                    }
                                }
                            }
                            WorkerCmd::ScanLibrary { library_id } => {
                                if let Some(c) = &client {
                                    match c.scan_library(&library_id).await {
                                        Ok(rep) => {
                                            let msg = format!(
                                                "Scan selesai: {} file, {} baru, {} series, {} thumbnail",
                                                rep.scanned_files, rep.added_items, rep.series_indexed, rep.artwork_fetched
                                            );
                                            let libs = c.list_libraries().await.unwrap_or_default();
                                            let items = c.list_items(Some(&library_id), None).await.map(|r| r.items).unwrap_or_default();
                                            let lib_views = to_library_views(&libs);
                                            let item_payloads = prepare_media_payloads(c, &items, &mut poster_cache).await;
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_status_message(msg.into());
                                                win.set_libraries(ModelRc::from(Rc::new(VecModel::from(lib_views))));
                                            });
                                            push_media_payloads_to_ui(&weak, item_payloads);
                                        }
                                        Err(e) => {
                                            let msg = e.to_string();
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_status_message(msg.into());
                                            });
                                        }
                                    }
                                }
                            }
                            WorkerCmd::PlayItem { item_id } => {
                                if let Some(c) = &client {
                                    match c.get_playback_info(&item_id).await {
                                        Ok(info) => {
                                            let st = NativePlayerState::start(info);
                                            let is_audio = st.playback.item.kind == MediaKind::Audio;
                                            active_cues = load_active_subtitle_cues(c, &st).await;
                                            active_pipeline = Some(spawn_video_frame_pipeline(
                                                weak.clone(),
                                                st.active_stream_url().to_string(),
                                                st.position_secs,
                                                is_audio,
                                            ));
                                            active_player = Some(st);
                                            let _ = weak.upgrade_in_event_loop(|win| {
                                                win.set_stage_open(true);
                                            });
                                            push_player_ui(&weak, active_player.as_ref(), &active_cues);
                                        }
                                        Err(e) => {
                                            let msg = e.to_string();
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_status_message(msg.into());
                                            });
                                        }
                                    }
                                }
                            }
                            WorkerCmd::TogglePlay => {
                                if let Some(st) = &mut active_player {
                                    st.is_playing = !st.is_playing;
                                    if let Some(pipe) = &active_pipeline {
                                        pipe.set_paused(!st.is_playing);
                                    }
                                    push_player_ui(&weak, Some(st), &active_cues);
                                }
                            }
                            WorkerCmd::ToggleStreamMode => {
                                if let Some(st) = &mut active_player {
                                    st.toggle_mode();
                                    let is_audio = st.playback.item.kind == MediaKind::Audio;
                                    active_pipeline = Some(spawn_video_frame_pipeline(
                                        weak.clone(),
                                        st.active_stream_url().to_string(),
                                        st.position_secs,
                                        is_audio,
                                    ));
                                    push_player_ui(&weak, Some(st), &active_cues);
                                }
                            }
                            WorkerCmd::CycleSubtitle => {
                                if let (Some(c), Some(st)) = (&client, &mut active_player) {
                                    st.cycle_subtitle();
                                    active_cues = load_active_subtitle_cues(c, st).await;
                                    push_player_ui(&weak, Some(st), &active_cues);
                                }
                            }
                            WorkerCmd::SeekRatio(ratio) => {
                                if let Some(st) = &mut active_player {
                                    let dur = st.duration_secs();
                                    if dur > 0.0 {
                                        st.position_secs = dur * f64::from(ratio.clamp(0.0, 1.0));
                                        let is_audio = st.playback.item.kind == MediaKind::Audio;
                                        active_pipeline = Some(spawn_video_frame_pipeline(
                                            weak.clone(),
                                            st.active_stream_url().to_string(),
                                            st.position_secs,
                                            is_audio,
                                        ));
                                    }
                                    push_player_ui(&weak, Some(st), &active_cues);
                                }
                            }
                            WorkerCmd::StopPlayback => {
                                active_pipeline = None;
                                active_cues.clear();
                                if let (Some(c), Some(st)) = (&client, active_player.take()) {
                                    let _ = c.report_progress(&PlaybackProgressRequest {
                                        item_id: st.playback.item.id,
                                        position_secs: st.position_secs,
                                        is_paused: true,
                                        played: None,
                                    }).await;
                                }
                                push_player_ui(&weak, None, &[]);
                            }
                        }
                    }
                    _ = tick.tick() => {
                        if let Some(st) = &mut active_player {
                            if st.is_playing {
                                st.position_secs += 1.0;
                                ticks_since_sync += 1;
                                push_player_ui(&weak, Some(st), &active_cues);
                                if ticks_since_sync >= 5 {
                                    ticks_since_sync = 0;
                                    if let Some(c) = &client {
                                        let _ = c.report_progress(&PlaybackProgressRequest {
                                            item_id: st.playback.item.id.clone(),
                                            position_secs: st.position_secs,
                                            is_paused: false,
                                            played: None,
                                        }).await;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
    });

    {
        let tx = tx.clone();
        app.on_request_login(move |url, user, pass| {
            let _ = tx.send(WorkerCmd::Login {
                url: url.into(),
                username: user.into(),
                password: pass.into(),
                register: false,
            });
        });
    }
    {
        let tx = tx.clone();
        app.on_request_register(move |url, user, pass| {
            let _ = tx.send(WorkerCmd::Login {
                url: url.into(),
                username: user.into(),
                password: pass.into(),
                register: true,
            });
        });
    }
    {
        let tx = tx.clone();
        app.on_request_logout(move || {
            let _ = tx.send(WorkerCmd::Logout);
        });
    }
    {
        let tx = tx.clone();
        let weak_sel = app.as_weak();
        app.on_select_library(move |id, title| {
            if let Some(win) = weak_sel.upgrade() {
                win.set_view_mode("catalog".into());
                win.set_active_library_id(id.clone());
                win.set_active_library_title(title);
            }
            let lib_opt = if id.is_empty() { None } else { Some(id.into()) };
            let _ = tx.send(WorkerCmd::LoadCatalog {
                library_id: lib_opt,
                search: None,
            });
        });
    }
    {
        let tx = tx.clone();
        app.on_select_shows_view(move || {
            let _ = tx.send(WorkerCmd::LoadShows);
        });
    }
    {
        let tx = tx.clone();
        app.on_open_series(move |series_id| {
            let _ = tx.send(WorkerCmd::OpenSeries {
                series_id: series_id.into(),
            });
        });
    }
    {
        let tx = tx.clone();
        app.on_select_season(move |season_number| {
            let _ = tx.send(WorkerCmd::SelectSeason { season_number });
        });
    }
    {
        let tx = tx.clone();
        app.on_refresh_series_poster(move |series_id| {
            let _ = tx.send(WorkerCmd::RefreshSeriesPoster {
                series_id: series_id.into(),
            });
        });
    }
    {
        let tx = tx.clone();
        app.on_refresh_item_thumb(move |item_id| {
            let _ = tx.send(WorkerCmd::RefreshItemThumb {
                item_id: item_id.into(),
            });
        });
    }
    {
        let tx = tx.clone();
        let weak_scan = app.as_weak();
        app.on_request_scan_active(move || {
            if let Some(win) = weak_scan.upgrade() {
                let id: String = win.get_active_library_id().into();
                if !id.is_empty() {
                    let _ = tx.send(WorkerCmd::ScanLibrary { library_id: id });
                }
            }
        });
    }
    {
        let tx = tx.clone();
        let weak_search = app.as_weak();
        app.on_search_changed(move |q| {
            let lib_opt = weak_search.upgrade().and_then(|win| {
                let id: String = win.get_active_library_id().into();
                if id.is_empty() { None } else { Some(id) }
            });
            let _ = tx.send(WorkerCmd::LoadCatalog {
                library_id: lib_opt,
                search: Some(q.into()),
            });
        });
    }
    {
        let tx = tx.clone();
        app.on_play_item(move |id| {
            let _ = tx.send(WorkerCmd::PlayItem { item_id: id.into() });
        });
    }
    {
        let tx = tx.clone();
        app.on_toggle_play(move || {
            let _ = tx.send(WorkerCmd::TogglePlay);
        });
    }
    {
        let tx = tx.clone();
        app.on_toggle_stream_mode(move || {
            let _ = tx.send(WorkerCmd::ToggleStreamMode);
        });
    }
    {
        let tx = tx.clone();
        app.on_cycle_subtitle(move || {
            let _ = tx.send(WorkerCmd::CycleSubtitle);
        });
    }
    {
        let tx = tx.clone();
        app.on_seek_changed(move |ratio| {
            let _ = tx.send(WorkerCmd::SeekRatio(ratio));
        });
    }
    {
        let tx = tx.clone();
        app.on_stop_playback(move || {
            let _ = tx.send(WorkerCmd::StopPlayback);
        });
    }

    app.run()
}
