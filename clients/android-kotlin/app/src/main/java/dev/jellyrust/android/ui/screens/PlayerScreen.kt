package dev.jellyrust.android.ui.screens

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.ui.PlayerView
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.StreamMode
import dev.jellyrust.android.data.repository.JellyRustRepository
import dev.jellyrust.android.player.MediaPlayerManager
import kotlinx.coroutines.delay

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PlayerScreen(
    item: MediaItemDto,
    repository: JellyRustRepository,
    onClose: () -> Unit,
) {
    val context = LocalContext.current
    var streamMode by remember {
        mutableStateOf(
            if (item.container.lowercase() in setOf("mp4", "m4v", "webm", "mp3", "m4a")) {
                StreamMode.DIRECT
            } else {
                StreamMode.HLS
            }
        )
    }

    val manager = remember { MediaPlayerManager(context, repository) }

    LaunchedEffect(item.id, streamMode) {
        val resumePos = if (manager.currentPositionSeconds() > 1.0) {
            manager.currentPositionSeconds()
        } else {
            item.playbackPositionSecs
        }
        manager.loadItem(item, streamMode, resumePos)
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
            manager.release()
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(item.title, maxLines = 1) },
                navigationIcon = {
                    TextButton(onClick = onClose) { Text("Tutup") }
                },
                actions = {
                    TextButton(
                        onClick = {
                            streamMode = if (streamMode == StreamMode.DIRECT) StreamMode.HLS else StreamMode.DIRECT
                        }
                    ) {
                        Text(if (streamMode == StreamMode.DIRECT) "Direct Play" else "HLS")
                    }
                },
            )
        }
    ) { padding ->
        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
        ) {
            AndroidView(
                modifier = Modifier.fillMaxSize(),
                factory = { ctx ->
                    PlayerView(ctx).apply {
                        player = manager.exoPlayer
                        useController = true
                    }
                },
            )
        }
    }
}
