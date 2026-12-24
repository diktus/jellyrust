#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod player;
mod subtitle;
mod video_decoder;

use std::{collections::HashMap, rc::Rc};

use jellyrust_client::JellyRustClient;
use jellyrust_core::{
    LibraryDto, MediaItemDto, MediaKind, PlaybackProgressRequest, SeriesDetailDto, SeriesDto,
};
use player::{
    format_bitrate, format_bytes, format_codec, format_resolution, format_resolution_detail,
    format_secs, NativePlayerState,
};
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
    LoadHome,
    LoadCatalog {
        library_id: Option<String>,
        search: Option<String>,
        unwatched_only: bool,
    },
    LoadShows,
    OpenItemDetail {
        item_id: String,
    },
    OpenSeries {
        series_id: String,
    },
    SelectSeason {
        season_number: i32,
    },
    ToggleItemWatched {
        item_id: String,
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
        resume: bool,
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
            kind: SharedString::from(l.kind.as_str()),
            item_count: l.item_count as i32,
        })
        .collect()
}

struct MediaViewPayload {
    id: String,
    title: String,
    meta: String,
    kind: String,
    overview: String,
    res_badge: String,
    video_codec: String,
    audio_codec: String,
    container: String,
    bitrate: String,
    size_label: String,
    duration_label: String,
    subtitles_label: String,
    progress_ratio: f32,
    has_resume: bool,
    played: bool,
    poster_bytes: Option<Vec<u8>>,
    series_id: String,
    series_name: String,
}

impl MediaViewPayload {
    fn into_slint(self) -> MediaItemView {
        let decoded = self.poster_bytes.as_deref().and_then(decode_poster_image);
        let has_poster = decoded.is_some();
        MediaItemView {
            id: self.id.into(),
            title: self.title.into(),
            meta: self.meta.into(),
            kind: self.kind.into(),
            overview: self.overview.into(),
            res_badge: self.res_badge.into(),
            video_codec: self.video_codec.into(),
            audio_codec: self.audio_codec.into(),
            container: self.container.into(),
            bitrate: self.bitrate.into(),
            size_label: self.size_label.into(),
            duration_label: self.duration_label.into(),
            subtitles_label: self.subtitles_label.into(),
            progress_ratio: self.progress_ratio,
            has_resume: self.has_resume,
            played: self.played,
            has_poster,
            poster: decoded.unwrap_or_default(),
            series_id: self.series_id.into(),
            series_name: self.series_name.into(),
        }
    }
}

struct SeriesViewPayload {
    id: String,
    name: String,
    meta: String,
    overview: String,
    poster_bytes: Option<Vec<u8>>,
}

