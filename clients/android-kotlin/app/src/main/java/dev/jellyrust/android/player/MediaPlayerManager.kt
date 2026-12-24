package dev.jellyrust.android.player

import android.content.Context
import android.net.Uri
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.exoplayer.ExoPlayer
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.StreamMode
import dev.jellyrust.android.data.repository.JellyRustRepository

/**
 * Wraps AndroidX Media3 ExoPlayer to play Direct Play (HTTP 206 Range) and FFmpeg HLS streams
 * with automatic WebVTT sidecar/embedded subtitles and resume-position seeking.
 */
class MediaPlayerManager(
    context: Context,
    private val repository: JellyRustRepository,
) {
    val exoPlayer: ExoPlayer = ExoPlayer.Builder(context).build()

    fun loadItem(item: MediaItemDto, mode: StreamMode, startPositionSecs: Double = item.playbackPositionSecs) {
        val streamUrl = repository.buildStreamUrl(item.id, mode)

        val subtitleConfigs = item.subtitles.map { sub ->
            MediaItem.SubtitleConfiguration.Builder(
                Uri.parse(repository.buildSubtitleUrl(item.id, sub.id))
            )
                .setMimeType(MimeTypes.TEXT_VTT)
                .setLanguage(sub.language)
                .setLabel(sub.title)
                .setSelectionFlags(C.SELECTION_FLAG_DEFAULT)
                .build()
        }

        val mediaItemBuilder = MediaItem.Builder()
            .setUri(streamUrl)
            .setSubtitleConfigurations(subtitleConfigs)

        if (mode == StreamMode.HLS) {
            mediaItemBuilder.setMimeType(MimeTypes.APPLICATION_M3U8)
        }

        exoPlayer.setMediaItem(mediaItemBuilder.build())
        exoPlayer.prepare()
        if (startPositionSecs > 1.0) {
            exoPlayer.seekTo((startPositionSecs * 1000).toLong())
        }
        exoPlayer.playWhenReady = true
    }

    fun currentPositionSeconds(): Double = exoPlayer.currentPosition / 1000.0

    fun release() {
        exoPlayer.release()
    }
}
