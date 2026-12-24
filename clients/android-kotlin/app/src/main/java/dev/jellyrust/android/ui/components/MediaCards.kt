package dev.jellyrust.android.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil.compose.SubcomposeAsyncImage
import coil.request.ImageRequest
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.SeriesDto
import dev.jellyrust.android.ui.theme.CinemaColors
import kotlin.math.abs

fun formatDuration(secs: Double?): String {
    if (secs == null || secs <= 0) return ""
    val total = secs.toLong()
    val h = total / 3600
    val m = (total % 3600) / 60
    return when {
        h > 0 -> "${h}j ${m}m"
        m > 0 -> "${m}m"
        else -> "${total} dtk"
    }
}

fun formatClock(secs: Double): String {
    val total = secs.coerceAtLeast(0.0).toLong()
    val h = total / 3600
    val m = (total % 3600) / 60
    val s = total % 60
    return if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%d:%02d".format(m, s)
}

fun formatResolution(width: Int?, height: Int?): String {
    val h = height ?: return ""
    return when {
        h >= 2000 || (width != null && width >= 3800) -> "4K"
        h >= 1000 -> "1080p"
        h >= 700 -> "720p"
        else -> "${h}p"
    }
}

fun formatBytes(bytes: Long): String {
    if (bytes <= 0) return ""
    val units = listOf("B", "KB", "MB", "GB", "TB")
    var v = bytes.toDouble()
    var i = 0
    while (v >= 1024 && i < units.lastIndex) {
        v /= 1024.0
        i++
    }
    return if (v >= 10 || i < 2) "${v.toInt()} ${units[i]}" else "%.1f %s".format(v, units[i])
}

fun episodeCode(item: MediaItemDto): String {
    val s = item.seasonNumber ?: return ""
    val e = item.episodeNumber ?: return ""
    return "S%02dE%02d".format(s, e)
}

fun displayItemTitle(item: MediaItemDto): String {
    val ep = episodeCode(item)
    return if (!item.seriesName.isNullOrBlank() && ep.isNotEmpty()) {
        val epName = item.episodeTitle?.takeIf { it.isNotBlank() }?.let { " — $it" } ?: ""
        "${item.seriesName} $ep$epName"
    } else {
        item.title
    }
}

fun progressFraction(item: MediaItemDto): Float {
    if (item.played) return 1f
    val dur = item.durationSecs ?: return 0f
    if (dur <= 0 || item.playbackPositionSecs <= 0) return 0f
    return (item.playbackPositionSecs / dur).toFloat().coerceIn(0.03f, 1f)
}

private val FallbackPalettes = listOf(
    listOf(Color(0xFF0E2A3B), Color(0xFF0A141E)),
    listOf(Color(0xFF2B1C12), Color(0xFF120D0A)),
    listOf(Color(0xFF112A24), Color(0xFF091412)),
    listOf(Color(0xFF281722), Color(0xFF110A10)),
    listOf(Color(0xFF1A2438), Color(0xFF0B1018)),
)

