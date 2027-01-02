package dev.jellyrust.android.player

import android.content.Context
import android.net.Uri
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.TrackGroup
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.StreamMode
import dev.jellyrust.android.data.repository.JellyRustRepository
import java.util.Locale

data class PlayerTrackOption(
    val id: String,
    val group: TrackGroup,
    val trackIndex: Int,
    val label: String,
    val detail: String,
    val isSelected: Boolean,
    val preferenceKey: String? = null,
)

/**
 * Wraps AndroidX Media3 ExoPlayer to play Direct Play (HTTP 206 Range) and FFmpeg HLS streams
 * with automatic WebVTT sidecar/embedded subtitles, interactive track switching, and resume seeking.
 */
class MediaPlayerManager(
    context: Context,
    private val repository: JellyRustRepository,
) {
    private val appContext = context.applicationContext
    val exoPlayer: ExoPlayer = ExoPlayer.Builder(context).build()

    private var loadedExternalSubIds: List<String> = emptyList()
    private var pendingPreferredSubtitle: String? = null
    private var preferredSubtitleApplied: Boolean = false

    fun loadItem(
        item: MediaItemDto,
        mode: StreamMode,
        startPositionSecs: Double = item.playbackPositionSecs,
        preferredSubtitleId: String? = null,
        subtitleOffsetSecs: Double = 0.0,
        preferredSubtitleKey: String? = null,
        playWhenReady: Boolean = true,
    ) {
        val streamUrl = repository.buildStreamUrl(item.id, mode)
        loadedExternalSubIds = item.subtitles.map { it.id }

        val effectivePref = preferredSubtitleKey
            ?: preferredSubtitleId?.let { "ext:$it" }
            ?: item.preferredSubtitle
        pendingPreferredSubtitle = effectivePref
        preferredSubtitleApplied = false

        val preferredExtId = effectivePref?.takeIf { it.startsWith("ext:") }?.removePrefix("ext:")

        val defaultSubIndex = when {
            effectivePref == "off" || effectivePref?.startsWith("emb:") == true -> -1
            preferredExtId != null -> item.subtitles.indexOfFirst { it.id == preferredExtId }
            else -> item.subtitles.indexOfFirst {
                it.language.equals("id", ignoreCase = true) || it.language.equals("ind", ignoreCase = true)
            }.takeIf { it >= 0 } ?: 0
        }

        val subtitleConfigs = item.subtitles.mapIndexed { idx, sub ->
            val builder = MediaItem.SubtitleConfiguration.Builder(
                Uri.parse(repository.buildSubtitleUrl(item.id, sub.id, subtitleOffsetSecs))
            )
                .setId(sub.id)
                .setMimeType(MimeTypes.TEXT_VTT)
                .setLanguage(sub.language.ifBlank { "und" })
                .setLabel(sub.title.ifBlank { sub.language.uppercase(Locale.ROOT) })
            if (idx == defaultSubIndex) {
                builder.setSelectionFlags(C.SELECTION_FLAG_DEFAULT)
            }
            builder.build()
        }

        val mediaItemBuilder = MediaItem.Builder()
            .setUri(streamUrl)
            .setSubtitleConfigurations(subtitleConfigs)

        if (mode == StreamMode.HLS) {
            mediaItemBuilder.setMimeType(MimeTypes.APPLICATION_M3U8)
        }

        // Reset text track overrides for the new item and honor explicit "off" right away.
        val paramsBuilder = exoPlayer.trackSelectionParameters
            .buildUpon()
            .clearOverridesOfType(C.TRACK_TYPE_TEXT)
        if (effectivePref == "off") {
            paramsBuilder.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
            preferredSubtitleApplied = true
        } else {
            paramsBuilder.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
        }
        exoPlayer.trackSelectionParameters = paramsBuilder.build()

        exoPlayer.setMediaItem(mediaItemBuilder.build())
        exoPlayer.prepare()
        if (startPositionSecs > 1.0) {
            exoPlayer.seekTo((startPositionSecs * 1000).toLong())
        }
        exoPlayer.playWhenReady = playWhenReady
    }

    fun loadLiveStream(streamUrl: String, headers: Map<String, String> = emptyMap()) {
        loadedExternalSubIds = emptyList()
        pendingPreferredSubtitle = null
        preferredSubtitleApplied = true

        val mediaItemBuilder = MediaItem.Builder().setUri(streamUrl)
        val lower = streamUrl.lowercase(Locale.ROOT)
        if (lower.contains(".m3u8") || lower.contains("m3u8")) {
            mediaItemBuilder.setMimeType(MimeTypes.APPLICATION_M3U8)
        }

        val paramsBuilder = exoPlayer.trackSelectionParameters
            .buildUpon()
            .clearOverridesOfType(C.TRACK_TYPE_TEXT)
            .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
        exoPlayer.trackSelectionParameters = paramsBuilder.build()

        val mediaItem = mediaItemBuilder.build()
        if (headers.isNotEmpty()) {
            val ua = headers["User-Agent"] ?: headers["user-agent"]
                ?: "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36"
            val reqProps = headers.filterKeys { !it.equals("User-Agent", ignoreCase = true) }
            val httpFactory = DefaultHttpDataSource.Factory()
                .setUserAgent(ua)
                .setAllowCrossProtocolRedirects(true)
                .setDefaultRequestProperties(reqProps)
            val mediaSource = DefaultMediaSourceFactory(appContext)
                .setDataSourceFactory(httpFactory)
                .createMediaSource(mediaItem)
            exoPlayer.setMediaSource(mediaSource)
        } else {
            exoPlayer.setMediaItem(mediaItem)
        }
        exoPlayer.prepare()
        exoPlayer.playWhenReady = true
    }

    /**
     * Forces selection of the saved subtitle track once ExoPlayer finishes discovering tracks
     * (ensuring external WebVTT overrides default embedded MKV subtitle tracks).
     */
    fun applySavedSubtitlePreferenceIfNeeded() {
        if (preferredSubtitleApplied) return
        val pref = pendingPreferredSubtitle?.takeIf { it.isNotBlank() } ?: return
        if (pref == "off") {
            preferredSubtitleApplied = true
            selectSubtitleTrack(null)
            return
        }
        val tracks = listSubtitleTracks()
        val match = tracks.firstOrNull { it.preferenceKey == pref } ?: return
        preferredSubtitleApplied = true
        if (!match.isSelected || isSubtitleDisabled()) {
            selectSubtitleTrack(match)
        }
    }

    fun isSubtitleDisabled(): Boolean =
        exoPlayer.trackSelectionParameters.disabledTrackTypes.contains(C.TRACK_TYPE_TEXT)

    fun listSubtitleTracks(): List<PlayerTrackOption> {
        val disabled = isSubtitleDisabled()
        val results = mutableListOf<PlayerTrackOption>()
        var idxCounter = 1
        var embeddedOrdinal = 0
        for ((gIdx, group) in exoPlayer.currentTracks.groups.withIndex()) {
            if (group.type != C.TRACK_TYPE_TEXT) continue
            for (tIdx in 0 until group.length) {
                val fmt = group.getTrackFormat(tIdx)
                val rawLabel = fmt.label?.trim().orEmpty()
                val rawLang = fmt.language?.trim().orEmpty()
                val langDisplay = if (rawLang.isNotEmpty() && !rawLang.equals("und", ignoreCase = true)) {
                    Locale.forLanguageTag(rawLang).displayLanguage.ifBlank { rawLang.uppercase(Locale.ROOT) }
                } else {
                    ""
                }
                val title = when {
                    rawLabel.isNotEmpty() -> rawLabel
                    langDisplay.isNotEmpty() -> langDisplay
                    else -> "Subtitle #$idxCounter"
                }
                val fmtId = fmt.id.orEmpty()
                val matchedExtId = loadedExternalSubIds.firstOrNull { subId ->
                    fmtId == subId || fmtId.endsWith(":$subId") || fmtId.endsWith("/$subId")
                }
                val prefKey = if (matchedExtId != null) {
                    "ext:$matchedExtId"
                } else {
                    embeddedOrdinal++
                    "emb:$embeddedOrdinal"
                }
                val mimeTag = when (fmt.sampleMimeType) {
                    MimeTypes.TEXT_VTT -> "WebVTT / Server"
                    MimeTypes.APPLICATION_SUBRIP -> "SRT · Embedded"
                    MimeTypes.TEXT_SSA -> "ASS/SSA · Embedded"
                    MimeTypes.APPLICATION_PGS -> "PGS · Embedded"
                    MimeTypes.APPLICATION_DVBSUBS -> "DVB · Embedded"
                    else -> fmt.sampleMimeType?.substringAfter("/")?.uppercase(Locale.ROOT) ?: "Subtitle"
                }
                val detail = listOf(langDisplay, mimeTag)
                    .filter { it.isNotEmpty() && !title.contains(it, ignoreCase = true) }
                    .joinToString(" · ")
                    .ifEmpty { mimeTag }

                results.add(
                    PlayerTrackOption(
                        id = "text-$gIdx-$tIdx-$fmtId",
                        group = group.mediaTrackGroup,
                        trackIndex = tIdx,
                        label = title,
                        detail = detail,
                        isSelected = !disabled && group.isTrackSelected(tIdx),
                        preferenceKey = prefKey,
                    )
                )
                idxCounter++
            }
        }
        return results
    }

    fun listAudioTracks(): List<PlayerTrackOption> {
        val results = mutableListOf<PlayerTrackOption>()
        var idxCounter = 1
        for ((gIdx, group) in exoPlayer.currentTracks.groups.withIndex()) {
            if (group.type != C.TRACK_TYPE_AUDIO) continue
            for (tIdx in 0 until group.length) {
                val fmt = group.getTrackFormat(tIdx)
                val rawLabel = fmt.label?.trim().orEmpty()
                val rawLang = fmt.language?.trim().orEmpty()
                val langDisplay = if (rawLang.isNotEmpty() && !rawLang.equals("und", ignoreCase = true)) {
                    Locale.forLanguageTag(rawLang).displayLanguage.ifBlank { rawLang.uppercase(Locale.ROOT) }
                } else {
                    ""
                }
                val ch = when (fmt.channelCount) {
                    8 -> "7.1"
                    6 -> "5.1"
                    2 -> "2.0"
                    1 -> "1.0"
                    else -> ""
                }
                val codec = fmt.sampleMimeType?.substringAfter("/")?.uppercase(Locale.ROOT).orEmpty()
                val title = when {
                    rawLabel.isNotEmpty() -> rawLabel
                    langDisplay.isNotEmpty() -> langDisplay
                    else -> "Audio #$idxCounter"
                }
                val detail = listOf(langDisplay, codec, ch)
                    .filter { it.isNotEmpty() && !title.contains(it, ignoreCase = true) }
                    .joinToString(" · ")

                results.add(
                    PlayerTrackOption(
                        id = "audio-$gIdx-$tIdx-${fmt.id.orEmpty()}",
                        group = group.mediaTrackGroup,
                        trackIndex = tIdx,
                        label = title,
                        detail = detail.ifEmpty { "Audio" },
                        isSelected = group.isTrackSelected(tIdx),
                    )
                )
                idxCounter++
            }
        }
        return results
    }

    fun selectSubtitleTrack(option: PlayerTrackOption?) {
        preferredSubtitleApplied = true
        val builder = exoPlayer.trackSelectionParameters.buildUpon()
        if (option == null) {
            builder
                .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
                .clearOverridesOfType(C.TRACK_TYPE_TEXT)
        } else {
            builder
                .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
                .setOverrideForType(TrackSelectionOverride(option.group, listOf(option.trackIndex)))
        }
        exoPlayer.trackSelectionParameters = builder.build()
    }

    fun selectAudioTrack(option: PlayerTrackOption) {
        exoPlayer.trackSelectionParameters = exoPlayer.trackSelectionParameters
            .buildUpon()
            .setTrackTypeDisabled(C.TRACK_TYPE_AUDIO, false)
            .setOverrideForType(TrackSelectionOverride(option.group, listOf(option.trackIndex)))
            .build()
    }

    fun currentPositionSeconds(): Double = exoPlayer.currentPosition / 1000.0

    fun release() {
        exoPlayer.release()
    }
}
