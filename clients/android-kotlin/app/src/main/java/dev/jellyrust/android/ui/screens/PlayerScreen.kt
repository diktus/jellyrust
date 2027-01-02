package dev.jellyrust.android.ui.screens

import android.provider.OpenableColumns
import android.util.Rational
import android.view.View
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.AspectRatio
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.ClosedCaption
import androidx.compose.material.icons.rounded.Fullscreen
import androidx.compose.material.icons.rounded.FullscreenExit
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.PictureInPictureAlt
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.UploadFile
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
import dev.jellyrust.android.player.PlayerTrackOption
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
    liveStreamUrl: String? = null,
    liveChannelId: String? = null,
    liveHeaders: Map<String, String> = emptyMap(),
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val scope = rememberCoroutineScope()
    val isLiveStream = !liveStreamUrl.isNullOrBlank()
    // Always default to Direct Play when STB transcoding is disabled (avoids 501 on .mkv/.avi).
    var streamMode by remember(item.id) { mutableStateOf(StreamMode.DIRECT) }
    var showCodecPanel by remember(item.id) { mutableStateOf(false) }
    var showTrackMenu by remember(item.id) { mutableStateOf(false) }
    var liveCodec by remember(item.id) { mutableStateOf(LiveCodecInfo()) }
    var subtitleTracks by remember(item.id) { mutableStateOf<List<PlayerTrackOption>>(emptyList()) }
    var audioTracks by remember(item.id) { mutableStateOf<List<PlayerTrackOption>>(emptyList()) }
    var subtitlesDisabled by remember(item.id) { mutableStateOf(false) }
    var subtitleOffsetSecs by remember(item.id) { mutableDoubleStateOf(0.0) }
    var isUploadingSub by remember(item.id) { mutableStateOf(false) }
    var activeItem by remember(item.id) { mutableStateOf(item) }
    var hasMediaReady by remember(item.id) { mutableStateOf(false) }
    var playbackEnded by remember(item.id) { mutableStateOf(false) }
    var hasReportedStop by remember(item.id) { mutableStateOf(false) }
    var isClosing by remember(item.id) { mutableStateOf(false) }
    var isFullscreen by remember { mutableStateOf(false) }
    var controlsVisible by remember { mutableStateOf(true) }
    var resizeMode by remember { mutableIntStateOf(AspectRatioFrameLayout.RESIZE_MODE_FIT) }
    var resizeBanner by remember { mutableStateOf<String?>(null) }
    val manager = remember { MediaPlayerManager(context, repository) }

    val currentItem by rememberUpdatedState(activeItem)
    val currentReady by rememberUpdatedState(hasMediaReady)
    val currentEnded by rememberUpdatedState(playbackEnded)
    val currentReportedStop by rememberUpdatedState(hasReportedStop)

    fun refreshTracksState() {
        subtitleTracks = manager.listSubtitleTracks()
        audioTracks = manager.listAudioTracks()
        subtitlesDisabled = manager.isSubtitleDisabled()
    }

    fun applySubtitleOffset(deltaSecs: Double, reset: Boolean = false) {
        if (isLiveStream) return
        val next = if (reset) 0.0 else kotlin.math.round((subtitleOffsetSecs + deltaSecs) * 10.0) / 10.0
        subtitleOffsetSecs = next
        val pos = manager.currentPositionSeconds()
        val wasPlaying = manager.exoPlayer.playWhenReady
        val activePref = subtitleTracks.firstOrNull { it.isSelected }?.preferenceKey
        manager.loadItem(
            item = currentItem,
            mode = streamMode,
            startPositionSecs = pos,
            subtitleOffsetSecs = next,
            preferredSubtitleKey = activePref,
            playWhenReady = wasPlaying,
        )
        resizeBanner = when {
            next == 0.0 -> "Delay Subtitle direset (0.0 dtk)"
            next < 0.0 -> String.format(java.util.Locale.US, "Subtitle lebih cepat %.1f dtk (%.1fs)", kotlin.math.abs(next), next)
            else -> String.format(java.util.Locale.US, "Subtitle lebih lambat +%.1f dtk (+%.1fs)", next, next)
        }
    }

    val subtitleUploadLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument(),
    ) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            isUploadingSub = true
            try {
                val (fileName, textContent) = withContext(Dispatchers.IO) {
                    var resolvedName = "subtitle.srt"
                    context.contentResolver.query(uri, null, null, null, null)?.use { cursor ->
                        val nameIdx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                        if (nameIdx >= 0 && cursor.moveToFirst()) {
                            resolvedName = cursor.getString(nameIdx) ?: resolvedName
                        }
                    }
                    val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                        ?: throw IllegalStateException("Tidak dapat membaca file subtitle")
                    val decoded = try {
                        String(bytes, Charsets.UTF_8)
                    } catch (_: Exception) {
                        String(bytes, Charsets.ISO_8859_1)
                    }
                    resolvedName to decoded
                }

                val uploaded = withContext(Dispatchers.IO) {
                    repository.uploadSubtitle(
                        itemId = currentItem.id,
                        filename = fileName,
                        content = textContent,
                    )
                }
                val fresh = withContext(Dispatchers.IO) {
                    runCatching { repository.getItem(currentItem.id) }.getOrNull()
                } ?: currentItem.copy(subtitles = currentItem.subtitles + uploaded)
                activeItem = fresh

                val resumeAt = manager.currentPositionSeconds()
                manager.loadItem(
                    item = fresh,
                    mode = streamMode,
                    startPositionSecs = resumeAt,
                    preferredSubtitleId = uploaded.id,
                )
                showTrackMenu = false
                resizeBanner = "Subtitle diupload & aktif: $fileName"
            } catch (e: Exception) {
                resizeBanner = "Gagal upload subtitle: ${e.localizedMessage ?: "error"}"
            } finally {
                isUploadingSub = false
            }
        }
    }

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
        val shouldReport = !isLiveStream && !currentReportedStop && (ended || (ready && pos > 1.0))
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

    // Press Back closes track/codec panels or fullscreen first, then awaits server progress sync before closing player
    BackHandler(enabled = !isInPipMode) {
        when {
            showTrackMenu -> showTrackMenu = false
            showCodecPanel -> showCodecPanel = false
            isFullscreen -> {
                isFullscreen = false
                onSetFullscreen(false)
            }
            else -> closeWithSync()
        }
    }

    // Keep Android 12+ auto-PiP params synced with current video aspect ratio
    LaunchedEffect(item.id, currentRatio) {
        onUpdateAutoPip(true, currentRatio)
    }

    LaunchedEffect(resizeBanner) {
        if (resizeBanner != null) {
            delay(2200)
            resizeBanner = null
        }
    }

    LaunchedEffect(item.id, liveStreamUrl, streamMode) {
        if (!liveStreamUrl.isNullOrBlank()) {
            activeItem = item
            manager.loadLiveStream(liveStreamUrl, liveHeaders)
            return@LaunchedEffect
        }
        // Fetch fresh item state from server so resume position & latest subtitles reflect other devices
        val freshItem = withContext(Dispatchers.IO) {
            runCatching { repository.getItem(item.id) }.getOrNull()
        } ?: item
        activeItem = freshItem
        val resumePos = when {
            hasMediaReady && manager.currentPositionSeconds() > 2.0 -> manager.currentPositionSeconds()
            resume && !freshItem.played && freshItem.playbackPositionSecs > 1.0 -> freshItem.playbackPositionSecs
            else -> 0.0
        }
        manager.loadItem(freshItem, streamMode, resumePos)
    }

    // Listen for playback end, pause, track/codec changes, and live video size from ExoPlayer
    DisposableEffect(item.id, nextQueue, isLiveStream) {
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
            refreshTracksState()
        }

        val listener = object : Player.Listener {
            override fun onTracksChanged(tracks: Tracks) {
                manager.applySavedSubtitlePreferenceIfNeeded()
                refreshLiveFormats()
            }

            override fun onVideoSizeChanged(videoSize: VideoSize) {
                if (videoSize.width > 0 && videoSize.height > 0) {
                    liveCodec = liveCodec.copy(width = videoSize.width, height = videoSize.height)
                }
                refreshLiveFormats()
            }

            override fun onIsPlayingChanged(isPlaying: Boolean) {
                if (!isLiveStream && !isPlaying && hasMediaReady && !playbackEnded && !hasReportedStop) {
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
                    if (isLiveStream && !liveChannelId.isNullOrBlank()) {
                        val chId = liveChannelId
                        CoroutineScope(Dispatchers.IO).launch {
                            repository.reportIptvStatus(chId, online = true)
                        }
                    }
                } else if (playbackState == Player.STATE_ENDED && !isLiveStream) {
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

            override fun onPlayerError(error: androidx.media3.common.PlaybackException) {
                if (isLiveStream && !liveChannelId.isNullOrBlank()) {
                    val chId = liveChannelId
                    CoroutineScope(Dispatchers.IO).launch {
                        repository.reportIptvStatus(chId, online = false)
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
    DisposableEffect(lifecycleOwner, isLiveStream) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_PAUSE || event == Lifecycle.Event.ON_STOP) {
                if (!isLiveStream && !currentReportedStop && currentReady && !currentEnded) {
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
    LaunchedEffect(item.id, isLiveStream) {
        if (isLiveStream) return@LaunchedEffect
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
            if (!isLiveStream && !currentReportedStop && (ended || (ready && pos > 1.0))) {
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
            visible = !isInPipMode && (controlsVisible || showCodecPanel || showTrackMenu),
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
                        showTrackMenu = false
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

                // Subtitle & Audio Track Picker button
                val hasActiveSub = !subtitlesDisabled && subtitleTracks.any { it.isSelected }
                IconButton(
                    onClick = {
                        refreshTracksState()
                        showCodecPanel = false
                        showTrackMenu = !showTrackMenu
                    },
                    modifier = Modifier
                        .size(36.dp)
                        .clip(CircleShape)
                        .background(
                            if (showTrackMenu || hasActiveSub) CinemaColors.AccentCyan.copy(alpha = 0.35f)
                            else Color.Black.copy(alpha = 0.48f)
                        ),
                ) {
                    Icon(
                        imageVector = Icons.Rounded.ClosedCaption,
                        contentDescription = "Pilih Subtitle & Audio",
                        tint = if (showTrackMenu || hasActiveSub) CinemaColors.AccentCyanBright else Color.White,
                        modifier = Modifier.size(20.dp),
                    )
                }

                // Codec Info HUD button
                IconButton(
                    onClick = {
                        showTrackMenu = false
                        showCodecPanel = !showCodecPanel
                    },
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
                        run {
                            val totalSubs = maxOf(activeItem.subtitles.size, subtitleTracks.size)
                            if (totalSubs == 0) "Tidak ada" else "$totalSubs track (Embedded/Server)"
                        },
                    )
                    CodecInfoRow(
                        "Mode Putar",
                        if (streamMode == StreamMode.DIRECT) "Direct Play · HTTP 206" else "HLS Transcode",
                    )
                }
            }
        }

        // Floating Translucent Subtitle & Audio Track Picker Card
        if (!isInPipMode && showTrackMenu) {
            Surface(
                color = Color(0xEE0C1018),
                shape = RoundedCornerShape(16.dp),
                border = BorderStroke(1.dp, CinemaColors.AccentCyan.copy(alpha = 0.50f)),
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .then(if (!isFullscreen) Modifier.statusBarsPadding() else Modifier)
                    .padding(top = 60.dp, end = 14.dp, start = 14.dp, bottom = 24.dp)
                    .widthIn(min = 270.dp, max = 340.dp)
                    .heightIn(max = 420.dp),
            ) {
                Column(
                    modifier = Modifier
                        .padding(14.dp)
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            text = "Subtitle & Audio",
                            style = MaterialTheme.typography.titleSmall,
                            color = Color.White,
                        )
                        IconButton(
                            onClick = { showTrackMenu = false },
                            modifier = Modifier.size(28.dp),
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.Close,
                                contentDescription = "Tutup Menu Subtitle",
                                tint = CinemaColors.TextSecondary,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                    }

                    HorizontalDivider(color = CinemaColors.Border)

                    Text(
                        text = "SUBTITLE",
                        style = MaterialTheme.typography.labelSmall,
                        color = CinemaColors.AccentCyanBright,
                        fontWeight = FontWeight.Bold,
                    )

                    val noSubSelected = subtitlesDisabled || subtitleTracks.none { it.isSelected }
                    TrackPickerRow(
                        label = "Mati (Tanpa Subtitle)",
                        selected = noSubSelected,
                        onClick = {
                            manager.selectSubtitleTrack(null)
                            refreshTracksState()
                            showTrackMenu = false
                            resizeBanner = "Subtitle: Mati (Disimpan)"
                            scope.launch(Dispatchers.IO) {
                                runCatching {
                                    repository.setSubtitlePreference(currentItem.id, "off")
                                }
                            }
                        },
                    )

                    if (subtitleTracks.isEmpty()) {
                        Text(
                            text = "Belum ada track subtitle terdeteksi untuk video ini.",
                            style = MaterialTheme.typography.bodySmall,
                            color = CinemaColors.TextMuted,
                            modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                        )
                    } else {
                        subtitleTracks.forEach { opt ->
                            val isSelected = !subtitlesDisabled && opt.isSelected
                            TrackPickerRow(
                                label = opt.label,
                                selected = isSelected,
                                onClick = {
                                    manager.selectSubtitleTrack(opt)
                                    refreshTracksState()
                                    showTrackMenu = false
                                    resizeBanner = "Default subtitle: ${opt.label}"
                                    opt.preferenceKey?.let { key ->
                                        scope.launch(Dispatchers.IO) {
                                            runCatching {
                                                repository.setSubtitlePreference(currentItem.id, key)
                                            }
                                        }
                                    }
                                },
                            )
                        }
                    }

                    FilledTonalButton(
                        onClick = {
                            subtitleUploadLauncher.launch(arrayOf("*/*"))
                        },
                        enabled = !isUploadingSub,
                        shape = RoundedCornerShape(12.dp),
                        colors = ButtonDefaults.filledTonalButtonColors(
                            containerColor = CinemaColors.AccentCyan.copy(alpha = 0.22f),
                            contentColor = CinemaColors.AccentCyanBright,
                        ),
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(top = 4.dp),
                    ) {
                        if (isUploadingSub) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(16.dp),
                                strokeWidth = 2.dp,
                                color = CinemaColors.AccentCyanBright,
                            )
                            Spacer(Modifier.width(8.dp))
                            Text("Mengunggah subtitle...", style = MaterialTheme.typography.labelMedium)
                        } else {
                            Icon(
                                imageVector = Icons.Rounded.UploadFile,
                                contentDescription = null,
                                modifier = Modifier.size(17.dp),
                            )
                            Spacer(Modifier.width(6.dp))
                            Text(
                                text = "Upload .SRT / .VTT (Sinkron Semua Perangkat)",
                                style = MaterialTheme.typography.labelSmall,
                                fontWeight = FontWeight.SemiBold,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }

                    if (!isLiveStream && currentItem.subtitles.isNotEmpty()) {
                        HorizontalDivider(
                            color = CinemaColors.Border,
                            modifier = Modifier.padding(vertical = 4.dp),
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                text = "WAKTU SUBTITLE (CEPAT / LAMBAT)",
                                style = MaterialTheme.typography.labelSmall,
                                color = CinemaColors.AccentCyanBright,
                                fontWeight = FontWeight.Bold,
                            )
                            val offsetText = String.format(java.util.Locale.US, "%+.1f dtk", subtitleOffsetSecs)
                            Text(
                                text = offsetText,
                                style = MaterialTheme.typography.labelSmall,
                                color = if (kotlin.math.abs(subtitleOffsetSecs) >= 0.05) CinemaColors.AccentCyanBright else CinemaColors.TextSecondary,
                                fontWeight = FontWeight.Bold,
                            )
                        }
                        Text(
                            text = "Minus (-) tampil lebih cepat · Plus (+) tampil lebih lambat (untuk subtitle eksternal .SRT/.VTT)",
                            style = MaterialTheme.typography.labelSmall,
                            color = CinemaColors.TextMuted,
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            SubOffsetStepButton("-2s", Modifier.weight(1f)) { applySubtitleOffset(-2.0) }
                            SubOffsetStepButton("-0.5s", Modifier.weight(1f)) { applySubtitleOffset(-0.5) }
                            SubOffsetStepButton("-0.1s", Modifier.weight(1f)) { applySubtitleOffset(-0.1) }
                        }
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            SubOffsetStepButton("Reset", Modifier.weight(1f), highlight = kotlin.math.abs(subtitleOffsetSecs) >= 0.05) {
                                applySubtitleOffset(0.0, reset = true)
                            }
                            SubOffsetStepButton("+0.1s", Modifier.weight(1f)) { applySubtitleOffset(0.1) }
                            SubOffsetStepButton("+0.5s", Modifier.weight(1f)) { applySubtitleOffset(0.5) }
                            SubOffsetStepButton("+2s", Modifier.weight(1f)) { applySubtitleOffset(2.0) }
                        }
                    }

                    if (audioTracks.isNotEmpty()) {
                        HorizontalDivider(
                            color = CinemaColors.Border,
                            modifier = Modifier.padding(vertical = 4.dp),
                        )
                        Text(
                            text = "AUDIO",
                            style = MaterialTheme.typography.labelSmall,
                            color = CinemaColors.AccentCyanBright,
                            fontWeight = FontWeight.Bold,
                        )
                        audioTracks.forEach { opt ->
                            TrackPickerRow(
                                label = opt.label,
                                selected = opt.isSelected,
                                onClick = {
                                    manager.selectAudioTrack(opt)
                                    refreshTracksState()
                                    showTrackMenu = false
                                    resizeBanner = "Audio: ${opt.label}"
                                },
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun TrackPickerRow(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(
                if (selected) CinemaColors.AccentCyan.copy(alpha = 0.20f)
                else Color.White.copy(alpha = 0.05f)
            )
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = label,
            style = MaterialTheme.typography.bodySmall,
            fontWeight = if (selected) FontWeight.Bold else FontWeight.Normal,
            color = if (selected) CinemaColors.AccentCyanBright else Color.White,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        if (selected) {
            Spacer(Modifier.width(8.dp))
            Icon(
                imageVector = Icons.Rounded.Check,
                contentDescription = "Aktif",
                tint = CinemaColors.AccentCyanBright,
                modifier = Modifier.size(16.dp),
            )
        }
    }
}

@Composable
private fun SubOffsetStepButton(
    label: String,
    modifier: Modifier = Modifier,
    highlight: Boolean = false,
    onClick: () -> Unit,
) {
    Surface(
        onClick = onClick,
        color = if (highlight) CinemaColors.AccentCyan.copy(alpha = 0.24f) else Color.White.copy(alpha = 0.08f),
        shape = RoundedCornerShape(8.dp),
        border = BorderStroke(
            1.dp,
            if (highlight) CinemaColors.AccentCyan.copy(alpha = 0.6f) else CinemaColors.Border,
        ),
        modifier = modifier.height(34.dp),
    ) {
        Box(contentAlignment = Alignment.Center) {
            Text(
                text = label,
                style = MaterialTheme.typography.labelSmall,
                fontWeight = FontWeight.Bold,
                color = if (highlight) CinemaColors.AccentCyanBright else Color.White,
                maxLines = 1,
            )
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