@Composable
fun CinemaPosterImage(
    url: String?,
    title: String,
    badgeLabel: String,
    modifier: Modifier = Modifier,
    showFallbackTitle: Boolean = true,
) {
    val palette = FallbackPalettes[abs(title.hashCode()) % FallbackPalettes.size]

    @Composable
    fun FallbackPoster() {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(Brush.linearGradient(palette))
                .padding(10.dp),
            contentAlignment = Alignment.BottomStart,
        ) {
            if (showFallbackTitle) {
                Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                    Text(
                        text = badgeLabel.uppercase(),
                        fontSize = 10.sp,
                        fontWeight = FontWeight.Bold,
                        color = CinemaColors.AccentCyanBright,
                        letterSpacing = 0.8.sp,
                        maxLines = 1,
                    )
                    Text(
                        text = title,
                        style = MaterialTheme.typography.titleSmall,
                        color = CinemaColors.TextPrimary,
                        maxLines = 3,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
    }

    Box(modifier = modifier) {
        if (url.isNullOrBlank()) {
            FallbackPoster()
        } else {
            SubcomposeAsyncImage(
                model = ImageRequest.Builder(LocalContext.current)
                    .data(url)
                    .crossfade(true)
                    .build(),
                contentDescription = title,
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize(),
                loading = { FallbackPoster() },
                error = { FallbackPoster() },
            )
        }
    }
}

@Composable
fun TechBadge(
    text: String,
    accent: Boolean = false,
    watched: Boolean = false,
) {
    val bg = when {
        watched -> CinemaColors.WatchedGreen.copy(alpha = 0.18f)
        accent -> CinemaColors.AccentCyan.copy(alpha = 0.2f)
        else -> Color.White.copy(alpha = 0.1f)
    }
    val fg = when {
        watched -> CinemaColors.WatchedGreen
        accent -> CinemaColors.AccentCyanBright
        else -> CinemaColors.TextPrimary
    }
    Surface(
        color = bg,
        shape = RoundedCornerShape(6.dp),
        border = BorderStroke(1.dp, fg.copy(alpha = 0.25f)),
    ) {
        Text(
            text = text,
            color = fg,
            style = MaterialTheme.typography.labelSmall,
            modifier = Modifier.padding(horizontal = 7.dp, vertical = 3.dp),
            maxLines = 1,
        )
    }
}

@Composable
fun PosterCard(
    item: MediaItemDto,
    posterUrl: String?,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val res = formatResolution(item.width, item.height)
    val pct = progressFraction(item)
    val subLine = listOfNotNull(
        episodeCode(item).takeIf { it.isNotEmpty() },
        formatDuration(item.durationSecs).takeIf { it.isNotEmpty() },
        item.container.uppercase().takeIf { it.isNotBlank() },
    ).joinToString(" · ")

    Column(
        modifier = modifier
            .clip(RoundedCornerShape(10.dp))
            .clickable(onClick = onClick),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .aspectRatio(2f / 3f)
                .clip(RoundedCornerShape(10.dp))
                .background(CinemaColors.SurfaceCard),
        ) {
            CinemaPosterImage(
                url = posterUrl,
                title = item.episodeTitle ?: item.title,
                badgeLabel = if (item.kind == "episode") "Episode" else "Movie",
                modifier = Modifier.fillMaxSize(),
            )

            // Top-right badge: Watched checkmark or resolution
            if (item.played) {
                Box(
                    modifier = Modifier
                        .align(Alignment.TopEnd)
                        .padding(6.dp)
                        .size(22.dp)
                        .clip(CircleShape)
                        .background(CinemaColors.WatchedGreen),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.Check,
                        contentDescription = "Ditonton",
                        tint = Color(0xFF04160B),
                        modifier = Modifier.size(14.dp),
                    )
                }
            } else if (res.isNotEmpty()) {
                Surface(
                    color = Color.Black.copy(alpha = 0.72f),
                    shape = RoundedCornerShape(5.dp),
                    modifier = Modifier
                        .align(Alignment.TopEnd)
                        .padding(6.dp),
                ) {
                    Text(
                        text = res,
                        color = CinemaColors.TextPrimary,
                        fontSize = 10.sp,
                        fontWeight = FontWeight.Bold,
                        modifier = Modifier.padding(horizontal = 5.dp, vertical = 2.dp),
                    )
                }
            }

            if (pct > 0f && pct < 1f) {
                Box(
                    modifier = Modifier
                        .align(Alignment.BottomCenter)
                        .fillMaxWidth()
                        .height(3.5.dp)
                        .background(Color.White.copy(alpha = 0.25f)),
                ) {
                    Box(
                        modifier = Modifier
                            .fillMaxHeight()
                            .fillMaxWidth(pct)
                            .background(CinemaColors.AccentCyan),
                    )
                }
            }
        }

        Column(modifier = Modifier.padding(horizontal = 2.dp)) {
            Text(
                text = item.episodeTitle ?: item.title,
                style = MaterialTheme.typography.titleSmall,
                color = CinemaColors.TextPrimary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (subLine.isNotEmpty()) {
                Text(
                    text = subLine,
                    style = MaterialTheme.typography.bodySmall,
                    color = CinemaColors.TextSecondary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
fun SeriesPosterCard(
    show: SeriesDto,
    posterUrl: String?,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(10.dp))
            .clickable(onClick = onClick),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .aspectRatio(2f / 3f)
                .clip(RoundedCornerShape(10.dp))
                .background(CinemaColors.SurfaceCard),
        ) {
            CinemaPosterImage(
                url = posterUrl,
                title = show.name,
                badgeLabel = "Serial TV",
                modifier = Modifier.fillMaxSize(),
            )
            Surface(
                color = Color.Black.copy(alpha = 0.76f),
                shape = RoundedCornerShape(6.dp),
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .padding(6.dp),
            ) {
                Text(
                    text = "${show.seasonCount}S · ${show.episodeCount} Ep",
                    color = CinemaColors.AccentCyanBright,
                    fontSize = 10.sp,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp),
                )
            }
        }

        Column(modifier = Modifier.padding(horizontal = 2.dp)) {
            Text(
                text = show.name,
                style = MaterialTheme.typography.titleSmall,
                color = CinemaColors.TextPrimary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = "${show.seasonCount} Season · ${show.episodeCount} Episode",
                style = MaterialTheme.typography.bodySmall,
                color = CinemaColors.TextSecondary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
fun ContinueWatchingCard(
    item: MediaItemDto,
    posterUrl: String?,
    onPlay: () -> Unit,
    onDetail: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val pct = progressFraction(item)
    val remaining = item.durationSecs?.let { (it - item.playbackPositionSecs).coerceAtLeast(0.0) }

    Surface(
        color = CinemaColors.SurfaceCard,
        shape = RoundedCornerShape(12.dp),
        border = BorderStroke(1.dp, CinemaColors.Border),
        modifier = modifier
            .width(248.dp)
            .clickable(onClick = onPlay),
    ) {
        Column {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .aspectRatio(16f / 9f),
            ) {
                CinemaPosterImage(
                    url = posterUrl,
                    title = displayItemTitle(item),
                    badgeLabel = episodeCode(item).ifEmpty { "Lanjutkan" },
                    modifier = Modifier.fillMaxSize(),
                    showFallbackTitle = false,
                )
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(
                            Brush.verticalGradient(
                                listOf(Color.Transparent, Color.Black.copy(alpha = 0.65f))
                            )
                        ),
                )
                Box(
                    modifier = Modifier
                        .align(Alignment.Center)
                        .size(44.dp)
                        .clip(CircleShape)
                        .background(Color.Black.copy(alpha = 0.62f))
                        .padding(2.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.PlayArrow,
                        contentDescription = "Putar",
                        tint = Color.White,
                        modifier = Modifier.size(28.dp),
                    )
                }
                Box(
                    modifier = Modifier
                        .align(Alignment.BottomCenter)
                        .fillMaxWidth()
                        .height(4.dp)
                        .background(Color.White.copy(alpha = 0.25f)),
                ) {
                    Box(
                        modifier = Modifier
                            .fillMaxHeight()
                            .fillMaxWidth(pct)
                            .background(CinemaColors.AccentCyan),
                    )
                }
            }
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable(onClick = onDetail)
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = displayItemTitle(item),
                        style = MaterialTheme.typography.titleSmall,
                        color = CinemaColors.TextPrimary,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        text = buildString {
                            append(formatClock(item.playbackPositionSecs))
                            if (remaining != null && remaining > 0) {
                                append(" · Sisa ${formatDuration(remaining)}")
                            }
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = CinemaColors.TextSecondary,
                        maxLines = 1,
                    )
                }
            }
        }
    }
}

@Composable
fun EpisodeRowCard(
    item: MediaItemDto,
    posterUrl: String?,
    onPlay: () -> Unit,
    onDetail: () -> Unit,
) {
    val pct = progressFraction(item)
    val res = formatResolution(item.width, item.height)

    Surface(
        color = CinemaColors.SurfaceCard,
        shape = RoundedCornerShape(12.dp),
        border = BorderStroke(1.dp, CinemaColors.Border),
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onPlay),
    ) {
        Row(
            modifier = Modifier.padding(10.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                modifier = Modifier
                    .width(132.dp)
                    .aspectRatio(16f / 9f)
                    .clip(RoundedCornerShape(8.dp)),
            ) {
                CinemaPosterImage(
                    url = posterUrl,
                    title = item.episodeTitle ?: item.title,
                    badgeLabel = episodeCode(item).ifEmpty { "EP" },
                    modifier = Modifier.fillMaxSize(),
                    showFallbackTitle = false,
                )
                Box(
                    modifier = Modifier
                        .align(Alignment.Center)
                        .size(34.dp)
                        .clip(CircleShape)
                        .background(Color.Black.copy(alpha = 0.65f)),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.PlayArrow,
                        contentDescription = "Putar episode",
                        tint = Color.White,
                        modifier = Modifier.size(22.dp),
                    )
                }
                if (pct > 0f) {
                    Box(
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .fillMaxWidth()
                            .height(3.dp)
                            .background(Color.White.copy(alpha = 0.25f)),
                    ) {
                        Box(
                            modifier = Modifier
                                .fillMaxHeight()
                                .fillMaxWidth(pct)
                                .background(if (item.played) CinemaColors.WatchedGreen else CinemaColors.AccentCyan),
                        )
                    }
                }
            }

            Column(
                modifier = Modifier
                    .weight(1f)
                    .clickable(onClick = onDetail),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Text(
                    text = buildString {
                        append(episodeCode(item).ifEmpty { "Episode" })
                        if (item.played) append(" · ✓ Ditonton")
                    },
                    style = MaterialTheme.typography.labelSmall,
                    color = if (item.played) CinemaColors.WatchedGreen else CinemaColors.AccentCyanBright,
                )
                Text(
                    text = item.episodeTitle ?: item.title,
                    style = MaterialTheme.typography.titleSmall,
                    color = CinemaColors.TextPrimary,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Row(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    val dur = formatDuration(item.durationSecs)
                    if (dur.isNotEmpty()) {
                        Text(dur, style = MaterialTheme.typography.bodySmall, color = CinemaColors.TextSecondary)
                    }
                    if (res.isNotEmpty()) {
                        TechBadge(res)
                    }
                    if (item.subtitles.isNotEmpty()) {
                        TechBadge("${item.subtitles.size} Sub", watched = true)
                    }
                }
            }
        }
    }
}