async fn prepare_single_payload(
    client: &JellyRustClient,
    m: &MediaItemDto,
    poster_cache: &mut HashMap<String, Vec<u8>>,
) -> MediaViewPayload {
    let res_badge = format_resolution(m.width, m.height);
    let dur = m.duration_secs.map(format_secs).unwrap_or_default();
    let vcodec = format_codec(m.video_codec.as_deref());
    let acodec = format_codec(m.audio_codec.as_deref());
    let container = m.container.to_uppercase();
    let ep_tag = match (m.season_number, m.episode_number) {
        (Some(s), Some(e)) => format!("S{s:02}E{e:02}"),
        _ => String::new(),
    };
    let meta_parts: Vec<String> = [
        ep_tag,
        res_badge.clone(),
        vcodec.clone(),
        dur.clone(),
        container.clone(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect();

    let subs_label = if m.subtitles.is_empty() {
        "Tidak ada".into()
    } else {
        format!(
            "{} track ({})",
            m.subtitles.len(),
            m.subtitles
                .iter()
                .map(|s| {
                    if s.title.is_empty() {
                        s.language.to_uppercase()
                    } else {
                        s.title.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        )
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

    let display_title = match (&m.series_name, m.season_number, m.episode_number) {
        (Some(sname), Some(s), Some(e)) => match &m.episode_title {
            Some(et) if !et.is_empty() => format!("{sname} S{s:02}E{e:02} — {et}"),
            _ => format!("{sname} S{s:02}E{e:02}"),
        },
        _ => m.title.clone(),
    };

    MediaViewPayload {
        id: m.id.clone(),
        title: display_title,
        meta: if meta_parts.is_empty() {
            "Direct Play".into()
        } else {
            meta_parts.join(" · ")
        },
        kind: if m.series_id.is_some() {
            "EPISODE".into()
        } else {
            m.kind.as_str().to_uppercase()
        },
        overview: m.overview.clone().unwrap_or_default(),
        res_badge,
        video_codec: vcodec,
        audio_codec: acodec,
        container,
        bitrate: format_bitrate(m.bitrate),
        size_label: format_bytes(m.size_bytes),
        duration_label: dur,
        subtitles_label: subs_label,
        progress_ratio: ratio,
        has_resume: m.playback_position_secs > 5.0 && !m.played,
        played: m.played,
        poster_bytes,
        series_id: m.series_id.clone().unwrap_or_default(),
        series_name: m.series_name.clone().unwrap_or_default(),
    }
}

async fn prepare_media_payloads(
    client: &JellyRustClient,
    items: &[MediaItemDto],
    poster_cache: &mut HashMap<String, Vec<u8>>,
) -> Vec<MediaViewPayload> {
    let mut out = Vec::with_capacity(items.len());
    for m in items {
        out.push(prepare_single_payload(client, m, poster_cache).await);
    }
    out
}

fn push_media_payloads_to_ui(weak: &slint::Weak<AppWindow>, payloads: Vec<MediaViewPayload>) {
    let _ = weak.upgrade_in_event_loop(move |win| {
        let views: Vec<MediaItemView> = payloads.into_iter().map(MediaViewPayload::into_slint).collect();
        win.set_items(ModelRc::from(Rc::new(VecModel::from(views))));
    });
}

fn push_resume_payloads_to_ui(weak: &slint::Weak<AppWindow>, payloads: Vec<MediaViewPayload>) {
    let _ = weak.upgrade_in_event_loop(move |win| {
        let views: Vec<MediaItemView> = payloads.into_iter().map(MediaViewPayload::into_slint).collect();
        win.set_resume_items(ModelRc::from(Rc::new(VecModel::from(views))));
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
        let it = &s.playback.item;
        let cue = active_cue_text(subtitle_cues, s.position_secs);
        let res_tag = format_resolution(it.width, it.height);
        let res_detail = format_resolution_detail(it.width, it.height);
        let vcodec = format_codec(it.video_codec.as_deref());
        let acodec = format_codec(it.audio_codec.as_deref());
        let container = it.container.to_uppercase();
        let bitrate = format_bitrate(it.bitrate);
        let size = format_bytes(it.size_bytes);
        let subs_info = if it.subtitles.is_empty() {
            "Tidak ada".into()
        } else {
            format!("{} track (WebVTT)", it.subtitles.len())
        };
        let summary = [
            res_tag,
            vcodec.clone(),
            acodec.clone(),
            container.clone(),
            s.mode_label().to_string(),
        ]
        .into_iter()
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");

        (
            it.title.clone(),
            summary,
            if vcodec.is_empty() { "Auto / Native".into() } else { vcodec },
            if acodec.is_empty() { "Auto / Native".into() } else { acodec },
            res_detail,
            container,
            bitrate,
            size,
            subs_info,
            s.mode_label().to_string(),
            s.subtitle_label(),
            s.formatted_time(),
            s.is_playing,
            s.progress_ratio(),
            cue,
        )
    });
    let _ = weak.upgrade_in_event_loop(move |win| {
        if let Some((
            title,
            summary,
            vcodec,
            acodec,
            res_detail,
            container,
            bitrate,
            size,
            subs_info,
            mode,
            sub,
            time,
            playing,
            ratio,
            cue,
        )) = snapshot
        {
            win.set_player_active(true);
            win.set_player_title(title.into());
            win.set_player_codec_summary(summary.into());
            win.set_player_video_codec(vcodec.into());
            win.set_player_audio_codec(acodec.into());
            win.set_player_resolution(res_detail.into());
            win.set_player_container(container.into());
            win.set_player_bitrate(bitrate.into());
            win.set_player_size(size.into());
            win.set_player_subtitles_info(subs_info.into());
            win.set_player_mode_label(mode.into());
            win.set_player_subtitle_label(sub.into());
            win.set_player_time_label(time.into());
            win.set_player_is_playing(playing);
            win.set_player_progress(ratio);
            win.set_active_subtitle_text(cue.into());
        } else {
            win.set_player_active(false);
            win.set_stage_open(false);
            win.set_show_codec_panel(false);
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

async fn refresh_home_data(
    c: &JellyRustClient,
    weak: &slint::Weak<AppWindow>,
    poster_cache: &mut HashMap<String, Vec<u8>>,
) {
    let libs = c.list_libraries().await.unwrap_or_default();
    let resume = c.get_resume_items().await.map(|r| r.items).unwrap_or_default();
    let items = c.list_items(None, None).await.map(|r| r.items).unwrap_or_default();
    let shows = c.list_shows(None, None).await.map(|r| r.series).unwrap_or_default();

    let hero_dto = resume.first().or_else(|| items.first()).cloned();
    let hero_payload = match hero_dto {
        Some(ref h) => Some(prepare_single_payload(c, h, poster_cache).await),
        None => None,
    };
    let resume_payloads = prepare_media_payloads(c, &resume, poster_cache).await;
    let item_payloads = prepare_media_payloads(c, &items, poster_cache).await;
    let show_payloads = prepare_series_payloads(c, &shows, poster_cache).await;
    let lib_views = to_library_views(&libs);

    let _ = weak.upgrade_in_event_loop(move |win| {
        win.set_libraries(ModelRc::from(Rc::new(VecModel::from(lib_views))));
        if let Some(hp) = hero_payload {
            win.set_has_hero(true);
            win.set_hero_item(hp.into_slint());
        } else {
            win.set_has_hero(false);
        }
    });
    push_resume_payloads_to_ui(weak, resume_payloads);
    push_media_payloads_to_ui(weak, item_payloads);
    push_series_payloads_to_ui(weak, show_payloads);
}

fn main() -> Result<(), slint::PlatformError> {
    tracing_subscriber::fmt::init();

    let app = AppWindow::new()?;
    let (tx, mut rx) = mpsc::unbounded_channel::<WorkerCmd>();
    let weak = app.as_weak();

    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().expect("Failed to start Tokio runtime");
        rt.block_on(async move {
            let mut client: Option<JellyRustClient> = None;
            let mut transcoding_enabled = false;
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
                                let pub_info = c.public_info().await.ok();
                                let result = if register {
                                    c.register(username, password).await
                                } else {
                                    c.authenticate(username, password).await
                                };
                                match result {
                                    Ok(auth) => {
                                        transcoding_enabled = pub_info.as_ref().map(|i| i.transcoding_enabled).unwrap_or(false);
                                        let mode_text = if transcoding_enabled {
                                            "Direct Play + Transcode"
                                        } else {
                                            "Direct Play Only (STB 1GB)"
                                        };
                                        let uname = auth.user.username;
                                        let is_admin = auth.user.is_admin;
                                        let _ = weak.upgrade_in_event_loop(move |win| {
                                            win.set_logged_in(true);
                                            win.set_view_mode("home".into());
                                            win.set_current_user(uname.into());
                                            win.set_is_admin(is_admin);
                                            win.set_transcoding_enabled(transcoding_enabled);
                                            win.set_server_mode_label(mode_text.into());
                                            win.set_status_message("".into());
                                        });
                                        refresh_home_data(&c, &weak, &mut poster_cache).await;
                                        client = Some(c);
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
                            WorkerCmd::LoadHome => {
                                if let Some(c) = &client {
                                    let _ = weak.upgrade_in_event_loop(|win| {
                                        win.set_view_mode("home".into());
                                        win.set_status_message("".into());
                                    });
                                    refresh_home_data(c, &weak, &mut poster_cache).await;
                                }
                            }
                            WorkerCmd::LoadCatalog { library_id, search, unwatched_only } => {
                                if let Some(c) = &client {
                                    if let Ok(resp) = c.list_items(library_id.as_deref(), search.as_deref()).await {
                                        let filtered: Vec<MediaItemDto> = if unwatched_only {
                                            resp.items.into_iter().filter(|i| !i.played).collect()
                                        } else {
                                            resp.items
                                        };
                                        let payloads = prepare_media_payloads(c, &filtered, &mut poster_cache).await;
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
                            WorkerCmd::OpenItemDetail { item_id } => {
                                if let Some(c) = &client {
                                    match c.get_item(&item_id).await {
                                        Ok(item) => {
                                            let payload = prepare_single_payload(c, &item, &mut poster_cache).await;
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_detail_item(payload.into_slint());
                                                win.set_view_mode("item-detail".into());
                                                win.set_status_message("".into());
                                            });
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
                            WorkerCmd::ToggleItemWatched { item_id } => {
                                if let Some(c) = &client {
                                    if let Ok(item) = c.get_item(&item_id).await {
                                        let next_played = !item.played;
                                        let _ = c.report_progress(&PlaybackProgressRequest {
                                            item_id: item.id.clone(),
                                            position_secs: if next_played { item.duration_secs.unwrap_or(0.0) } else { 0.0 },
                                            is_paused: true,
                                            played: Some(next_played),
                                        }).await;
                                        if let Ok(updated) = c.get_item(&item_id).await {
                                            let payload = prepare_single_payload(c, &updated, &mut poster_cache).await;
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_detail_item(payload.into_slint());
                                                win.set_status_message(if next_played { "Ditandai sudah ditonton." } else { "Ditandai belum ditonton." }.into());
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
                                            let msg = format!("Poster diperbarui ({})", res.source);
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
                                            let msg = format!("Poster diperbarui ({})", res.source);
                                            if let Ok(updated) = c.get_item(&item_id).await {
                                                let payload = prepare_single_payload(c, &updated, &mut poster_cache).await;
                                                let _ = weak.upgrade_in_event_loop(move |win| {
                                                    win.set_detail_item(payload.into_slint());
                                                    win.set_status_message(msg.into());
                                                });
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
                                                "Scan selesai: {} file, {} baru, {} serial, {} poster",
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
                            WorkerCmd::PlayItem { item_id, resume } => {
                                if let Some(c) = &client {
                                    match c.get_playback_info(&item_id).await {
                                        Ok(info) => {
                                            let st = NativePlayerState::start(info, resume, transcoding_enabled);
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
                                    if transcoding_enabled {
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
        app.on_select_home(move || {
            let _ = tx.send(WorkerCmd::LoadHome);
        });
    }
    {
        let tx = tx.clone();
        let weak_sel = app.as_weak();
        app.on_select_library(move |id, title| {
            let unwatched = weak_sel
                .upgrade()
                .map(|win| {
                    win.set_view_mode("library".into());
                    win.set_active_library_id(id.clone());
                    win.set_active_library_title(title);
                    win.get_filter_unwatched()
                })
                .unwrap_or(false);
            let lib_opt = if id.is_empty() { None } else { Some(id.into()) };
            let _ = tx.send(WorkerCmd::LoadCatalog {
                library_id: lib_opt,
                search: None,
                unwatched_only: unwatched,
            });
        });
    }
    {
        let tx = tx.clone();
        let weak_filt = app.as_weak();
        app.on_toggle_unwatched_filter(move || {
            if let Some(win) = weak_filt.upgrade() {
                let next = !win.get_filter_unwatched();
                win.set_filter_unwatched(next);
                let id: String = win.get_active_library_id().into();
                let lib_opt = if id.is_empty() { None } else { Some(id) };
                let _ = tx.send(WorkerCmd::LoadCatalog {
                    library_id: lib_opt,
                    search: None,
                    unwatched_only: next,
                });
            }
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
        let weak_s = app.as_weak();
        app.on_select_search_view(move || {
            let q = weak_s
                .upgrade()
                .map(|win| {
                    win.set_view_mode("search".into());
                    win.get_search_query().to_string()
                })
                .unwrap_or_default();
            let _ = tx.send(WorkerCmd::LoadCatalog {
                library_id: None,
                search: if q.is_empty() { None } else { Some(q) },
                unwatched_only: false,
            });
        });
    }
    {
        let tx = tx.clone();
        app.on_open_item_detail(move |item_id| {
            let _ = tx.send(WorkerCmd::OpenItemDetail {
                item_id: item_id.into(),
            });
        });
    }
    {
        let tx = tx.clone();
        app.on_toggle_item_watched(move |item_id| {
            let _ = tx.send(WorkerCmd::ToggleItemWatched {
                item_id: item_id.into(),
            });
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
        app.on_search_changed(move |q| {
            let _ = tx.send(WorkerCmd::LoadCatalog {
                library_id: None,
                search: Some(q.into()),
                unwatched_only: false,
            });
        });
    }
    {
        let tx = tx.clone();
        app.on_play_item(move |id, resume| {
            let _ = tx.send(WorkerCmd::PlayItem {
                item_id: id.into(),
                resume,
            });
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
