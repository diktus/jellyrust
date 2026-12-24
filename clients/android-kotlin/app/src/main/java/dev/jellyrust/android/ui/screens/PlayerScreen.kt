package dev.jellyrust.android.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.common.MimeTypes
import androidx.media3.common.Player
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.ui.PlayerView
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.StreamMode
import dev.jellyrust.android.data.repository.JellyRustRepository
import dev.jellyrust.android.player.MediaPlayerManager
import dev.jellyrust.android.ui.components.displayItemTitle
import dev.jellyrust.android.ui.components.formatBytes
import dev.jellyrust.android.ui.components.formatDuration
import dev.jellyrust.android.ui.components.formatResolution
import dev.jellyrust.android.ui.theme.CinemaColors
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private data class LiveCodecInfo(
    val videoCodec: String? = null,
    val audioCodec: String? = null,
    val width: Int? = null,
    val height: Int? = null,
    val frameRate: Float? = null,
    val bitrate: Long? = null,
)

private fun prettyMimeOrCodec(mime: String?, rawCodecs: String?): String? {
    val m = mime?.lowercase().orEmpty()
    val c = rawCodecs?.lowercase().orEmpty()
    return when {
        m == MimeTypes.VIDEO_H265 || c.startsWith("hvc1") || c.startsWith("hev1") || m.contains("hevc") -> "HEVC (H.265)"
        m == MimeTypes.VIDEO_H264 || c.startsWith("avc1") || m.contains("h264") -> "H.264 (AVC)"
        m == MimeTypes.VIDEO_AV1 || c.startsWith("av01") || m.contains("av1") -> "AV1"
        m == MimeTypes.VIDEO_VP9 || m.contains("vp9") -> "VP9"
        m == MimeTypes.VIDEO_VP8 -> "VP8"
        m == MimeTypes.VIDEO_MP4V -> "MPEG-4"
        m == MimeTypes.AUDIO_E_AC3_JOC -> "EAC3 Atmos"
        m == MimeTypes.AUDIO_E_AC3 || m.contains("eac3") -> "EAC3 (DD+)"
        m == MimeTypes.AUDIO_AC3 || m.contains("ac3") -> "AC3 (Dolby)"
        m == MimeTypes.AUDIO_TRUEHD -> "TrueHD"
        m == MimeTypes.AUDIO_DTS || m == MimeTypes.AUDIO_DTS_HD -> "DTS"
        m == MimeTypes.AUDIO_AAC || m.contains("aac") -> "AAC"
        m == MimeTypes.AUDIO_OPUS || m.contains("opus") -> "Opus"
        m == MimeTypes.AUDIO_FLAC || m.contains("flac") -> "FLAC"
        m == MimeTypes.AUDIO_MPEG -> "MP3"
        rawCodecs?.isNotBlank() == true -> rawCodecs.uppercase()
        mime?.contains("/") == true -> mime.substringAfter("/").uppercase()
        else -> null
    }
}

private fun prettyServerCodec(raw: String?): String? {
    val s = raw?.trim()?.takeIf { it.isNotEmpty() } ?: return null
    val l = s.lowercase()
    return when {
        l == "hevc" -> "HEVC (H.265)"
        l.startsWith("hevc ") -> "HEVC (H.265) " + s.substring(5)
        l == "h264" -> "H.264 (AVC)"
        l.startsWith("h264 ") -> "H.264 (AVC) " + s.substring(5)
        l == "eac3" -> "EAC3 (DD+)"
        l.startsWith("eac3 ") -> "EAC3 (DD+) " + s.substring(5)
        l == "ac3" -> "AC3 (Dolby)"
        l.startsWith("ac3 ") -> "AC3 (Dolby) " + s.substring(5)
        else -> s.uppercase()
    }
}

private fun formatBitrate(bps: Long?): String {
    if (bps == null || bps <= 0L) return ""
    return if (bps >= 1_000_000L) {
        String.format("%.1f Mbps", bps / 1_000_000.0)
    } else {
        "${bps / 1000L} kbps"
    }
}

