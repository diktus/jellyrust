use std::path::{Path, PathBuf};

use reqwest::Client;
use serde::Deserialize;
use tokio::process::Command;

use crate::scanner::episode::clean_search_title;

#[derive(Debug, Clone)]
pub struct FetchedArtwork {
    pub source: String,
    pub local_path: Option<PathBuf>,
    pub remote_url: Option<String>,
    pub overview: Option<String>,
}

/// Extracts thumbnails and metadata from free public sources (TVMaze, iTunes Search),
/// optional TMDB (when `JELLYRUST_TMDB_API_KEY` is provided), local sidecar posters,
/// or FFmpeg video frame snapshots, caching downloaded images locally on disk.
#[derive(Clone)]
pub struct PublicArtworkFetcher {
    http: Client,
    cache_dir: PathBuf,
    ffmpeg_bin: String,
    tmdb_api_key: Option<String>,
    enabled: bool,
    allow_ffmpeg_frames: bool,
}

#[derive(Debug, Deserialize)]
struct TvMazeShow {
    summary: Option<String>,
    image: Option<TvMazeImage>,
    #[serde(rename = "_embedded")]
    embedded: Option<TvMazeEmbedded>,
}

#[derive(Debug, Deserialize)]
struct TvMazeImage {
    medium: Option<String>,
    original: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TvMazeEmbedded {
    #[serde(default)]
    episodes: Vec<TvMazeEpisode>,
}

#[derive(Debug, Deserialize)]
struct TvMazeEpisode {
    season: Option<i32>,
    number: Option<i32>,
    summary: Option<String>,
    image: Option<TvMazeImage>,
}

#[derive(Debug, Deserialize)]
struct ITunesSearchResponse {
    #[serde(default)]
    results: Vec<ITunesResult>,
}

#[derive(Debug, Deserialize)]
struct ITunesResult {
    #[serde(rename = "artworkUrl100")]
    artwork_url_100: Option<String>,
    #[serde(rename = "longDescription")]
    long_description: Option<String>,
    #[serde(rename = "shortDescription")]
    short_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TmdbSearchResponse {
    #[serde(default)]
    results: Vec<TmdbResult>,
}

#[derive(Debug, Deserialize)]
struct TmdbResult {
    poster_path: Option<String>,
    overview: Option<String>,
}

pub fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn upscale_itunes_artwork(url: &str) -> String {
    url.replace("100x100bb", "600x600bb")
        .replace("100x100-75", "600x600bb")
}

pub fn find_local_sidecar_poster(media_path: &Path) -> Option<PathBuf> {
    let parent = media_path.parent()?;
    let stem = media_path.file_stem()?.to_str()?;

    let candidates = [
        format!("{stem}.jpg"),
        format!("{stem}.jpeg"),
        format!("{stem}.png"),
        format!("{stem}.webp"),
        format!("{stem}-thumb.jpg"),
        format!("{stem}-poster.jpg"),
        "poster.jpg".into(),
        "poster.png".into(),
        "folder.jpg".into(),
        "cover.jpg".into(),
    ];

    for name in candidates {
        let p = parent.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn find_series_folder_poster(media_path: &Path) -> Option<PathBuf> {
    let parent = media_path.parent()?;
    let dirs = [Some(parent), parent.parent()];
    for dir in dirs.into_iter().flatten() {
        for name in ["poster.jpg", "poster.png", "folder.jpg", "show.jpg"] {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

const MAX_ARTWORK_BYTES: usize = 2 * 1024 * 1024;

impl PublicArtworkFetcher {
    pub fn new(
        cache_dir: PathBuf,
        ffmpeg_bin: String,
        tmdb_api_key: Option<String>,
        enabled: bool,
        allow_ffmpeg_frames: bool,
    ) -> Self {
        let http = Client::builder()
            .timeout(std::time::Duration::from_secs(8))
            .user_agent("JellyRust/0.1 (Native Rust Media Server)")
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            http,
            cache_dir,
            ffmpeg_bin,
            tmdb_api_key,
            enabled,
            allow_ffmpeg_frames,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub async fn save_bytes_to_cache(
        &self,
        cache_key: &str,
        bytes: &[u8],
        content_type: &str,
    ) -> Option<PathBuf> {
        if bytes.is_empty() || bytes.len() > MAX_ARTWORK_BYTES {
            return None;
        }
        tokio::fs::create_dir_all(&self.cache_dir).await.ok()?;
        let ext = if content_type.contains("png") {
            "png"
        } else if content_type.contains("webp") {
            "webp"
        } else {
            "jpg"
        };
        let target = self.cache_dir.join(format!("{cache_key}.{ext}"));
        tokio::fs::write(&target, bytes).await.ok()?;
        Some(target)
    }

    pub async fn download_to_cache(&self, cache_key: &str, url: &str) -> Option<PathBuf> {
        tokio::fs::create_dir_all(&self.cache_dir).await.ok()?;
        let resp = self.http.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        if let Some(len) = resp.content_length() {
            if len as usize > MAX_ARTWORK_BYTES {
                return None;
            }
        }
        let ext = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|ct| {
                if ct.contains("png") {
                    "png"
                } else if ct.contains("webp") {
                    "webp"
                } else {
                    "jpg"
                }
            })
            .unwrap_or("jpg");

        let bytes = resp.bytes().await.ok()?;
        if bytes.is_empty() || bytes.len() > MAX_ARTWORK_BYTES {
            return None;
        }
        let dest = self.cache_dir.join(format!("{cache_key}.{ext}"));
        tokio::fs::write(&dest, &bytes).await.ok()?;
        Some(dest)
    }

    /// Extracts a single video frame snapshot via `ffmpeg` when available.
    pub async fn extract_ffmpeg_thumbnail(
        &self,
        cache_key: &str,
        media_path: &Path,
        duration_secs: Option<f64>,
    ) -> Option<PathBuf> {
        tokio::fs::create_dir_all(&self.cache_dir).await.ok()?;
        let dest = self.cache_dir.join(format!("{cache_key}.jpg"));
        let seek_secs = duration_secs
            .map(|d| (d * 0.10).clamp(1.0, 60.0))
            .unwrap_or(5.0);
        let seek_arg = format!("{seek_secs:.1}");

        let status = Command::new(&self.ffmpeg_bin)
            .args(["-y", "-v", "error", "-ss", &seek_arg, "-i"])
            .arg(media_path)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale='min(640,iw)':-1",
                "-q:v",
                "3",
            ])
            .arg(&dest)
            .status()
            .await
            .ok()?;

        if status.success() && tokio::fs::try_exists(&dest).await.unwrap_or(false) {
            Some(dest)
        } else {
            None
        }
    }

    async fn query_tvmaze(
        &self,
        series_name: &str,
        season: Option<i32>,
        episode: Option<i32>,
    ) -> Option<(String, Option<String>)> {
        let resp = self
            .http
            .get("https://api.tvmaze.com/singlesearch/shows")
            .query(&[("q", series_name), ("embed", "episodes")])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let show: TvMazeShow = resp.json().await.ok()?;

        // If requesting a specific episode, prefer the episode's own still image.
        if let (Some(s), Some(e), Some(emb)) = (season, episode, &show.embedded) {
            if let Some(ep) = emb
                .episodes
                .iter()
                .find(|ep| ep.season == Some(s) && ep.number == Some(e))
            {
                let img = ep
                    .image
                    .as_ref()
                    .and_then(|i| i.original.clone().or_else(|| i.medium.clone()))
                    .or_else(|| {
                        show.image
                            .as_ref()
                            .and_then(|i| i.original.clone().or_else(|| i.medium.clone()))
                    });
                let overview = ep
                    .summary
                    .as_deref()
                    .or(show.summary.as_deref())
                    .map(strip_html_tags)
                    .filter(|t| !t.is_empty());
                if let Some(url) = img {
                    return Some((url, overview));
                }
            }
        }

        let poster = show
            .image
            .and_then(|i| i.original.or(i.medium))?;
        let overview = show
            .summary
            .as_deref()
            .map(strip_html_tags)
            .filter(|t| !t.is_empty());
        Some((poster, overview))
    }

    async fn query_itunes_movie(&self, query: &str) -> Option<(String, Option<String>)> {
        let resp = self
            .http
            .get("https://itunes.apple.com/search")
            .query(&[("term", query), ("media", "movie"), ("limit", "1")])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let parsed: ITunesSearchResponse = resp.json().await.ok()?;
        let first = parsed.results.into_iter().next()?;
        let poster = upscale_itunes_artwork(&first.artwork_url_100?);
        let overview = first
            .long_description
            .or(first.short_description)
            .filter(|t| !t.trim().is_empty());
        Some((poster, overview))
    }

    async fn query_tmdb(&self, query: &str, is_tv: bool) -> Option<(String, Option<String>)> {
        let api_key = self.tmdb_api_key.as_deref()?;
        let endpoint = if is_tv {
            "https://api.themoviedb.org/3/search/tv"
        } else {
            "https://api.themoviedb.org/3/search/movie"
        };
        let resp = self
            .http
            .get(endpoint)
            .query(&[("api_key", api_key), ("query", query)])
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let parsed: TmdbSearchResponse = resp.json().await.ok()?;
        let first = parsed.results.into_iter().next()?;
        let poster_path = first.poster_path?;
        Some((
            format!("https://image.tmdb.org/t/p/w780{poster_path}"),
            first.overview.filter(|t| !t.trim().is_empty()),
        ))
    }

    /// Fetches artwork for a TV Series from local folder poster, optional TMDB, or public TVMaze API.
    pub async fn fetch_for_series(
        &self,
        series_id: &str,
        series_name: &str,
        sample_media_path: Option<&Path>,
    ) -> Option<FetchedArtwork> {
        if let Some(local) = sample_media_path.and_then(find_series_folder_poster) {
            return Some(FetchedArtwork {
                source: "local-sidecar".into(),
                local_path: Some(local),
                remote_url: None,
                overview: None,
            });
        }

        if !self.enabled {
            return None;
        }

        let query = clean_search_title(series_name);
        if query.is_empty() {
            return None;
        }

        // 1. Optional TMDB if configured
        if let Some((url, overview)) = self.query_tmdb(&query, true).await {
            let local_path = self.download_to_cache(&format!("series_{series_id}"), &url).await;
            return Some(FetchedArtwork {
                source: "tmdb".into(),
                local_path,
                remote_url: Some(url),
                overview,
            });
        }

        // 2. Public TVMaze API (no API key required)
        if let Some((url, overview)) = self.query_tvmaze(&query, None, None).await {
            let local_path = self.download_to_cache(&format!("series_{series_id}"), &url).await;
            return Some(FetchedArtwork {
                source: "tvmaze".into(),
                local_path,
                remote_url: Some(url),
                overview,
            });
        }

        None
    }

    /// Fetches artwork for a MediaItem (Movie or TV Episode) from:
    /// 1) Local sidecar poster
    /// 2) Optional TMDB
    /// 3) Public TVMaze (for episodes) or Public iTunes Search (for movies)
    /// 4) FFmpeg frame extraction fallback
    pub async fn fetch_for_item(
        &self,
        item_id: &str,
        title: &str,
        media_path: &Path,
        duration_secs: Option<f64>,
        series_name: Option<&str>,
        season_number: Option<i32>,
        episode_number: Option<i32>,
    ) -> Option<FetchedArtwork> {
        if let Some(local) = find_local_sidecar_poster(media_path) {
            return Some(FetchedArtwork {
                source: "local-sidecar".into(),
                local_path: Some(local),
                remote_url: None,
                overview: None,
            });
        }

        if self.enabled {
            let cache_key = format!("item_{item_id}");

            // TV Episode -> TVMaze (episode still) -> TMDB
            if let Some(series) = series_name {
                let query = clean_search_title(series);
                if let Some((url, overview)) =
                    self.query_tvmaze(&query, season_number, episode_number).await
                {
                    let local_path = self.download_to_cache(&cache_key, &url).await;
                    return Some(FetchedArtwork {
                        source: "tvmaze".into(),
                        local_path,
                        remote_url: Some(url),
                        overview,
                    });
                }
            } else {
                // Movie / standalone video -> Optional TMDB -> Public iTunes Search API
                let query = clean_search_title(title);
                if !query.is_empty() {
                    if let Some((url, overview)) = self.query_tmdb(&query, false).await {
                        let local_path = self.download_to_cache(&cache_key, &url).await;
                        return Some(FetchedArtwork {
                            source: "tmdb".into(),
                            local_path,
                            remote_url: Some(url),
                            overview,
                        });
                    }
                    if let Some((url, overview)) = self.query_itunes_movie(&query).await {
                        let local_path = self.download_to_cache(&cache_key, &url).await;
                        return Some(FetchedArtwork {
                            source: "itunes".into(),
                            local_path,
                            remote_url: Some(url),
                            overview,
                        });
                    }
                }
            }
        }

        // Local FFmpeg frame extraction fallback (skipped when transcoding/FFmpeg is disabled on low-RAM STB)
        if self.allow_ffmpeg_frames {
            if let Some(frame_path) = self
                .extract_ffmpeg_thumbnail(&format!("item_{item_id}"), media_path, duration_secs)
                .await
            {
                return Some(FetchedArtwork {
                    source: "ffmpeg-frame".into(),
                    local_path: Some(frame_path),
                    remote_url: None,
                    overview: None,
                });
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::{strip_html_tags, upscale_itunes_artwork};

    #[test]
    fn strips_tvmaze_html_summary_cleanly() {
        let html = "<p><b>Breaking Bad</b> follows a chemistry teacher.</p>";
        assert_eq!(
            strip_html_tags(html),
            "Breaking Bad follows a chemistry teacher."
        );
    }

    #[test]
    fn upscales_itunes_thumbnail_resolution() {
        let url = "https://is1-ssl.mzstatic.com/image/thumb/Video/v4/100x100bb.jpg";
        assert_eq!(
            upscale_itunes_artwork(url),
            "https://is1-ssl.mzstatic.com/image/thumb/Video/v4/600x600bb.jpg"
        );
    }
}
