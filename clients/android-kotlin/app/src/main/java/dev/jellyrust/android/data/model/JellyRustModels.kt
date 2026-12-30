package dev.jellyrust.android.data.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
data class UserDto(
    val id: String,
    val username: String,
    @SerialName("is_admin") val isAdmin: Boolean,
    @SerialName("created_at") val createdAt: String,
)

@Serializable
data class AuthenticateRequest(
    val username: String,
    val password: String,
)

@Serializable
data class AuthResponse(
    val user: UserDto,
    @SerialName("access_token") val accessToken: String,
    @SerialName("token_type") val tokenType: String,
    @SerialName("server_id") val serverId: String,
)

@Serializable
data class LibraryDto(
    val id: String,
    val name: String,
    val path: String,
    val kind: String,
    @SerialName("item_count") val itemCount: Long,
    @SerialName("created_at") val createdAt: String,
)

@Serializable
data class SubtitleTrackDto(
    val id: String,
    @SerialName("item_id") val itemId: String,
    val language: String,
    val title: String,
    val format: String,
    @SerialName("is_external") val isExternal: Boolean,
    @SerialName("stream_index") val streamIndex: Int? = null,
)

@Serializable
data class MediaItemDto(
    val id: String,
    @SerialName("library_id") val libraryId: String,
    val title: String,
    val kind: String,
    val container: String,
    @SerialName("size_bytes") val sizeBytes: Long,
    @SerialName("duration_secs") val durationSecs: Double? = null,
    val width: Int? = null,
    val height: Int? = null,
    @SerialName("video_codec") val videoCodec: String? = null,
    @SerialName("audio_codec") val audioCodec: String? = null,
    val bitrate: Long? = null,
    val subtitles: List<SubtitleTrackDto> = emptyList(),
    @SerialName("playback_position_secs") val playbackPositionSecs: Double = 0.0,
    val played: Boolean = false,
    @SerialName("updated_at") val updatedAt: String,
    @SerialName("series_id") val seriesId: String? = null,
    @SerialName("series_name") val seriesName: String? = null,
    @SerialName("season_number") val seasonNumber: Int? = null,
    @SerialName("episode_number") val episodeNumber: Int? = null,
    @SerialName("episode_title") val episodeTitle: String? = null,
    val overview: String? = null,
    @SerialName("has_poster") val hasPoster: Boolean = false,
    @SerialName("poster_url") val posterUrl: String? = null,
    @SerialName("preferred_subtitle") val preferredSubtitle: String? = null,
)

@Serializable
data class ItemsResponse(
    val items: List<MediaItemDto>,
    @SerialName("total_record_count") val totalRecordCount: Int,
)

@Serializable
data class SeriesDto(
    val id: String,
    @SerialName("library_id") val libraryId: String,
    val name: String,
    val overview: String? = null,
    @SerialName("has_poster") val hasPoster: Boolean = false,
    @SerialName("poster_url") val posterUrl: String? = null,
    @SerialName("season_count") val seasonCount: Int = 0,
    @SerialName("episode_count") val episodeCount: Int = 0,
    @SerialName("updated_at") val updatedAt: String,
)

@Serializable
data class SeriesListResponse(
    val series: List<SeriesDto>,
    @SerialName("total_record_count") val totalRecordCount: Int,
)

@Serializable
data class SeasonDto(
    @SerialName("series_id") val seriesId: String,
    @SerialName("series_name") val seriesName: String,
    @SerialName("season_number") val seasonNumber: Int,
    val name: String,
    @SerialName("episode_count") val episodeCount: Int,
    @SerialName("poster_url") val posterUrl: String? = null,
    val episodes: List<MediaItemDto> = emptyList(),
)

@Serializable
data class SeriesDetailDto(
    val series: SeriesDto,
    val seasons: List<SeasonDto>,
)

@Serializable
data class ArtworkRefreshResult(
    @SerialName("target_id") val targetId: String,
    val source: String,
    @SerialName("poster_url") val posterUrl: String? = null,
    val overview: String? = null,
    @SerialName("cached_locally") val cachedLocally: Boolean = false,
)

@Serializable
data class PlaybackProgressRequest(
    @SerialName("item_id") val itemId: String,
    @SerialName("position_secs") val positionSecs: Double,
    @SerialName("is_paused") val isPaused: Boolean = false,
    val played: Boolean? = null,
)

@Serializable
data class PlaybackProgressDto(
    @SerialName("item_id") val itemId: String,
    @SerialName("user_id") val userId: String,
    @SerialName("position_secs") val positionSecs: Double,
    val played: Boolean,
    @SerialName("last_played_at") val lastPlayedAt: String,
)

