#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod player;
mod subtitle;
mod video_decoder;

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

use futures_util::stream::{self, StreamExt};
use jellyrust_client::JellyRustClient;
use jellyrust_core::{
    IptvCategoryDto, IptvChannelDto, LibraryDto, MediaItemDto, PlaybackProgressRequest,
    SeriesDetailDto, SeriesDto,
};
use player::{
    format_bitrate, format_bytes, format_codec, format_resolution, format_resolution_detail,
    format_secs, NativePlayerState,
};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use tokio::sync::{mpsc, RwLock};
use video_decoder::{
    decode_poster_image, spawn_mpv_player, MpvLaunchConfig, PlayerEvent, VideoPipelineHandle,
};

slint::include_modules!();

enum WorkerCmd {
    Login {
        url: String,
        username: String,
        password: String,
        register: bool,
    },
    Logout,
    RefreshAll,
    LoadHome,
    LoadCatalog {
        library_id: Option<String>,
        search: Option<String>,
        unwatched_only: bool,
    },
    LoadShows,
    OpenIptv {
        library_id: Option<String>,
    },
    IptvSearch(String),
    IptvSelectCountry(String),
    IptvSelectCategory(String),
    IptvToggleOnlineOnly,
    IptvToggleHideOffline,
    IptvLoadMore,
    IptvCheckStatus,
    IptvScanActive,
    PlayIptvChannel {
        channel_id: String,
    },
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
    AdjustSubtitleDelay(f64),
    ResetSubtitleDelay,
    SeekRatio(f32),
    StopPlayback,
}

#[derive(Default)]
struct IptvFilterState {
    library_id: Option<String>,
    country: String,
    category: String,
    search: String,
    hide_offline: bool,
    online_only: bool,
    channels: Vec<IptvChannelDto>,
    categories: Vec<IptvCategoryDto>,
    countries: Vec<IptvCategoryDto>,
    total_count: i64,
}

#[derive(Default)]
struct CatalogCache {
    libraries: Vec<LibraryDto>,
    all_items: Vec<MediaItemDto>,
    shows: Vec<SeriesDto>,
    resume: Vec<MediaItemDto>,
}

impl CatalogCache {
    fn show_library_ids(&self) -> HashSet<&str> {
        self.libraries
            .iter()
            .filter(|l| l.kind.as_str().eq_ignore_ascii_case("shows"))
            .map(|l| l.id.as_str())
            .collect()
    }