@Composable
fun PlayerScreen(
    item: MediaItemDto,
    resume: Boolean,
    nextQueue: List<MediaItemDto>,
    repository: JellyRustRepository,
    onPlayNext: (MediaItemDto, List<MediaItemDto>) -> Unit,
    onClose: () -> Unit,
) {
    val context = LocalContext.current
    // Always default to Direct Play when STB transcoding is disabled (avoids 501 on .mkv/.avi).
    var streamMode by remember(item.id) { mutableStateOf(StreamMode.DIRECT) }
    var showCodecPanel by remember(item.id) { mutableStateOf(false) }
    var liveCodec by remember(item.id) { mutableStateOf(LiveCodecInfo()) }
    val manager = remember { MediaPlayerManager(context, repository) }

    LaunchedEffect(item.id, streamMode) {
        val resumePos = when {
            manager.currentPositionSeconds() > 2.0 -> manager.currentPositionSeconds()
            resume && !item.played -> item.playbackPositionSecs
            else -> 0.0
        }
        manager.loadItem(item, streamMode, resumePos)
    }

    // Listen for playback end, track/codec changes, and live video size from ExoPlayer
    DisposableEffect(item.id, nextQueue) {
        fun refreshLiveFormats() {
            val vf = manager.exoPlayer.videoFormat
            val af = manager.exoPlayer.audioFormat
            val vLabel = prettyMimeOrCodec(vf?.sampleMimeType, vf?.codecs)
            val aBase = prettyMimeOrCodec(af?.sampleMimeType, af?.codecs)
            val aChannels = when (af?.channelCount) {
                8 -> " 7.1"
                6 -> " 5.1"
                2 -> " 2.0"
                1 -> " 1.0"
                else -> ""
            }
            val aLabel = aBase?.let { base ->
                if (aChannels.isNotEmpty() && !base.contains(aChannels.trim())) "$base$aChannels" else base
            }
            val combinedBitrate = listOfNotNull(
                vf?.bitrate?.takeIf { it > 0 }?.toLong(),
                af?.bitrate?.takeIf { it > 0 }?.toLong(),
            ).takeIf { it.isNotEmpty() }?.sum()

            liveCodec = liveCodec.copy(
                videoCodec = vLabel ?: liveCodec.videoCodec,
                audioCodec = aLabel ?: liveCodec.audioCodec,
                width = vf?.width?.takeIf { it > 0 } ?: liveCodec.width,
                height = vf?.height?.takeIf { it > 0 } ?: liveCodec.height,
                frameRate = vf?.frameRate?.takeIf { it > 0f } ?: liveCodec.frameRate,
                bitrate = combinedBitrate ?: liveCodec.bitrate,
            )
        }

        val listener = object : Player.Listener {
            override fun onTracksChanged(tracks: Tracks) {
                refreshLiveFormats()
            }

            override fun onVideoSizeChanged(videoSize: VideoSize) {
                if (videoSize.width > 0 && videoSize.height > 0) {
                    liveCodec = liveCodec.copy(width = videoSize.width, height = videoSize.height)
                }
                refreshLiveFormats()
            }

            override fun onPlaybackStateChanged(playbackState: Int) {
                if (playbackState == Player.STATE_READY) {
                    refreshLiveFormats()
                } else if (playbackState == Player.STATE_ENDED) {
                    val pos = manager.currentPositionSeconds()
                    CoroutineScope(Dispatchers.IO).launch {
                        runCatching { repository.reportStopped(item.id, pos, played = true) }
                    }
                    if (nextQueue.isNotEmpty()) {
                        onPlayNext(nextQueue.first(), nextQueue.drop(1))
                    }
                }
            }
        }
        manager.exoPlayer.addListener(listener)
        onDispose {
            manager.exoPlayer.removeListener(listener)
        }
    }

    // Periodically sync playback progress back to the Rust server every 5 seconds.
    LaunchedEffect(item.id) {
        while (true) {
            delay(5_000)
            if (manager.exoPlayer.isPlaying) {
                runCatching {
                    repository.reportProgress(item.id, manager.currentPositionSeconds(), isPaused = false)
                }
            }
        }
    }

    DisposableEffect(Unit) {
        onDispose {
            val pos = manager.currentPositionSeconds()
            CoroutineScope(Dispatchers.IO).launch {
                runCatching { repository.reportStopped(item.id, pos) }
            }
            manager.release()
        }
    }

    val effWidth = liveCodec.width ?: item.width
    val effHeight = liveCodec.height ?: item.height
    val effVideoCodec = liveCodec.videoCodec ?: prettyServerCodec(item.videoCodec)
    val effAudioCodec = liveCodec.audioCodec ?: prettyServerCodec(item.audioCodec)
    val effBitrate = liveCodec.bitrate ?: item.bitrate
    val resLabel = formatResolution(effWidth, effHeight)
    val bitrateLabel = formatBitrate(effBitrate)

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black),
    ) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                PlayerView(ctx).apply {
                    player = manager.exoPlayer
                    useController = true
                    keepScreenOn = true
                }
            },
        )

        // Floating Translucent Cinema Overlay Top Bar
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(
                    Brush.verticalGradient(
                        listOf(Color.Black.copy(alpha = 0.85f), Color.Transparent)
                    )
                )
                .statusBarsPadding()
                .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            IconButton(
                onClick = onClose,
                modifier = Modifier
                    .size(40.dp)
                    .clip(CircleShape)
                    .background(Color.Black.copy(alpha = 0.45f)),
            ) {
                Icon(
                    imageVector = Icons.AutoMirrored.Rounded.ArrowBack,
                    contentDescription = "Tutup",
                    tint = Color.White,
                )
            }

            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = displayItemTitle(item),
                    style = MaterialTheme.typography.titleSmall,
                    color = Color.White,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                val tech = listOfNotNull(
                    resLabel.takeIf { it.isNotEmpty() },
                    effVideoCodec,
                    effAudioCodec,
                    item.container.uppercase(),
                    if (streamMode == StreamMode.DIRECT) "Direct Play" else "HLS",
                ).joinToString(" · ")
                Text(
                    text = tech,
                    style = MaterialTheme.typography.labelSmall,
                    color = CinemaColors.AccentCyanBright,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }

            IconButton(
                onClick = { showCodecPanel = !showCodecPanel },
                modifier = Modifier
                    .size(38.dp)
                    .clip(CircleShape)
                    .background(
                        if (showCodecPanel) CinemaColors.AccentCyan.copy(alpha = 0.35f)
                        else Color.Black.copy(alpha = 0.45f)
                    ),
            ) {
                Icon(
                    imageVector = Icons.Rounded.Info,
                    contentDescription = "Info Codec Film",
                    tint = if (showCodecPanel) CinemaColors.AccentCyanBright else Color.White,
                    modifier = Modifier.size(20.dp),
                )
            }

            if (nextQueue.isNotEmpty()) {
                FilledTonalButton(
                    onClick = { onPlayNext(nextQueue.first(), nextQueue.drop(1)) },
                    shape = RoundedCornerShape(20.dp),
                    colors = ButtonDefaults.filledTonalButtonColors(
                        containerColor = CinemaColors.AccentCyan.copy(alpha = 0.22f),
                        contentColor = CinemaColors.AccentCyanBright,
                    ),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                ) {
                    Text("Berikutnya", fontWeight = FontWeight.Bold, style = MaterialTheme.typography.labelSmall)
                    Spacer(Modifier.width(4.dp))
                    Icon(Icons.Rounded.SkipNext, contentDescription = null, modifier = Modifier.size(16.dp))
                }
            }

            if (repository.transcodingEnabled) {
                Surface(
                    onClick = {
                        streamMode = if (streamMode == StreamMode.DIRECT) StreamMode.HLS else StreamMode.DIRECT
                    },
                    color = Color.White.copy(alpha = 0.14f),
                    shape = RoundedCornerShape(16.dp),
                ) {
                    Text(
                        text = if (streamMode == StreamMode.DIRECT) "Direct" else "HLS",
                        style = MaterialTheme.typography.labelSmall,
                        color = Color.White,
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                    )
                }
            }
        }

        // Floating Translucent Codec Info HUD Card
        if (showCodecPanel) {
            Surface(
                color = Color(0xE80C1018),
                shape = RoundedCornerShape(16.dp),
                border = BorderStroke(1.dp, CinemaColors.AccentCyan.copy(alpha = 0.45f)),
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .statusBarsPadding()
                    .padding(top = 64.dp, end = 14.dp, start = 14.dp)
                    .widthIn(max = 320.dp),
            ) {
                Column(
                    modifier = Modifier.padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            text = "Info Codec & Stream",
                            style = MaterialTheme.typography.titleSmall,
                            color = Color.White,
                        )
                        IconButton(
                            onClick = { showCodecPanel = false },
                            modifier = Modifier.size(28.dp),
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.Close,
                                contentDescription = "Tutup Info Codec",
                                tint = CinemaColors.TextSecondary,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                    }

                    HorizontalDivider(color = CinemaColors.Border)

                    CodecInfoRow("Video Codec", effVideoCodec ?: "Auto / Hardware", highlight = true)
                    CodecInfoRow("Audio Codec", effAudioCodec ?: "Auto / Native", highlight = true)
                    val dimText = buildString {
                        if (effWidth != null && effHeight != null) {
                            append("${effWidth}×${effHeight}")
                            if (resLabel.isNotEmpty()) append(" ($resLabel)")
                        } else if (resLabel.isNotEmpty()) {
                            append(resLabel)
                        } else {
                            append("Otomatis")
                        }
                        liveCodec.frameRate?.let { fps ->
                            append(String.format(" · %.2f fps", fps))
                        }
                    }
                    CodecInfoRow("Resolusi", dimText)
                    CodecInfoRow("Container", item.container.uppercase())
                    if (bitrateLabel.isNotEmpty()) CodecInfoRow("Bitrate", bitrateLabel)
                    formatBytes(item.sizeBytes).takeIf { it.isNotEmpty() }?.let {
                        CodecInfoRow("Ukuran File", it)
                    }
                    formatDuration(item.durationSecs).takeIf { it.isNotEmpty() }?.let {
                        CodecInfoRow("Durasi", it)
                    }
                    CodecInfoRow(
                        "Subtitle",
                        if (item.subtitles.isEmpty()) "Tidak ada" else "${item.subtitles.size} track (WebVTT)",
                    )
                    CodecInfoRow(
                        "Mode Putar",
                        if (streamMode == StreamMode.DIRECT) "Direct Play · HTTP 206" else "HLS Transcode",
                    )
                }
            }
        }
    }
}

@Composable
private fun CodecInfoRow(label: String, value: String, highlight: Boolean = false) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = label,
            style = MaterialTheme.typography.labelSmall,
            color = CinemaColors.TextMuted,
        )
        Spacer(Modifier.width(12.dp))
        Text(
            text = value,
            style = MaterialTheme.typography.labelMedium,
            color = if (highlight) CinemaColors.AccentCyanBright else CinemaColors.TextPrimary,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