@Serializable
data class PublicSystemInfoDto(
    val id: String,
    @SerialName("server_name") val serverName: String,
    val version: String,
    @SerialName("product_name") val productName: String = "JellyRust",
    @SerialName("transcoding_enabled") val transcodingEnabled: Boolean = false,
    @SerialName("ffmpeg_available") val ffmpegAvailable: Boolean = false,
    @SerialName("ffprobe_available") val ffprobeAvailable: Boolean = false,
)

@Serializable
data class ScanReportDto(
    @SerialName("library_id") val libraryId: String,
    @SerialName("scanned_files") val scannedFiles: Int = 0,
    @SerialName("added_items") val addedItems: Int = 0,
    @SerialName("updated_items") val updatedItems: Int = 0,
    @SerialName("series_indexed") val seriesIndexed: Int = 0,
    @SerialName("subtitles_indexed") val subtitlesIndexed: Int = 0,
    @SerialName("artwork_fetched") val artworkFetched: Int = 0,
)

@Serializable
data class UploadSubtitleRequest(
    val filename: String,
    val content: String,
    val language: String? = null,
    val title: String? = null,
)

@Serializable
data class SubtitlePreferenceRequest(
    @SerialName("preferred_subtitle") val preferredSubtitle: String? = null,
)

@Serializable
data class SubtitlePreferenceResponse(
    @SerialName("item_id") val itemId: String = "",
    @SerialName("preferred_subtitle") val preferredSubtitle: String? = null,
)

@Serializable
data class IptvCategoryDto(
    val name: String,
    val count: Long = 0,
)

@Serializable
data class IptvChannelDto(
    val id: String,
    @SerialName("library_id") val libraryId: String,
    val name: String,
    @SerialName("stream_url") val streamUrl: String,
    val category: String,
    @SerialName("logo_url") val logoUrl: String? = null,
    @SerialName("tvg_id") val tvgId: String? = null,
    val country: String? = null,
    val language: String? = null,
    @SerialName("http_referrer") val httpReferrer: String? = null,
    @SerialName("http_user_agent") val httpUserAgent: String? = null,
    val status: String? = null,
    @SerialName("last_checked_at") val lastCheckedAt: String? = null,
    @SerialName("now_playing") val nowPlaying: String? = null,
    @SerialName("updated_at") val updatedAt: String = "",
) {
    val isOnline: Boolean get() = status.equals("online", ignoreCase = true)
    val isOffline: Boolean get() = status.equals("offline", ignoreCase = true)

    fun liveHeaders(): Map<String, String> {
        val headers = LinkedHashMap<String, String>()
        val ref = httpReferrer?.trim().orEmpty()
        if (ref.isNotEmpty()) {
            headers["Referer"] = ref
            runCatching {
                val u = java.net.URI(ref)
                val scheme = u.scheme
                val host = u.host
                if (!scheme.isNullOrBlank() && !host.isNullOrBlank()) {
                    val portPart = if (u.port > 0) ":${u.port}" else ""
                    headers["Origin"] = "$scheme://$host$portPart"
                }
            }
        }
        val ua = httpUserAgent?.trim().orEmpty()
        if (ua.isNotEmpty()) {
            headers["User-Agent"] = ua
        }
        return headers
    }

    fun toLiveMediaItem(): MediaItemDto {
        val metaTag = listOfNotNull(
            category.takeIf { it.isNotBlank() },
            country?.takeIf { it.isNotBlank() },
            nowPlaying?.takeIf { it.isNotBlank() },
        ).joinToString(" · ")
        return MediaItemDto(
            id = "iptv-$id",
            libraryId = libraryId,
            title = name,
            kind = "video",
            container = "hls",
            sizeBytes = 0L,
            videoCodec = "LIVE TV",
            audioCodec = metaTag.ifEmpty { "IPTV" },
            overview = nowPlaying,
            updatedAt = updatedAt,
        )
    }
}

@Serializable
data class IptvChannelsResponse(
    val channels: List<IptvChannelDto> = emptyList(),
    @SerialName("total_count") val totalCount: Long = 0,
    val categories: List<IptvCategoryDto> = emptyList(),
    val countries: List<IptvCategoryDto> = emptyList(),
)

@Serializable
data class IptvStatusReportRequest(
    val status: String,
)

@Serializable
data class IptvHealthCheckRequest(
    @SerialName("library_id") val libraryId: String? = null,
    val country: String? = null,
    val category: String? = null,
    val search: String? = null,
    val limit: Int = 200,
)

@Serializable
data class IptvHealthCheckResponse(
    val checked: Int = 0,
    val online: Int = 0,
    val offline: Int = 0,
)

enum class StreamMode { DIRECT, HLS }

