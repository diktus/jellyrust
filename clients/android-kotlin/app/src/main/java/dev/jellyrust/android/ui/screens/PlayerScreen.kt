package dev.jellyrust.android.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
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
import androidx.media3.common.Player
import androidx.media3.ui.PlayerView
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.StreamMode
import dev.jellyrust.android.data.repository.JellyRustRepository
import dev.jellyrust.android.player.MediaPlayerManager
import dev.jellyrust.android.ui.components.displayItemTitle
import dev.jellyrust.android.ui.components.formatResolution
import dev.jellyrust.android.ui.theme.CinemaColors
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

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
    val manager = remember { MediaPlayerManager(context, repository) }

    LaunchedEffect(item.id, streamMode) {
        val resumePos = when {
            manager.currentPositionSeconds() > 2.0 -> manager.currentPositionSeconds()
            resume && !item.played -> item.playbackPositionSecs
            else -> 0.0
        }
        manager.loadItem(item, streamMode, resumePos)
    }

    // Listen for playback end to sync & auto-advance to next episode
    DisposableEffect(item.id, nextQueue) {
        val listener = object : Player.Listener {
            override fun onPlaybackStateChanged(playbackState: Int) {
                if (playbackState == Player.STATE_ENDED) {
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
                        listOf(Color.Black.copy(alpha = 0.82f), Color.Transparent)
                    )
                )
                .statusBarsPadding()
                .padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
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
                    formatResolution(item.width, item.height).takeIf { it.isNotEmpty() },
                    item.container.uppercase(),
                    if (streamMode == StreamMode.DIRECT) "Direct Play" else "HLS",
                ).joinToString(" · ")
                Text(
                    text = tech,
                    style = MaterialTheme.typography.labelSmall,
                    color = CinemaColors.TextSecondary,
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
    }
}
