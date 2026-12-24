package dev.jellyrust.android.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Replay
import androidx.compose.material.icons.rounded.Subtitles
import androidx.compose.material.icons.rounded.Tv
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.ui.components.*
import dev.jellyrust.android.ui.theme.CinemaColors

@Composable
fun ItemDetailScreen(
    item: MediaItemDto,
    posterUrl: String?,
    isAdmin: Boolean,
    onBack: () -> Unit,
    onPlay: (resume: Boolean) -> Unit,
    onToggleWatched: () -> Unit,
    onRefreshArtwork: () -> Unit,
    onOpenSeries: ((String) -> Unit)?,
) {
    val hasResume = item.playbackPositionSecs > 10.0 && !item.played
    val res = formatResolution(item.width, item.height)
    val dur = formatDuration(item.durationSecs)
    val size = formatBytes(item.sizeBytes)

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(CinemaColors.Canvas)
            .verticalScroll(rememberScrollState())
            .navigationBarsPadding(),
    ) {
        // Full-bleed Netflix/Emby Backdrop Header
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(370.dp),
        ) {
            CinemaPosterImage(
                url = posterUrl,
                title = displayItemTitle(item),
                badgeLabel = if (item.kind == "episode") "Episode" else "Movie",
                modifier = Modifier.fillMaxSize(),
                showFallbackTitle = false,
            )

            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(
                        Brush.verticalGradient(
                            colorStops = arrayOf(
                                0.0f to Color.Black.copy(alpha = 0.55f),
                                0.45f to Color.Black.copy(alpha = 0.25f),
                                0.82f to CinemaColors.Canvas.copy(alpha = 0.88f),
                                1.0f to CinemaColors.Canvas,
                            )
                        )
                    ),
            )

            // Floating top navigation bar
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .statusBarsPadding()
                    .padding(horizontal = 14.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(
                    onClick = onBack,
                    modifier = Modifier
                        .size(40.dp)
                        .clip(CircleShape)
                        .background(Color.Black.copy(alpha = 0.55f)),
                ) {
                    Icon(
                        imageVector = Icons.AutoMirrored.Rounded.ArrowBack,
                        contentDescription = "Kembali",
                        tint = Color.White,
                    )
                }

                if (isAdmin) {
                    IconButton(
                        onClick = onRefreshArtwork,
                        modifier = Modifier
                            .size(40.dp)
                            .clip(CircleShape)
                            .background(Color.Black.copy(alpha = 0.55f)),
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.Refresh,
                            contentDescription = "Refresh Poster",
                            tint = Color.White,
                        )
                    }
                }
            }

            // Title & Badges at bottom of backdrop
            Column(
                modifier = Modifier
                    .align(Alignment.BottomStart)
                    .padding(horizontal = 18.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                val ep = episodeCode(item)
                if (ep.isNotEmpty()) {
                    Text(
                        text = "${item.seriesName ?: "Serial TV"} · $ep".uppercase(),
                        style = MaterialTheme.typography.labelSmall,
                        color = CinemaColors.AccentCyanBright,
                    )
                }
                Text(
                    text = item.episodeTitle ?: item.title,
                    style = MaterialTheme.typography.headlineMedium,
                    color = CinemaColors.TextPrimary,
                )
                Row(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (res.isNotEmpty()) TechBadge(res, accent = true)
                    if (dur.isNotEmpty()) TechBadge(dur)
                    TechBadge(item.container.uppercase())
                    item.videoCodec?.takeIf { it.isNotBlank() }?.let { TechBadge(it.uppercase()) }
                    if (item.played) TechBadge("✓ Ditonton", watched = true)
                }
            }
        }

        // Body Actions & Info
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 18.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            // Netflix-style crisp white primary Play button
            Button(
                onClick = { onPlay(hasResume) },
                shape = RoundedCornerShape(10.dp),
                colors = ButtonDefaults.buttonColors(
                    containerColor = Color.White,
                    contentColor = Color(0xFF0A0D12),
                ),
                modifier = Modifier
                    .fillMaxWidth()
                    .height(50.dp),
            ) {
                Icon(Icons.Rounded.PlayArrow, contentDescription = null, modifier = Modifier.size(24.dp))
                Spacer(Modifier.width(6.dp))
                Text(
                    text = if (hasResume) "Lanjutkan (${formatClock(item.playbackPositionSecs)})" else "Putar Sekarang",
                    fontWeight = FontWeight.Bold,
                )
            }

            if (hasResume) {
                OutlinedButton(
                    onClick = { onPlay(false) },
                    shape = RoundedCornerShape(10.dp),
                    border = BorderStroke(1.dp, CinemaColors.Border),
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(46.dp),
                ) {
                    Icon(Icons.Rounded.Replay, contentDescription = null, tint = CinemaColors.TextPrimary, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(8.dp))
                    Text("Putar dari Awal", color = CinemaColors.TextPrimary)
                }
            }

            // Overview
            Text(
                text = item.overview?.takeIf { it.isNotBlank() }
                    ?: "Direct Play HTTP 206 Range streaming langsung dari JellyRust STB & Google Drive.",
                style = MaterialTheme.typography.bodyMedium,
                color = CinemaColors.TextSecondary,
            )

            // Secondary Action Strip
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Surface(
                    onClick = onToggleWatched,
                    color = CinemaColors.Surface,
                    shape = RoundedCornerShape(12.dp),
                    border = BorderStroke(1.dp, CinemaColors.Border),
                    modifier = Modifier.weight(1f),
                ) {
                    Column(
                        modifier = Modifier.padding(vertical = 12.dp, horizontal = 8.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.CheckCircle,
                            contentDescription = null,
                            tint = if (item.played) CinemaColors.WatchedGreen else CinemaColors.TextSecondary,
                        )
                        Text(
                            text = if (item.played) "Sudah Ditonton" else "Tandai Selesai",
                            style = MaterialTheme.typography.labelSmall,
                            color = CinemaColors.TextPrimary,
                        )
                    }
                }

                if (item.seriesId != null && onOpenSeries != null) {
                    Surface(
                        onClick = { onOpenSeries(item.seriesId) },
                        color = CinemaColors.Surface,
                        shape = RoundedCornerShape(12.dp),
                        border = BorderStroke(1.dp, CinemaColors.Border),
                        modifier = Modifier.weight(1f),
                    ) {
                        Column(
                            modifier = Modifier.padding(vertical = 12.dp, horizontal = 8.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.Tv,
                                contentDescription = null,
                                tint = CinemaColors.AccentCyanBright,
                            )
                            Text(
                                text = "Semua Season",
                                style = MaterialTheme.typography.labelSmall,
                                color = CinemaColors.TextPrimary,
                            )
                        }
                    }
                }
            }

            // Technical Info & Subtitles Card
            Surface(
                color = CinemaColors.Surface,
                shape = RoundedCornerShape(14.dp),
                border = BorderStroke(1.dp, CinemaColors.Border),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(
                    modifier = Modifier.padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        text = "Info Codec, Media & Subtitle",
                        style = MaterialTheme.typography.titleSmall,
                        color = CinemaColors.TextPrimary,
                    )
                    val bitrateText = item.bitrate?.takeIf { it > 0 }?.let { bps ->
                        if (bps >= 1_000_000L) String.format("%.1f Mbps", bps / 1_000_000.0) else "${bps / 1000L} kbps"
                    }
                    val techSummary = listOfNotNull(
                        "Container: ${item.container.uppercase()}",
                        item.videoCodec?.takeIf { it.isNotBlank() }?.let { "Video: ${it.uppercase()}" },
                        item.audioCodec?.takeIf { it.isNotBlank() }?.let { "Audio: ${it.uppercase()}" },
                        bitrateText?.let { "Bitrate: $it" },
                        size.takeIf { it.isNotEmpty() }?.let { "Ukuran: $it" },
                    ).joinToString(" · ")
                    Text(
                        text = techSummary,
                        style = MaterialTheme.typography.bodySmall,
                        color = CinemaColors.TextSecondary,
                    )

                    if (item.subtitles.isNotEmpty()) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.Subtitles,
                                contentDescription = null,
                                tint = CinemaColors.WatchedGreen,
                                modifier = Modifier.size(16.dp),
                            )
                            Text(
                                text = item.subtitles.joinToString(", ") { it.title.ifBlank { it.language.uppercase() } },
                                style = MaterialTheme.typography.bodySmall,
                                color = CinemaColors.TextPrimary,
                            )
                        }
                    }
                }
            }

            Spacer(Modifier.height(16.dp))
        }
    }
}
