package dev.jellyrust.android.ui.screens

import android.util.Rational
import android.view.View
import androidx.activity.compose.BackHandler
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.AspectRatio
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Fullscreen
import androidx.compose.material.icons.rounded.FullscreenExit
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.PictureInPictureAlt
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
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.media3.common.MimeTypes
import androidx.media3.common.Player
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.AspectRatioFrameLayout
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
import kotlinx.coroutines.withContext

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

@OptIn(UnstableApi::class)
@Composable
fun PlayerScreen(
    item: MediaItemDto,
    resume: Boolean,
    nextQueue: List<MediaItemDto>,
    repository: JellyRustRepository,
    isInPipMode: Boolean,
    onSetFullscreen: (Boolean) -> Unit,
    onEnterPip: (Rational) -> Unit,
    onUpdateAutoPip: (Boolean, Rational) -> Unit,
    onPlayNext: (MediaItemDto, List<MediaItemDto>) -> Unit,
    onClose: () -> Unit,
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val scope = rememberCoroutineScope()
    // Always default to Direct Play when STB transcoding is disabled (avoids 501 on .mkv/.avi).
    var streamMode by remember(item.id) { mutableStateOf(StreamMode.DIRECT) }
    var showCodecPanel by remember(item.id) { mutableStateOf(false) }
    var liveCodec by remember(item.id) { mutableStateOf(LiveCodecInfo()) }
    var hasMediaReady by remember(item.id) { mutableStateOf(false) }
    var playbackEnded by remember(item.id) { mutableStateOf(false) }
    var hasReportedStop by remember(item.id) { mutableStateOf(false) }
    var isClosing by remember(item.id) { mutableStateOf(false) }
    var isFullscreen by remember { mutableStateOf(false) }
    var controlsVisible by remember { mutableStateOf(true) }
    var resizeMode by remember { mutableIntStateOf(AspectRatioFrameLayout.RESIZE_MODE_FIT) }
    var resizeBanner by remember { mutableStateOf<String?>(null) }
    val manager = remember { MediaPlayerManager(context, repository) }

    val currentItem by rememberUpdatedState(item)
    val currentReady by rememberUpdatedState(hasMediaReady)
    val currentEnded by rememberUpdatedState(playbackEnded)
    val currentReportedStop by rememberUpdatedState(hasReportedStop)

    fun effectiveDurationSeconds(target: MediaItemDto): Double {
        val exoDur = manager.exoPlayer.duration
        return if (exoDur > 0L) exoDur / 1000.0 else (target.durationSecs ?: 0.0)
    }

    fun closeWithSync() {
        if (isClosing) return
        isClosing = true
        if (isFullscreen) {
            isFullscreen = false
            onSetFullscreen(false)
        }
        onUpdateAutoPip(false, Rational(16, 9))

        val target = currentItem
        val ended = currentEnded
        val ready = currentReady
        val pos = manager.currentPositionSeconds()
        val dur = effectiveDurationSeconds(target)
        val shouldReport = !currentReportedStop && (ended || (ready && pos > 1.0))
        if (shouldReport) {
            hasReportedStop = true
        }
        manager.exoPlayer.pause()

        scope.launch {
            if (shouldReport) {
                val finalPos = if (ended) maxOf(pos, dur) else pos
                withContext(Dispatchers.IO) {
                    runCatching {
                        repository.reportStopped(
                            itemId = target.id,
                            positionSecs = finalPos,
                            played = if (ended) true else null,
                        )
                    }
                }
            }
            onClose()
        }
    }

    val effWidth = liveCodec.width ?: item.width
    val effHeight = liveCodec.height ?: item.height
    val currentRatio = remember(effWidth, effHeight) {
        if (effWidth != null && effHeight != null && effWidth > 0 && effHeight > 0) {
            Rational(effWidth, effHeight)
        } else {
            Rational(16, 9)
        }
    }

    // Press Back exits fullscreen first, then awaits server progress sync before closing player
    BackHandler(enabled = !isInPipMode) {
        if (isFullscreen) {
            isFullscreen = false
            onSetFullscreen(false)
        } else {
            closeWithSync()
        }
    }

    // Keep Android 12+ auto-PiP params synced with current video aspect ratio
    LaunchedEffect(item.id, currentRatio) {
        onUpdateAutoPip(true, currentRatio)
    }

    LaunchedEffect(resizeBanner) {
        if (resizeBanner != null) {
            delay(1500)
            resizeBanner = null
        }
    }

    LaunchedEffect(item.id, streamMode) {
        // Fetch fresh item state from server so resume position reflects progress from other devices (e.g. macOS)
        val freshItem = withContext(Dispatchers.IO) {
            runCatching { repository.getItem(item.id) }.getOrNull()
        } ?: item
        val resumePos = when {
            hasMediaReady && manager.currentPositionSeconds() > 2.0 -> manager.currentPositionSeconds()
            resume && !freshItem.played && freshItem.playbackPositionSecs > 1.0 -> freshItem.playbackPositionSecs
            else -> 0.0
        }
        manager.loadItem(freshItem, streamMode, resumePos)
    }

    // Listen for playback end, pause, track/codec changes, and live video size from ExoPlayer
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

            override fun onIsPlayingChanged(isPlaying: Boolean) {
                if (!isPlaying && hasMediaReady && !playbackEnded && !hasReportedStop) {
                    val pos = manager.currentPositionSeconds()
                    if (pos > 1.0) {
                        val itemId = item.id
                        CoroutineScope(Dispatchers.IO).launch {
                            runCatching { repository.reportProgress(itemId, pos, isPaused = true) }
                        }
                    }
                }
            }

            override fun onPlaybackStateChanged(playbackState: Int) {
                if (playbackState == Player.STATE_READY) {
                    hasMediaReady = true
                    refreshLiveFormats()
                } else if (playbackState == Player.STATE_ENDED) {
                    playbackEnded = true
                    hasReportedStop = true
                    val pos = maxOf(manager.currentPositionSeconds(), effectiveDurationSeconds(item))
                    val itemId = item.id
                    CoroutineScope(Dispatchers.IO).launch {
                        runCatching { repository.reportStopped(itemId, pos, played = true) }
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

    // Sync progress immediately when app goes to background / screen locks (ON_PAUSE / ON_STOP)
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_PAUSE || event == Lifecycle.Event.ON_STOP) {
                if (!currentReportedStop && currentReady && !currentEnded) {
                    val pos = manager.currentPositionSeconds()
                    if (pos > 1.0) {
                        val itemId = currentItem.id
                        CoroutineScope(Dispatchers.IO).launch {
                            runCatching { repository.reportProgress(itemId, pos, isPaused = true) }
                        }
                    }
                }
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
        }
    }

    // Periodically sync playback progress back to the Rust server every 5 seconds.
    LaunchedEffect(item.id) {
        while (true) {
            delay(5_000)
            if (hasMediaReady && manager.exoPlayer.isPlaying) {
                val pos = manager.currentPositionSeconds()
                if (pos > 1.0) {
                    runCatching {
                        repository.reportProgress(item.id, pos, isPaused = false)
                    }
                }
            }
        }
    }

    DisposableEffect(Unit) {
        onDispose {
            onSetFullscreen(false)
            onUpdateAutoPip(false, Rational(16, 9))
            val target = currentItem
            val ended = currentEnded
            val ready = currentReady
            val pos = manager.currentPositionSeconds()
            val dur = effectiveDurationSeconds(target)
            if (!currentReportedStop && (ended || (ready && pos > 1.0))) {
                val finalPos = if (ended) maxOf(pos, dur) else pos
                CoroutineScope(Dispatchers.IO).launch {
                    runCatching {
                        repository.reportStopped(
                            itemId = target.id,
                            positionSecs = finalPos,
                            played = if (ended) true else null,
                        )
                    }
                }
            }
            manager.release()
        }
    }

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
                    useController = !isInPipMode
                    keepScreenOn = true
                    this.resizeMode = resizeMode
                    setControllerVisibilityListener(
                        PlayerView.ControllerVisibilityListener { visibility ->
                            controlsVisible = visibility == View.VISIBLE
                        }
                    )
                    // Wire ExoPlayer's built-in bottom-right fullscreen icon directly
                    setFullscreenButtonClickListener { _ ->
                        val next = !isFullscreen
                        isFullscreen = next
                        onSetFullscreen(next)
                    }
                }
            },
            update = { view ->
                view.useController = !isInPipMode
                view.resizeMode = resizeMode
                if (isInPipMode) {
                    view.hideController()
                }
            },
        )

        // Aspect-ratio mode toast badge (Fit / Zoom / Fill)
        if (!isInPipMode && resizeBanner != null) {
            Surface(
                color = Color(0xCC0C1018),
                shape = RoundedCornerShape(20.dp),
                border = BorderStroke(1.dp, CinemaColors.AccentCyan.copy(alpha = 0.5f)),
                modifier = Modifier
                    .align(Alignment.Center)
                    .padding(16.dp),
            ) {
                Text(
                    text = resizeBanner ?: "",
                    style = MaterialTheme.typography.labelMedium,
                    color = Color.White,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                )
            }
        }

        // Floating Translucent Cinema Overlay Top Bar (hidden cleanly in Pop-up PiP mode)
        AnimatedVisibility(
            visible = !isInPipMode && (controlsVisible || showCodecPanel),
            enter = fadeIn(),
            exit = fadeOut(),
            modifier = Modifier.align(Alignment.TopCenter),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(
                        Brush.verticalGradient(
                            listOf(Color.Black.copy(alpha = 0.86f), Color.Transparent)
                        )
                    )
                    .then(if (!isFullscreen) Modifier.statusBarsPadding() else Modifier)
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                IconButton(
                    onClick = { closeWithSync() },
                    modifier = Modifier
                        .size(38.dp)
                        .clip(CircleShape)
                        .background(Color.Black.copy(alpha = 0.48f)),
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

                // Cycle video screen fit: Fit -> Zoom -> Fill
                IconButton(
                    onClick = {
                        val (nextMode, label) = when (resizeMode) {
                            AspectRatioFrameLayout.RESIZE_MODE_FIT ->
                                AspectRatioFrameLayout.RESIZE_MODE_ZOOM to "Layar: Zoom (Penuh)"
                            AspectRatioFrameLayout.RESIZE_MODE_ZOOM ->
                                AspectRatioFrameLayout.RESIZE_MODE_FILL to "Layar: Stretch"
                            else ->
                                AspectRatioFrameLayout.RESIZE_MODE_FIT to "Layar: Fit (Asli)"
                        }
                        resizeMode = nextMode
                        resizeBanner = label
                    },
                    modifier = Modifier
                        .size(36.dp)
                        .clip(CircleShape)
                        .background(Color.Black.copy(alpha = 0.48f)),
                ) {
                    Icon(
                        imageVector = Icons.Rounded.AspectRatio,
                        contentDescription = "Ubah Skala Layar",
                        tint = Color.White,
                        modifier = Modifier.size(19.dp),
                    )
                }

                // Pop-up Screen (Picture-in-Picture) button
                IconButton(
                    onClick = {
                        showCodecPanel = false
                        onEnterPip(currentRatio)
                    },
                    modifier = Modifier
                        .size(36.dp)
                        .clip(CircleShape)
                        .background(Color.Black.copy(alpha = 0.48f)),
                ) {
                    Icon(
                        imageVector = Icons.Rounded.PictureInPictureAlt,
                        contentDescription = "Pop-up Screen (PiP)",
                        tint = Color.White,
                        modifier = Modifier.size(19.dp),
                    )
                }

                // Fullscreen Landscape Toggle button
                IconButton(
                    onClick = {
                        val next = !isFullscreen
                        isFullscreen = next
                        onSetFullscreen(next)
                    },
                    modifier = Modifier
                        .size(36.dp)
                        .clip(CircleShape)
                        .background(
                            if (isFullscreen) CinemaColors.AccentCyan.copy(alpha = 0.35f)
                            else Color.Black.copy(alpha = 0.48f)
                        ),
                ) {
                    Icon(
                        imageVector = if (isFullscreen) Icons.Rounded.FullscreenExit else Icons.Rounded.Fullscreen,
                        contentDescription = if (isFullscreen) "Keluar Layar Penuh" else "Layar Penuh",
                        tint = if (isFullscreen) CinemaColors.AccentCyanBright else Color.White,
                        modifier = Modifier.size(21.dp),
                    )
                }

                // Codec Info HUD button
                IconButton(
                    onClick = { showCodecPanel = !showCodecPanel },
                    modifier = Modifier
                        .size(36.dp)
                        .clip(CircleShape)
                        .background(
                            if (showCodecPanel) CinemaColors.AccentCyan.copy(alpha = 0.35f)
                            else Color.Black.copy(alpha = 0.48f)
                        ),
                ) {
                    Icon(
                        imageVector = Icons.Rounded.Info,
                        contentDescription = "Info Codec Film",
                        tint = if (showCodecPanel) CinemaColors.AccentCyanBright else Color.White,
                        modifier = Modifier.size(19.dp),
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
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp),
                    ) {
                        Text("Next", fontWeight = FontWeight.Bold, style = MaterialTheme.typography.labelSmall)
                        Spacer(Modifier.width(2.dp))
                        Icon(Icons.Rounded.SkipNext, contentDescription = null, modifier = Modifier.size(15.dp))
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
        }

        // Floating Translucent Codec Info HUD Card
        if (!isInPipMode && showCodecPanel) {
            Surface(
                color = Color(0xE80C1018),
                shape = RoundedCornerShape(16.dp),
                border = BorderStroke(1.dp, CinemaColors.AccentCyan.copy(alpha = 0.45f)),
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .then(if (!isFullscreen) Modifier.statusBarsPadding() else Modifier)
                    .padding(top = 60.dp, end = 14.dp, start = 14.dp)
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
