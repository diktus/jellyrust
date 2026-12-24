import { invoke } from "@tauri-apps/api/core";

export interface UserDto {
  id: string;
  username: string;
  is_admin: boolean;
  created_at: string;
}

export interface AuthResponse {
  user: UserDto;
  access_token: string;
  token_type: string;
  server_id: string;
}

export interface LibraryDto {
  id: string;
  name: string;
  path: string;
  kind: "movies" | "shows" | "music" | "mixed";
  item_count: number;
  created_at: string;
}

export interface ScanReport {
  library_id: string;
  scanned_files: number;
  added_items: number;
  updated_items: number;
  subtitles_indexed: number;
  series_indexed: number;
  artwork_fetched: number;
}

export interface SubtitleTrackDto {
  id: string;
  item_id: string;
  language: string;
  title: string;
  format: string;
  is_external: boolean;
  stream_index: number | null;
}

export interface MediaItemDto {
  id: string;
  library_id: string;
  title: string;
  kind: "video" | "audio";
  container: string;
  size_bytes: number;
  duration_secs: number | null;
  width: number | null;
  height: number | null;
  video_codec: string | null;
  audio_codec: string | null;
  bitrate: number | null;
  subtitles: SubtitleTrackDto[];
  playback_position_secs: number;
  played: boolean;
  updated_at: string;
  series_id: string | null;
  series_name: string | null;
  season_number: number | null;
  episode_number: number | null;
  episode_title: string | null;
  overview: string | null;
  has_poster: boolean;
  poster_url: string | null;
}

export interface ItemsResponse {
  items: MediaItemDto[];
  total_record_count: number;
}

export interface SeriesDto {
  id: string;
  library_id: string;
  name: string;
  overview: string | null;
  has_poster: boolean;
  poster_url: string | null;
  season_count: number;
  episode_count: number;
  updated_at: string;
}

export interface SeriesListResponse {
  series: SeriesDto[];
  total_record_count: number;
}

export interface SeasonDto {
  series_id: string;
  series_name: string;
  season_number: number;
  name: string;
  episode_count: number;
  poster_url: string | null;
  episodes: MediaItemDto[];
}

export interface SeriesDetailDto {
  series: SeriesDto;
  seasons: SeasonDto[];
}

export interface ArtworkRefreshResult {
  target_id: string;
  source: string;
  poster_url: string | null;
  overview: string | null;
  cached_locally: boolean;
}

export interface SubtitleUrlDto {
  id: string;
  language: string;
  title: string;
  url: string;
}

export interface PlaybackInfoDto {
  item: MediaItemDto;
  direct_stream_url: string;
  hls_playlist_url: string;
  subtitle_urls: SubtitleUrlDto[];
  recommended_mode: "direct" | "hls";
}

/**
 * Pure Tauri v2 IPC bridge. All server requests flow through Rust (`src-tauri/src/commands.rs`)
 * using the shared `jellyrust-client` crate without browser-mode fetch fallbacks.
 */
export const tauriApi = {
  login(serverUrl: string, username: string, password: string): Promise<AuthResponse> {
    return invoke("login_user", { serverUrl, username, password });
  },
  register(serverUrl: string, username: string, password: string): Promise<AuthResponse> {
    return invoke("register_user", { serverUrl, username, password });
  },
  logout(): Promise<void> {
    return invoke("logout_user");
  },
  listLibraries(): Promise<LibraryDto[]> {
    return invoke("list_libraries");
  },
  createLibrary(name: string, path: string, kind: string): Promise<LibraryDto> {
    return invoke("create_library", { name, path, kind });
  },
  scanLibrary(libraryId: string): Promise<ScanReport> {
    return invoke("scan_library", { libraryId });
  },
  listItems(libraryId: string | null, search: string | null): Promise<ItemsResponse> {
    return invoke("list_items", { libraryId, search });
  },
  getResumeItems(): Promise<ItemsResponse> {
    return invoke("get_resume_items");
  },
  listShows(libraryId: string | null, search: string | null): Promise<SeriesListResponse> {
    return invoke("list_shows", { libraryId, search });
  },
  getShowDetail(seriesId: string): Promise<SeriesDetailDto> {
    return invoke("get_show_detail", { seriesId });
  },
  refreshItemArtwork(itemId: string): Promise<ArtworkRefreshResult> {
    return invoke("refresh_item_artwork", { itemId });
  },
  refreshShowArtwork(seriesId: string): Promise<ArtworkRefreshResult> {
    return invoke("refresh_show_artwork", { seriesId });
  },
  getPlaybackInfo(itemId: string): Promise<PlaybackInfoDto> {
    return invoke("get_playback_info", { itemId });
  },
  reportProgress(
    itemId: string,
    positionSecs: number,
    isPaused: boolean,
    played?: boolean
  ): Promise<void> {
    return invoke("report_progress", {
      itemId,
      positionSecs,
      isPaused,
      played: played ?? null,
    });
  },
};