    /// Movies for Beranda & Semua Pustaka: excludes TV Show libraries and series episodes, sorted newest first.
    fn pure_movies(&self) -> Vec<MediaItemDto> {
        let show_libs = self.show_library_ids();
        let mut out: Vec<MediaItemDto> = self
            .all_items
            .iter()
            .filter(|m| !show_libs.contains(m.library_id.as_str()) && m.series_id.is_none())
            .cloned()
            .collect();
        // Fallback: if every item in non-show libraries somehow had series_id set, still show non-show items
        if out.is_empty() {
            out = self
                .all_items
                .iter()
                .filter(|m| !show_libs.contains(m.library_id.as_str()))
                .cloned()
                .collect();
        }
        out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        out
    }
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

fn build_iptv_source_chips(libs: &[LibraryDto], active_lib_id: Option<&str>) -> Vec<IptvChipView> {
    let iptv_libs: Vec<&LibraryDto> = libs
        .iter()
        .filter(|l| l.kind.as_str().eq_ignore_ascii_case("iptv"))
        .collect();
    if iptv_libs.is_empty() {
        return Vec::new();
    }
    let total: i64 = iptv_libs.iter().map(|l| l.item_count).sum();
    let mut chips = Vec::with_capacity(iptv_libs.len() + 1);
    chips.push(IptvChipView {
        id: SharedString::from(""),
        label: SharedString::from(format!("Semua IPTV ({total})")),
        selected: active_lib_id.is_none(),
    });
    for lib in iptv_libs {
        chips.push(IptvChipView {
            id: SharedString::from(lib.id.as_str()),
            label: SharedString::from(format!("{} ({})", lib.name, lib.item_count)),
            selected: active_lib_id == Some(lib.id.as_str()),
        });
    }
    chips
}

fn build_iptv_channel_views(channels: &[IptvChannelDto]) -> Vec<IptvChannelView> {
    channels
        .iter()
        .map(|ch| {
            let status_norm = ch.status.as_deref().unwrap_or("").trim().to_lowercase();
            let status_label = match status_norm.as_str() {
                "online" => "ONLINE",
                "offline" => "OFFLINE",
                _ => "LIVE",
            };
            IptvChannelView {
                id: SharedString::from(ch.id.as_str()),
                library_id: SharedString::from(ch.library_id.as_str()),
                name: SharedString::from(ch.name.as_str()),
                category: SharedString::from(ch.category.as_str()),
                country: SharedString::from(ch.country.as_deref().unwrap_or("")),
                status: SharedString::from(status_norm.as_str()),
                status_label: SharedString::from(status_label),
                now_playing: SharedString::from(ch.now_playing.as_deref().unwrap_or("")),
            }
        })
        .collect()
}

fn push_iptv_state_to_ui(
    weak: &slint::Weak<AppWindow>,
    libs: &[LibraryDto],
    iptv: &IptvFilterState,
    loading: bool,
) {
    let iptv_libs: Vec<&LibraryDto> = libs
        .iter()
        .filter(|l| l.kind.as_str().eq_ignore_ascii_case("iptv"))
        .collect();
    let total_all_iptv: i64 = iptv_libs.iter().map(|l| l.item_count).sum();
    let active_lib = iptv
        .library_id
        .as_deref()
        .and_then(|id| iptv_libs.iter().copied().find(|l| l.id == id));

    let header_title = active_lib
        .map(|l| l.name.clone())
        .unwrap_or_else(|| "Semua Live TV (IPTV)".to_string());
    let source_subtitle = if let Some(lib) = active_lib {
        format!("Sumber aktif: {} | {} channel terindeks", lib.name, lib.item_count)
    } else if iptv_libs.len() > 1 {
        format!(
            "Sumber aktif: Gabungan {} sumber IPTV | total {} channel",
            iptv_libs.len(),
            total_all_iptv
        )
    } else if let Some(only) = iptv_libs.first() {
        format!("Sumber aktif: {} | {} channel", only.name, only.item_count)
    } else {
        "Sumber aktif: Live TV (IPTV)".to_string()
    };

    let active_id_str = iptv.library_id.clone().unwrap_or_default();
    let source_chips = build_iptv_source_chips(libs, iptv.library_id.as_deref());

    let mut country_chips = Vec::new();
    if !iptv.countries.is_empty() {
        country_chips.push(IptvChipView {
            id: SharedString::from(""),
            label: SharedString::from("Semua Negara"),
            selected: iptv.country.is_empty(),
        });
        for c in iptv.countries.iter().take(24) {
            country_chips.push(IptvChipView {
                id: SharedString::from(c.name.as_str()),
                label: SharedString::from(format!("{} ({})", c.name, c.count)),
                selected: iptv.country.eq_ignore_ascii_case(&c.name),
            });
        }
    }

    let mut category_chips = Vec::new();
    if !iptv.categories.is_empty() {
        category_chips.push(IptvChipView {
            id: SharedString::from(""),
            label: SharedString::from("Semua Kategori"),
            selected: iptv.category.is_empty(),
        });
        for cat in iptv.categories.iter().take(36) {
            category_chips.push(IptvChipView {
                id: SharedString::from(cat.name.as_str()),
                label: SharedString::from(format!("{} ({})", cat.name, cat.count)),
                selected: iptv.category.eq_ignore_ascii_case(&cat.name),
            });
        }
    }

    let channel_views = build_iptv_channel_views(&iptv.channels);
    let total_count = iptv.total_count as i32;
    let loaded_count = iptv.channels.len() as i32;
    let online_only = iptv.online_only;
    let hide_offline = iptv.hide_offline;

    let _ = weak.upgrade_in_event_loop(move |win| {
        win.set_iptv_active_library_id(active_id_str.into());
        win.set_iptv_header_title(header_title.into());
        win.set_iptv_source_subtitle(source_subtitle.into());
        win.set_iptv_total_count(total_count);
        win.set_iptv_loaded_count(loaded_count);
        win.set_iptv_online_only(online_only);
        win.set_iptv_hide_offline(hide_offline);
        win.set_iptv_loading(loading);
        win.set_iptv_source_chips(ModelRc::from(Rc::new(VecModel::from(source_chips))));
        win.set_iptv_country_chips(ModelRc::from(Rc::new(VecModel::from(country_chips))));
        win.set_iptv_category_chips(ModelRc::from(Rc::new(VecModel::from(category_chips))));
        win.set_iptv_channels(ModelRc::from(Rc::new(VecModel::from(channel_views))));
    });
}

async fn load_iptv_channels(
    c: &JellyRustClient,
    weak: &slint::Weak<AppWindow>,
    libs: &[LibraryDto],
    iptv: &mut IptvFilterState,
    append: bool,
) {
    push_iptv_state_to_ui(weak, libs, iptv, true);
    let offset = if append { iptv.channels.len() as i64 } else { 0 };
    match c
        .list_iptv_channels(
            iptv.library_id.as_deref(),
            if iptv.category.is_empty() {
                None
            } else {
                Some(iptv.category.as_str())
            },
            if iptv.country.is_empty() {
                None
            } else {
                Some(iptv.country.as_str())
            },
            if iptv.search.trim().is_empty() {
                None
            } else {
                Some(iptv.search.trim())
            },
            iptv.hide_offline,
            iptv.online_only,
            120,
            offset,
        )
        .await
    {
        Ok(resp) => {
            if append {
                iptv.channels.extend(resp.channels);
            } else {
                iptv.channels = resp.channels;
                iptv.countries = resp.countries;
            }
            iptv.total_count = resp.total_count;
            iptv.categories = resp.categories;
            push_iptv_state_to_ui(weak, libs, iptv, false);
        }
        Err(e) => {
            push_iptv_state_to_ui(weak, libs, iptv, false);
            let msg = format!("Gagal memuat channel IPTV: {e}");
            let _ = weak.upgrade_in_event_loop(move |win| {
                win.set_status_message(msg.into());
            });
        }
    }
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

fn build_media_payload_sync(
    m: &MediaItemDto,
    cache_map: &HashMap<String, Vec<u8>>,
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

    let poster_bytes = m
        .poster_url
        .as_ref()
        .and_then(|url| cache_map.get(url).cloned());

    let display_title = match (&m.series_name, m.season_number, m.episode_number) {
        (Some(sname), Some(s), Some(e)) => match &m.episode_title {
            Some(et) if !et.is_empty() => format!("{sname} S{s:02}E{e:02} - {et}"),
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
            meta_parts.join(" | ")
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

fn build_series_payload_sync(
    s: &SeriesDto,
    cache_map: &HashMap<String, Vec<u8>>,
) -> SeriesViewPayload {
    let poster_bytes = s
        .poster_url
        .as_ref()
        .and_then(|url| cache_map.get(url).cloned());
    SeriesViewPayload {
        id: s.id.clone(),
        name: s.name.clone(),
        meta: format!("{} Season | {} Episode", s.season_count, s.episode_count),
        overview: s.overview.clone().unwrap_or_default(),
        poster_bytes,
    }
}

fn push_media_payloads_to_ui(weak: &slint::Weak<AppWindow>, payloads: Vec<MediaViewPayload>) {
    let _ = weak.upgrade_in_event_loop(move |win| {
        let views: Vec<MediaItemView> = payloads
            .into_iter()
            .map(MediaViewPayload::into_slint)
            .collect();
        win.set_items(ModelRc::from(Rc::new(VecModel::from(views))));
        win.set_catalog_loading(false);
    });
}

fn push_resume_payloads_to_ui(weak: &slint::Weak<AppWindow>, payloads: Vec<MediaViewPayload>) {
    let _ = weak.upgrade_in_event_loop(move |win| {
        let views: Vec<MediaItemView> = payloads
            .into_iter()
            .map(MediaViewPayload::into_slint)
            .collect();
        win.set_resume_items(ModelRc::from(Rc::new(VecModel::from(views))));
    });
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
        win.set_catalog_loading(false);
    });
}

/// Immediately pushes items to UI (0ms render) and fetches any uncached posters concurrently in the background
/// without blocking navigation or playback.
async fn display_items_fast(
    client: &JellyRustClient,
    weak: &slint::Weak<AppWindow>,
    items: Vec<MediaItemDto>,
    poster_cache: &Arc<RwLock<HashMap<String, Vec<u8>>>>,
    items_gen: &Arc<AtomicU64>,
) {
    let gen = items_gen.fetch_add(1, Ordering::SeqCst) + 1;

    // 1. Instant render with any already-cached posters
    let missing_urls: Vec<String> = {
        let cache = poster_cache.read().await;
        let payloads: Vec<MediaViewPayload> = items
            .iter()
            .map(|m| build_media_payload_sync(m, &cache))
            .collect();
        push_media_payloads_to_ui(weak, payloads);

        let mut urls = Vec::new();
        let mut seen = HashSet::new();
        for m in &items {
            if let Some(u) = &m.poster_url {
                if !cache.contains_key(u) && seen.insert(u.clone()) {
                    urls.push(u.clone());
                }
            }
        }
        urls
    };

    if missing_urls.is_empty() {
        return;
    }

    // 2. Fetch missing posters concurrently in background task
    let c = client.clone();
    let weak = weak.clone();
    let cache = poster_cache.clone();
    let gen_ref = items_gen.clone();

    tokio::spawn(async move {
        let fetched: Vec<(String, Vec<u8>)> = stream::iter(missing_urls.into_iter())
            .map(|url| {
                let c = c.clone();
                async move {
                    match c.fetch_bytes(&url).await {
                        Ok(bytes) if !bytes.is_empty() => Some((url, bytes)),
                        _ => None,
                    }
                }
            })
            .buffer_unordered(6)
            .filter_map(|res| async move { res })
            .collect()
            .await;

        if fetched.is_empty() {
            return;
        }
        {
            let mut w = cache.write().await;
            for (u, b) in fetched {
                w.insert(u, b);
            }
        }
        if gen_ref.load(Ordering::SeqCst) != gen {
            return;
        }
        let r = cache.read().await;
        let payloads: Vec<MediaViewPayload> = items
            .iter()
            .map(|m| build_media_payload_sync(m, &r))
            .collect();
        push_media_payloads_to_ui(&weak, payloads);
    });
}

async fn display_shows_fast(
    client: &JellyRustClient,
    weak: &slint::Weak<AppWindow>,
    shows: Vec<SeriesDto>,
    poster_cache: &Arc<RwLock<HashMap<String, Vec<u8>>>>,
    shows_gen: &Arc<AtomicU64>,
) {
    let gen = shows_gen.fetch_add(1, Ordering::SeqCst) + 1;

    let missing_urls: Vec<String> = {
        let cache = poster_cache.read().await;
        let payloads: Vec<SeriesViewPayload> = shows
            .iter()
            .map(|s| build_series_payload_sync(s, &cache))
            .collect();
        push_series_payloads_to_ui(weak, payloads);

        let mut urls = Vec::new();
        let mut seen = HashSet::new();
        for s in &shows {
            if let Some(u) = &s.poster_url {
                if !cache.contains_key(u) && seen.insert(u.clone()) {
                    urls.push(u.clone());
                }
            }
        }
        urls
    };

    if missing_urls.is_empty() {
        return;
    }

    let c = client.clone();
    let weak = weak.clone();
    let cache = poster_cache.clone();
    let gen_ref = shows_gen.clone();

    tokio::spawn(async move {
        let fetched: Vec<(String, Vec<u8>)> = stream::iter(missing_urls.into_iter())
            .map(|url| {
                let c = c.clone();
                async move {
                    match c.fetch_bytes(&url).await {
                        Ok(bytes) if !bytes.is_empty() => Some((url, bytes)),
                        _ => None,
                    }
                }
            })
            .buffer_unordered(6)
            .filter_map(|res| async move { res })
            .collect()
            .await;

        if fetched.is_empty() {
            return;
        }
        {
            let mut w = cache.write().await;
            for (u, b) in fetched {
                w.insert(u, b);
            }
        }
        if gen_ref.load(Ordering::SeqCst) != gen {
            return;
        }
        let r = cache.read().await;
        let payloads: Vec<SeriesViewPayload> = shows
            .iter()
            .map(|s| build_series_payload_sync(s, &r))
            .collect();
        push_series_payloads_to_ui(&weak, payloads);
    });
}

async fn display_resume_and_hero_fast(
    client: &JellyRustClient,
    weak: &slint::Weak<AppWindow>,
    resume: Vec<MediaItemDto>,
    hero_dto: Option<MediaItemDto>,
    poster_cache: &Arc<RwLock<HashMap<String, Vec<u8>>>>,
    hero_gen: &Arc<AtomicU64>,
) {
    let gen = hero_gen.fetch_add(1, Ordering::SeqCst) + 1;

    let missing_urls: Vec<String> = {
        let cache = poster_cache.read().await;
        let resume_payloads: Vec<MediaViewPayload> = resume
            .iter()
            .map(|m| build_media_payload_sync(m, &cache))
            .collect();
        let hero_payload = hero_dto
            .as_ref()
            .map(|h| build_media_payload_sync(h, &cache));

        push_resume_payloads_to_ui(weak, resume_payloads);
        let _ = weak.upgrade_in_event_loop(move |win| {
            if let Some(hp) = hero_payload {
                win.set_has_hero(true);
                win.set_hero_item(hp.into_slint());
            } else {
                win.set_has_hero(false);
            }
        });

        let mut urls = Vec::new();
        let mut seen = HashSet::new();
        if let Some(h) = &hero_dto {
            if let Some(u) = &h.poster_url {
                if !cache.contains_key(u) && seen.insert(u.clone()) {
                    urls.push(u.clone());
                }
            }
        }
        for m in &resume {
            if let Some(u) = &m.poster_url {
                if !cache.contains_key(u) && seen.insert(u.clone()) {
                    urls.push(u.clone());
                }
            }
        }
        urls
    };

    if missing_urls.is_empty() {
        return;
    }

    let c = client.clone();
    let weak = weak.clone();
    let cache = poster_cache.clone();
    let gen_ref = hero_gen.clone();

    tokio::spawn(async move {
        let fetched: Vec<(String, Vec<u8>)> = stream::iter(missing_urls.into_iter())
            .map(|url| {
                let c = c.clone();
                async move {
                    match c.fetch_bytes(&url).await {
                        Ok(bytes) if !bytes.is_empty() => Some((url, bytes)),
                        _ => None,
                    }
                }
            })
            .buffer_unordered(6)
            .filter_map(|res| async move { res })
            .collect()
            .await;

        if fetched.is_empty() {
            return;
        }
        {
            let mut w = cache.write().await;
            for (u, b) in fetched {
                w.insert(u, b);
            }
        }
        if gen_ref.load(Ordering::SeqCst) != gen {
            return;
        }
        let r = cache.read().await;
        let resume_payloads: Vec<MediaViewPayload> = resume
            .iter()
            .map(|m| build_media_payload_sync(m, &r))
            .collect();
        let hero_payload = hero_dto.as_ref().map(|h| build_media_payload_sync(h, &r));
        push_resume_payloads_to_ui(&weak, resume_payloads);
        let _ = weak.upgrade_in_event_loop(move |win| {
            if let Some(hp) = hero_payload {
                win.set_has_hero(true);
                win.set_hero_item(hp.into_slint());
            }
        });
    });
}

fn push_player_ui(weak: &slint::Weak<AppWindow>, state: Option<&NativePlayerState>) {
    let snapshot = state.map(|s| {
        let it = &s.playback.item;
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
        .join(" | ");

        (
            it.title.clone(),
            summary,
            if vcodec.is_empty() {
                "Auto / Native".into()
            } else {
                vcodec
            },
            if acodec.is_empty() {
                "Auto / Native".into()
            } else {
                acodec
            },
            res_detail,
            container,
            bitrate,
            size,
            subs_info,
            s.mode_label().to_string(),
            s.subtitle_label(),
            s.subtitle_delay_label(),
            s.formatted_time(),
            s.is_playing,
            s.progress_ratio(),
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
            sub_delay,
            time,
            playing,
            ratio,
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
            win.set_player_subtitle_delay_label(sub_delay.into());
            win.set_player_time_label(time.into());
            win.set_player_is_playing(playing);
            win.set_player_progress(ratio);
        } else {
            win.set_player_active(false);
            win.set_stage_open(false);
            win.set_show_codec_panel(false);
            win.set_player_is_playing(false);
            win.set_player_subtitle_delay_label("0.0s".into());
            win.set_active_subtitle_text("".into());
            win.set_video_frame(Image::default());
        }
    });
}

async fn refresh_catalog_cache(
    c: &JellyRustClient,
    weak: &slint::Weak<AppWindow>,
    catalog: &mut CatalogCache,
    poster_cache: &Arc<RwLock<HashMap<String, Vec<u8>>>>,
    items_gen: &Arc<AtomicU64>,
    shows_gen: &Arc<AtomicU64>,
    hero_gen: &Arc<AtomicU64>,
    push_home_views: bool,
) {
    let (libs_res, resume_res, items_res, shows_res) = tokio::join!(
        c.list_libraries(),
        c.get_resume_items(),
        c.list_items(None, None),
        c.list_shows(None, None),
    );

    if let Ok(libs) = libs_res {
        catalog.libraries = libs;
    }
    if let Ok(r) = resume_res {
        catalog.resume = r.items;
    }
    if let Ok(it) = items_res {
        catalog.all_items = it.items;
    }
    if let Ok(sh) = shows_res {
        catalog.shows = sh.series;
    }

    let lib_views = to_library_views(&catalog.libraries);
    let iptv_libs_dto: Vec<LibraryDto> = catalog
        .libraries
        .iter()
        .filter(|l| l.kind.as_str().eq_ignore_ascii_case("iptv"))
        .cloned()
        .collect();
    let total_iptv_count: i32 = iptv_libs_dto.iter().map(|l| l.item_count as i32).sum();
    let iptv_lib_views = to_library_views(&iptv_libs_dto);

    let _ = weak.upgrade_in_event_loop(move |win| {
        win.set_libraries(ModelRc::from(Rc::new(VecModel::from(lib_views))));
        win.set_iptv_libraries(ModelRc::from(Rc::new(VecModel::from(iptv_lib_views))));
        win.set_total_iptv_count(total_iptv_count);
    });

    if push_home_views {
        let pure_movies = catalog.pure_movies();
        let hero_dto = catalog
            .resume
            .first()
            .or_else(|| pure_movies.first())
            .cloned();
        display_resume_and_hero_fast(
            c,
            weak,
            catalog.resume.clone(),
            hero_dto,
            poster_cache,
            hero_gen,
        )
        .await;
        display_items_fast(c, weak, pure_movies, poster_cache, items_gen).await;
        display_shows_fast(c, weak, catalog.shows.clone(), poster_cache, shows_gen).await;
    }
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
            let mut active_series: Option<SeriesDetailDto> = None;
            let mut catalog = CatalogCache::default();
            let mut iptv_state = IptvFilterState::default();
            let poster_cache: Arc<RwLock<HashMap<String, Vec<u8>>>> =
                Arc::new(RwLock::new(HashMap::new()));
            let items_gen = Arc::new(AtomicU64::new(0));
            let shows_gen = Arc::new(AtomicU64::new(0));
            let hero_gen = Arc::new(AtomicU64::new(0));

            let (player_ev_tx, mut player_ev_rx) = mpsc::unbounded_channel::<PlayerEvent>();
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
            let mut ticks_since_sync: u32 = 0;

            loop {
                tokio::select! {
                    Some(ev) = player_ev_rx.recv() => {
                        match ev {
                            PlayerEvent::StatusUpdate { position_secs, duration_secs, paused } => {
                                if let Some(st) = &mut active_player {
                                    st.position_secs = position_secs;
                                    if let Some(d) = duration_secs {
                                        if d > 0.0 {
                                            st.playback.item.duration_secs = Some(d);
                                        }
                                    }
                                    st.is_playing = !paused;
                                    push_player_ui(&weak, Some(st));
                                }
                            }
                            PlayerEvent::Ended { final_position_secs } => {
                                active_pipeline = None;
                                if let (Some(c), Some(mut st)) = (&client, active_player.take()) {
                                    if !st.is_live {
                                        st.position_secs = final_position_secs;
                                        let _ = c.report_progress(&PlaybackProgressRequest {
                                            item_id: st.playback.item.id,
                                            position_secs: st.position_secs,
                                            is_paused: true,
                                            played: None,
                                        }).await;
                                        // Refresh resume shelf silently
                                        if let Ok(r) = c.get_resume_items().await {
                                            catalog.resume = r.items;
                                            let hero_dto = catalog
                                                .resume
                                                .first()
                                                .cloned()
                                                .or_else(|| catalog.pure_movies().into_iter().next());
                                            display_resume_and_hero_fast(
                                                c,
                                                &weak,
                                                catalog.resume.clone(),
                                                hero_dto,
                                                &poster_cache,
                                                &hero_gen,
                                            ).await;
                                        }
                                    }
                                }
                                push_player_ui(&weak, None);
                            }
                            PlayerEvent::Error(msg) => {
                                active_pipeline = None;
                                active_player = None;
                                push_player_ui(&weak, None);
                                let _ = weak.upgrade_in_event_loop(move |win| {
                                    win.set_status_message(msg.into());
                                });
                            }
                        }
                    }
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
                                            win.set_catalog_loading(true);
                                        });
                                        refresh_catalog_cache(
                                            &c,
                                            &weak,
                                            &mut catalog,
                                            &poster_cache,
                                            &items_gen,
                                            &shows_gen,
                                            &hero_gen,
                                            true,
                                        ).await;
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
                                active_series = None;
                                catalog = CatalogCache::default();
                                iptv_state = IptvFilterState::default();
                                poster_cache.write().await.clear();
                                client = None;
                                push_player_ui(&weak, None);
                                let _ = weak.upgrade_in_event_loop(|win| {
                                    win.set_logged_in(false);
                                    win.set_status_message("".into());
                                });
                            }
                            WorkerCmd::RefreshAll => {
                                if let Some(c) = &client {
                                    poster_cache.write().await.clear();
                                    refresh_catalog_cache(
                                        c,
                                        &weak,
                                        &mut catalog,
                                        &poster_cache,
                                        &items_gen,
                                        &shows_gen,
                                        &hero_gen,
                                        true,
                                    ).await;
                                    if !iptv_state.channels.is_empty() || iptv_state.library_id.is_some() {
                                        load_iptv_channels(c, &weak, &catalog.libraries, &mut iptv_state, false).await;
                                    }
                                    let _ = weak.upgrade_in_event_loop(|win| {
                                        win.set_status_message("Katalog, poster, dan daftar IPTV disinkronkan.".into());
                                    });
                                }
                            }
                            WorkerCmd::LoadHome => {
                                if let Some(c) = &client {
                                    let _ = weak.upgrade_in_event_loop(|win| {
                                        win.set_view_mode("home".into());
                                        win.set_status_message("".into());
                                    });
                                    // Render cached Home instantly first (0ms), then refresh silently
                                    let pure_movies = catalog.pure_movies();
                                    if !pure_movies.is_empty() || !catalog.shows.is_empty() {
                                        let hero_dto = catalog.resume.first().or_else(|| pure_movies.first()).cloned();
                                        display_resume_and_hero_fast(c, &weak, catalog.resume.clone(), hero_dto, &poster_cache, &hero_gen).await;
                                        display_items_fast(c, &weak, pure_movies, &poster_cache, &items_gen).await;
                                        display_shows_fast(c, &weak, catalog.shows.clone(), &poster_cache, &shows_gen).await;
                                    }
                                    refresh_catalog_cache(
                                        c,
                                        &weak,
                                        &mut catalog,
                                        &poster_cache,
                                        &items_gen,
                                        &shows_gen,
                                        &hero_gen,
                                        true,
                                    ).await;
                                }
                            }
                            WorkerCmd::LoadCatalog { library_id, search, unwatched_only } => {
                                if let Some(c) = &client {
                                    let target_lib = library_id
                                        .as_deref()
                                        .and_then(|id| catalog.libraries.iter().find(|l| l.id == id))
                                        .cloned();

                                    // Clicking any IPTV library routes straight to Live TV scoped to that source
                                    if let Some(ref lib) = target_lib {
                                        if lib.kind.as_str().eq_ignore_ascii_case("iptv") {
                                            if iptv_state.library_id.as_deref() != Some(lib.id.as_str()) {
                                                iptv_state.library_id = Some(lib.id.clone());
                                                iptv_state.country.clear();
                                                iptv_state.category.clear();
                                            }
                                            let _ = weak.upgrade_in_event_loop(|win| {
                                                win.set_view_mode("iptv".into());
                                                win.set_status_message("".into());
                                            });
                                            load_iptv_channels(c, &weak, &catalog.libraries, &mut iptv_state, false).await;
                                            continue;
                                        }
                                        if lib.kind.as_str().eq_ignore_ascii_case("shows") {
                                            let _ = weak.upgrade_in_event_loop(|win| {
                                                win.set_active_library_is_shows(true);
                                                win.set_catalog_loading(true);
                                            });
                                            // Instant render from cached shows first
                                            let cached_lib_shows: Vec<SeriesDto> = catalog
                                                .shows
                                                .iter()
                                                .filter(|s| s.library_id == lib.id)
                                                .cloned()
                                                .collect();
                                            if !cached_lib_shows.is_empty() {
                                                display_shows_fast(c, &weak, cached_lib_shows, &poster_cache, &shows_gen).await;
                                            }
                                            if let Ok(resp) = c.list_shows(Some(&lib.id), None).await {
                                                display_shows_fast(c, &weak, resp.series, &poster_cache, &shows_gen).await;
                                            } else {
                                                let _ = weak.upgrade_in_event_loop(|win| win.set_catalog_loading(false));
                                            }
                                            continue;
                                        }
                                    }

                                    let _ = weak.upgrade_in_event_loop(|win| {
                                        win.set_active_library_is_shows(false);
                                        win.set_catalog_loading(true);
                                    });

                                    let is_search = search.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false);

                                    // 1. Instant 0ms render from in-memory catalog cache when not searching
                                    if !is_search {
                                        let cached_items: Vec<MediaItemDto> = if let Some(ref lib_id) = library_id {
                                            let mut list: Vec<MediaItemDto> = catalog
                                                .all_items
                                                .iter()
                                                .filter(|i| &i.library_id == lib_id)
                                                .filter(|i| !unwatched_only || !i.played)
                                                .cloned()
                                                .collect();
                                            list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                                            list
                                        } else {
                                            // "Semua Pustaka": show all pure movies (never buried by TV episodes!)
                                            catalog
                                                .pure_movies()
                                                .into_iter()
                                                .filter(|i| !unwatched_only || !i.played)
                                                .collect()
                                        };
                                        if !cached_items.is_empty() {
                                            display_items_fast(c, &weak, cached_items, &poster_cache, &items_gen).await;
                                        }
                                    }

                                    // 2. Fetch fresh items from server
                                    match c.list_items(library_id.as_deref(), search.as_deref()).await {
                                        Ok(resp) => {
                                            let show_libs = catalog.show_library_ids();
                                            let mut filtered: Vec<MediaItemDto> = if is_search || library_id.is_some() {
                                                // Inside a specific Movie library or Search: keep ALL items from that library
                                                resp.items
                                                    .into_iter()
                                                    .filter(|i| !unwatched_only || !i.played)
                                                    .collect()
                                            } else {
                                                // "Semua Pustaka": keep pure movies (exclude show libraries & episodes)
                                                let mut pure: Vec<MediaItemDto> = resp
                                                    .items
                                                    .iter()
                                                    .filter(|i| !show_libs.contains(i.library_id.as_str()) && i.series_id.is_none())
                                                    .filter(|i| !unwatched_only || !i.played)
                                                    .cloned()
                                                    .collect();
                                                if pure.is_empty() {
                                                    pure = resp
                                                        .items
                                                        .into_iter()
                                                        .filter(|i| !show_libs.contains(i.library_id.as_str()))
                                                        .filter(|i| !unwatched_only || !i.played)
                                                        .collect();
                                                }
                                                pure
                                            };
                                            filtered.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                                            display_items_fast(c, &weak, filtered, &poster_cache, &items_gen).await;
                                        }
                                        Err(e) => {
                                            let msg = format!("Gagal memuat daftar pustaka: {e}");
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_catalog_loading(false);
                                                win.set_status_message(msg.into());
                                            });
                                        }
                                    }
                                }
                            }
                            WorkerCmd::LoadShows => {
                                if let Some(c) = &client {
                                    let _ = weak.upgrade_in_event_loop(|win| {
                                        win.set_view_mode("shows".into());
                                    });
                                    if !catalog.shows.is_empty() {
                                        display_shows_fast(c, &weak, catalog.shows.clone(), &poster_cache, &shows_gen).await;
                                    }
                                    match c.list_shows(None, None).await {
                                        Ok(resp) => {
                                            catalog.shows = resp.series.clone();
                                            display_shows_fast(c, &weak, resp.series, &poster_cache, &shows_gen).await;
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
                            WorkerCmd::OpenIptv { library_id } => {
                                if let Some(c) = &client {
                                    if iptv_state.library_id != library_id {
                                        iptv_state.library_id = library_id;
                                        iptv_state.country.clear();
                                        iptv_state.category.clear();
                                    }
                                    let _ = weak.upgrade_in_event_loop(|win| {
                                        win.set_view_mode("iptv".into());
                                        win.set_status_message("".into());
                                    });
                                    load_iptv_channels(c, &weak, &catalog.libraries, &mut iptv_state, false).await;
                                }
                            }
                            WorkerCmd::IptvSearch(q) => {
                                if let Some(c) = &client {
                                    iptv_state.search = q;
                                    load_iptv_channels(c, &weak, &catalog.libraries, &mut iptv_state, false).await;
                                }
                            }
                            WorkerCmd::IptvSelectCountry(country) => {
                                if let Some(c) = &client {
                                    iptv_state.country = country;
                                    load_iptv_channels(c, &weak, &catalog.libraries, &mut iptv_state, false).await;
                                }
                            }
                            WorkerCmd::IptvSelectCategory(category) => {
                                if let Some(c) = &client {
                                    iptv_state.category = category;
                                    load_iptv_channels(c, &weak, &catalog.libraries, &mut iptv_state, false).await;
                                }
                            }
                            WorkerCmd::IptvToggleOnlineOnly => {
                                if let Some(c) = &client {
                                    iptv_state.online_only = !iptv_state.online_only;
                                    if iptv_state.online_only {
                                        iptv_state.hide_offline = false;
                                    }
                                    load_iptv_channels(c, &weak, &catalog.libraries, &mut iptv_state, false).await;
                                }
                            }
                            WorkerCmd::IptvToggleHideOffline => {
                                if let Some(c) = &client {
                                    iptv_state.hide_offline = !iptv_state.hide_offline;
                                    if iptv_state.hide_offline {
                                        iptv_state.online_only = false;
                                    }
                                    load_iptv_channels(c, &weak, &catalog.libraries, &mut iptv_state, false).await;
                                }
                            }
                            WorkerCmd::IptvLoadMore => {
                                if let Some(c) = &client {
                                    load_iptv_channels(c, &weak, &catalog.libraries, &mut iptv_state, true).await;
                                }
                            }
                            WorkerCmd::IptvCheckStatus => {
                                if let Some(c) = &client {
                                    let _ = weak.upgrade_in_event_loop(|win| {
                                        win.set_iptv_checking(true);
                                        win.set_status_message("Mengecek status online/offline channel IPTV (maks. 200 channel)...".into());
                                    });
                                    match c
                                        .check_iptv_status(
                                            iptv_state.library_id.as_deref(),
                                            if iptv_state.country.is_empty() { None } else { Some(iptv_state.country.as_str()) },
                                            if iptv_state.category.is_empty() { None } else { Some(iptv_state.category.as_str()) },
                                            if iptv_state.search.trim().is_empty() { None } else { Some(iptv_state.search.trim()) },
                                            200,
                                        )
                                        .await
                                    {
                                        Ok(rep) => {
                                            load_iptv_channels(c, &weak, &catalog.libraries, &mut iptv_state, false).await;
                                            let msg = format!(
                                                "Cek status selesai: {} online, {} offline (dari {} channel).",
                                                rep.online, rep.offline, rep.checked
                                            );
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_iptv_checking(false);
                                                win.set_status_message(msg.into());
                                            });
                                        }
                                        Err(e) => {
                                            let msg = format!("Gagal cek status IPTV: {e}");
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_iptv_checking(false);
                                                win.set_status_message(msg.into());
                                            });
                                        }
                                    }
                                }
                            }
                            WorkerCmd::IptvScanActive => {
                                if let Some(c) = &client {
                                    let target_lib = iptv_state
                                        .library_id
                                        .as_deref()
                                        .and_then(|id| catalog.libraries.iter().find(|l| l.id == id))
                                        .or_else(|| catalog.libraries.iter().find(|l| l.kind.as_str().eq_ignore_ascii_case("iptv")))
                                        .cloned();
                                    if let Some(lib) = target_lib {
                                        let scanning_msg = format!("Memperbarui daftar channel {}...", lib.name);
                                        let _ = weak.upgrade_in_event_loop(move |win| {
                                            win.set_status_message(scanning_msg.into());
                                        });
                                        match c.scan_library(&lib.id).await {
                                            Ok(rep) => {
                                                refresh_catalog_cache(
                                                    c,
                                                    &weak,
                                                    &mut catalog,
                                                    &poster_cache,
                                                    &items_gen,
                                                    &shows_gen,
                                                    &hero_gen,
                                                    false,
                                                ).await;
                                                load_iptv_channels(c, &weak, &catalog.libraries, &mut iptv_state, false).await;
                                                let msg = format!("{} diperbarui: {} channel.", lib.name, rep.scanned_files);
                                                let _ = weak.upgrade_in_event_loop(move |win| {
                                                    win.set_status_message(msg.into());
                                                });
                                            }
                                            Err(e) => {
                                                let msg = format!("Gagal update IPTV: {e}");
                                                let _ = weak.upgrade_in_event_loop(move |win| {
                                                    win.set_status_message(msg.into());
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                            WorkerCmd::PlayIptvChannel { channel_id } => {
                                if let Some(c) = &client {
                                    if let Some(ch) = iptv_state.channels.iter().find(|x| x.id == channel_id).cloned() {
                                        active_pipeline = None;
                                        let st = NativePlayerState::start_live(&ch, ch.stream_url.clone());
                                        let cfg = MpvLaunchConfig {
                                            title: ch.name.clone(),
                                            stream_url: ch.stream_url.clone(),
                                            fallback_stream_url: Some(c.iptv_proxy_stream_url(&ch.id)),
                                            start_secs: 0.0,
                                            is_live: true,
                                            http_headers: st.live_headers.clone(),
                                            initial_subtitle_url: None,
                                        };
                                        active_pipeline = Some(spawn_mpv_player(
                                            weak.clone(),
                                            cfg,
                                            player_ev_tx.clone(),
                                        ));
                                        active_player = Some(st);
                                        push_player_ui(&weak, active_player.as_ref());
                                    }
                                }
                            }
                            WorkerCmd::OpenItemDetail { item_id } => {
                                if let Some(c) = &client {
                                    match c.get_item(&item_id).await {
                                        Ok(item) => {
                                            if let Some(ref url) = item.poster_url {
                                                let missing = !poster_cache.read().await.contains_key(url);
                                                if missing {
                                                    if let Ok(bytes) = c.fetch_bytes(url).await {
                                                        poster_cache.write().await.insert(url.clone(), bytes);
                                                    }
                                                }
                                            }
                                            let payload = {
                                                let r = poster_cache.read().await;
                                                build_media_payload_sync(&item, &r)
                                            };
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
                                            let payload = {
                                                let r = poster_cache.read().await;
                                                build_media_payload_sync(&updated, &r)
                                            };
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
                                            display_items_fast(c, &weak, first_eps, &poster_cache, &items_gen).await;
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
                                        let eps = season.episodes.clone();
                                        let _ = weak.upgrade_in_event_loop(move |win| {
                                            win.set_active_season_number(season_number);
                                        });
                                        display_items_fast(c, &weak, eps, &poster_cache, &items_gen).await;
                                    }
                                }
                            }
                            WorkerCmd::RefreshSeriesPoster { series_id } => {
                                if let Some(c) = &client {
                                    match c.refresh_show_artwork(&series_id).await {
                                        Ok(res) => {
                                            poster_cache.write().await.retain(|k, _| !k.contains(&series_id));
                                            let msg = format!("Poster diperbarui ({})", res.source);
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_status_message(msg.into());
                                            });
                                            if let Ok(shows) = c.list_shows(None, None).await {
                                                catalog.shows = shows.series.clone();
                                                display_shows_fast(c, &weak, shows.series, &poster_cache, &shows_gen).await;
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
                                            poster_cache.write().await.retain(|k, _| !k.contains(&item_id));
                                            let msg = format!("Poster diperbarui ({})", res.source);
                                            if let Ok(updated) = c.get_item(&item_id).await {
                                                if let Some(ref url) = updated.poster_url {
                                                    if let Ok(bytes) = c.fetch_bytes(url).await {
                                                        poster_cache.write().await.insert(url.clone(), bytes);
                                                    }
                                                }
                                                let payload = {
                                                    let r = poster_cache.read().await;
                                                    build_media_payload_sync(&updated, &r)
                                                };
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
                                            refresh_catalog_cache(
                                                c,
                                                &weak,
                                                &mut catalog,
                                                &poster_cache,
                                                &items_gen,
                                                &shows_gen,
                                                &hero_gen,
                                                false,
                                            ).await;
                                            let _ = weak.upgrade_in_event_loop(move |win| {
                                                win.set_status_message(msg.into());
                                            });
                                            if let Ok(items_resp) = c.list_items(Some(&library_id), None).await {
                                                display_items_fast(c, &weak, items_resp.items, &poster_cache, &items_gen).await;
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
                            WorkerCmd::PlayItem { item_id, resume } => {
                                if let Some(c) = &client {
                                    match c.get_playback_info(&item_id).await {
                                        Ok(info) => {
                                            active_pipeline = None;
                                            let st = NativePlayerState::start(info, resume, transcoding_enabled);
                                            let cfg = MpvLaunchConfig {
                                                title: st.playback.item.title.clone(),
                                                stream_url: st.active_stream_url().to_string(),
                                                fallback_stream_url: None,
                                                start_secs: st.position_secs,
                                                is_live: false,
                                                http_headers: Vec::new(),
                                                initial_subtitle_url: st.active_subtitle_url(),
                                            };
                                            active_pipeline = Some(spawn_mpv_player(
                                                weak.clone(),
                                                cfg,
                                                player_ev_tx.clone(),
                                            ));
                                            active_player = Some(st);
                                            push_player_ui(&weak, active_player.as_ref());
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
                                    push_player_ui(&weak, Some(st));
                                }
                            }
                            WorkerCmd::ToggleStreamMode => {
                                if let Some(st) = &mut active_player {
                                    if !st.is_live && transcoding_enabled {
                                        st.toggle_mode();
                                        active_pipeline = None;
                                        let cfg = MpvLaunchConfig {
                                            title: st.playback.item.title.clone(),
                                            stream_url: st.active_stream_url().to_string(),
                                            fallback_stream_url: None,
                                            start_secs: st.position_secs,
                                            is_live: false,
                                            http_headers: Vec::new(),
                                            initial_subtitle_url: st.active_subtitle_url(),
                                        };
                                        active_pipeline = Some(spawn_mpv_player(
                                            weak.clone(),
                                            cfg,
                                            player_ev_tx.clone(),
                                        ));
                                        push_player_ui(&weak, Some(st));
                                    }
                                }
                            }
                            WorkerCmd::CycleSubtitle => {
                                if let (Some(c), Some(st)) = (&client, &mut active_player) {
                                    if !st.is_live {
                                        st.cycle_subtitle();
                                        let pref = st.preferred_subtitle_value();
                                        let _ = c
                                            .set_subtitle_preference(
                                                &st.playback.item.id,
                                                pref.as_deref(),
                                            )
                                            .await;
                                        if let Some(pipe) = &active_pipeline {
                                            pipe.set_external_subtitle(st.active_subtitle_url());
                                        }
                                        push_player_ui(&weak, Some(st));
                                    }
                                }
                            }
                            WorkerCmd::AdjustSubtitleDelay(delta) => {
                                if let Some(st) = &mut active_player {
                                    if !st.is_live {
                                        let next = st.adjust_subtitle_delay(delta);
                                        if let Some(pipe) = &active_pipeline {
                                            pipe.set_subtitle_delay(next);
                                        }
                                        push_player_ui(&weak, Some(st));
                                    }
                                }
                            }
                            WorkerCmd::ResetSubtitleDelay => {
                                if let Some(st) = &mut active_player {
                                    if !st.is_live {
                                        let next = st.reset_subtitle_delay();
                                        if let Some(pipe) = &active_pipeline {
                                            pipe.set_subtitle_delay(next);
                                        }
                                        push_player_ui(&weak, Some(st));
                                    }
                                }
                            }
                            WorkerCmd::SeekRatio(ratio) => {
                                if let Some(st) = &mut active_player {
                                    let dur = st.duration_secs();
                                    if !st.is_live && dur > 0.0 {
                                        st.position_secs = dur * f64::from(ratio.clamp(0.0, 1.0));
                                        if let Some(pipe) = &active_pipeline {
                                            pipe.seek(st.position_secs);
                                        }
                                    }
                                    push_player_ui(&weak, Some(st));
                                }
                            }
                            WorkerCmd::StopPlayback => {
                                active_pipeline = None;
                                if let (Some(c), Some(st)) = (&client, active_player.take()) {
                                    if !st.is_live {
                                        let _ = c.report_progress(&PlaybackProgressRequest {
                                            item_id: st.playback.item.id,
                                            position_secs: st.position_secs,
                                            is_paused: true,
                                            played: None,
                                        }).await;
                                    }
                                }
                                push_player_ui(&weak, None);
                            }
                        }
                    }
                    _ = tick.tick() => {
                        if let Some(st) = &mut active_player {
                            if st.is_playing && !st.is_live {
                                ticks_since_sync += 1;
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
        app.on_request_refresh(move || {
            let _ = tx.send(WorkerCmd::RefreshAll);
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
                    win.set_active_library_is_shows(false);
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
        app.on_select_iptv_view(move |lib_id| {
            let id_str: String = lib_id.into();
            let _ = tx.send(WorkerCmd::OpenIptv {
                library_id: if id_str.is_empty() { None } else { Some(id_str) },
            });
        });
    }
    {
        let tx = tx.clone();
        app.on_iptv_search_changed(move |q| {
            let _ = tx.send(WorkerCmd::IptvSearch(q.into()));
        });
    }
    {
        let tx = tx.clone();
        app.on_select_iptv_country(move |c| {
            let _ = tx.send(WorkerCmd::IptvSelectCountry(c.into()));
        });
    }
    {
        let tx = tx.clone();
        app.on_select_iptv_category(move |cat| {
            let _ = tx.send(WorkerCmd::IptvSelectCategory(cat.into()));
        });
    }
    {
        let tx = tx.clone();
        app.on_toggle_iptv_online_only(move || {
            let _ = tx.send(WorkerCmd::IptvToggleOnlineOnly);
        });
    }
    {
        let tx = tx.clone();
        app.on_toggle_iptv_hide_offline(move || {
            let _ = tx.send(WorkerCmd::IptvToggleHideOffline);
        });
    }
    {
        let tx = tx.clone();
        app.on_iptv_load_more(move || {
            let _ = tx.send(WorkerCmd::IptvLoadMore);
        });
    }
    {
        let tx = tx.clone();
        app.on_iptv_check_status(move || {
            let _ = tx.send(WorkerCmd::IptvCheckStatus);
        });
    }
    {
        let tx = tx.clone();
        app.on_iptv_scan_active(move || {
            let _ = tx.send(WorkerCmd::IptvScanActive);
        });
    }
    {
        let tx = tx.clone();
        app.on_play_iptv_channel(move |channel_id| {
            let _ = tx.send(WorkerCmd::PlayIptvChannel {
                channel_id: channel_id.into(),
            });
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
        app.on_adjust_subtitle_delay(move |delta| {
            let _ = tx.send(WorkerCmd::AdjustSubtitleDelay(f64::from(delta)));
        });
    }
    {
        let tx = tx.clone();
        app.on_reset_subtitle_delay(move || {
            let _ = tx.send(WorkerCmd::ResetSubtitleDelay);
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
