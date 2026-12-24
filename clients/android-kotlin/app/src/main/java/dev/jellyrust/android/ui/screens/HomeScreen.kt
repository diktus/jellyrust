package dev.jellyrust.android.ui.screens

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.jellyrust.android.data.model.LibraryDto
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.SeriesDetailDto
import dev.jellyrust.android.data.model.SeriesDto

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HomeScreen(
    username: String,
    libraries: List<LibraryDto>,
    selectedLibraryId: String?,
    showingShowsTab: Boolean,
    shows: List<SeriesDto>,
    activeSeriesDetail: SeriesDetailDto?,
    selectedSeasonNumber: Int,
    resumeItems: List<MediaItemDto>,
    items: List<MediaItemDto>,
    onSelectLibrary: (String?) -> Unit,
    onSelectShowsTab: () -> Unit,
    onOpenSeries: (String) -> Unit,
    onSelectSeason: (Int) -> Unit,
    onBackToShows: () -> Unit,
    onRefreshThumb: (String) -> Unit,
    onPlayItem: (MediaItemDto) -> Unit,
    onLogout: () -> Unit,
) {
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("JellyRust · $username") },
                actions = {
                    TextButton(onClick = onLogout) { Text("Keluar") }
                },
            )
        }
    ) { padding ->
        LazyColumn(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            item {
                LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    item {
                        FilterChip(
                            selected = !showingShowsTab && selectedLibraryId == null,
                            onClick = { onSelectLibrary(null) },
                            label = { Text("Semua") },
                        )
                    }
                    item {
                        FilterChip(
                            selected = showingShowsTab,
                            onClick = onSelectShowsTab,
                            label = { Text("TV Shows & Seasons") },
                        )
                    }
                    items(libraries) { lib ->
                        FilterChip(
                            selected = !showingShowsTab && selectedLibraryId == lib.id,
                            onClick = { onSelectLibrary(lib.id) },
                            label = { Text("${lib.name} (${lib.itemCount})") },
                        )
                    }
                }
            }

            if (showingShowsTab && activeSeriesDetail != null) {
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton(onClick = onBackToShows) { Text("← Semua TV Shows") }
                        Text(activeSeriesDetail.series.name, style = MaterialTheme.typography.titleLarge)
                        activeSeriesDetail.series.overview?.let { ov ->
                            Text(
                                ov,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            items(activeSeriesDetail.seasons) { season ->
                                FilterChip(
                                    selected = season.seasonNumber == selectedSeasonNumber,
                                    onClick = { onSelectSeason(season.seasonNumber) },
                                    label = { Text("${season.name} (${season.episodeCount})") },
                                )
                            }
                        }
                    }
                }
                val episodes = activeSeriesDetail.seasons
                    .firstOrNull { it.seasonNumber == selectedSeasonNumber }
                    ?.episodes
                    .orEmpty()
                items(episodes) { ep ->
                    MediaItemCard(
                        item = ep,
                        modifier = Modifier.fillMaxWidth(),
                        onRefreshThumb = { onRefreshThumb(ep.id) },
                        onClick = { onPlayItem(ep) },
                    )
                }
            } else if (showingShowsTab) {
                item {
                    Text("TV Shows", style = MaterialTheme.typography.titleMedium)
                }
                items(shows) { show ->
                    Card(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable { onOpenSeries(show.id) },
                        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
                    ) {
                        Column(modifier = Modifier.padding(14.dp)) {
                            Text(show.name, style = MaterialTheme.typography.titleSmall)
                            Spacer(Modifier.height(4.dp))
                            Text(
                                "${show.seasonCount} Season · ${show.episodeCount} Episode",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.primary,
                            )
                            show.overview?.let {
                                Spacer(Modifier.height(4.dp))
                                Text(
                                    it,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                    }
                }
            } else {
                if (resumeItems.isNotEmpty() && selectedLibraryId == null) {
                    item {
                        Text("Lanjutkan Menonton", style = MaterialTheme.typography.titleMedium)
                        Spacer(Modifier.height(8.dp))
                        LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            items(resumeItems) { item ->
                                MediaItemCard(
                                    item = item,
                                    modifier = Modifier.width(230.dp),
                                    onRefreshThumb = { onRefreshThumb(item.id) },
                                    onClick = { onPlayItem(item) },
                                )
                            }
                        }
                    }
                }

                item {
                    Text("Katalog Media", style = MaterialTheme.typography.titleMedium)
                }

                items(items) { item ->
                    MediaItemCard(
                        item = item,
                        modifier = Modifier.fillMaxWidth(),
                        onRefreshThumb = { onRefreshThumb(item.id) },
                        onClick = { onPlayItem(item) },
                    )
                }
            }
        }
    }
}

@Composable
private fun MediaItemCard(
    item: MediaItemDto,
    modifier: Modifier = Modifier,
    onRefreshThumb: () -> Unit,
    onClick: () -> Unit,
) {
    Card(
        modifier = modifier.clickable(onClick = onClick),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
    ) {
        Column(modifier = Modifier.padding(14.dp)) {
            Text(
                text = item.title,
                style = MaterialTheme.typography.titleSmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Spacer(Modifier.height(4.dp))
            val epTag = if (item.seasonNumber != null && item.episodeNumber != null) {
                "S${item.seasonNumber.toString().padStart(2, '0')}E${item.episodeNumber.toString().padStart(2, '0')} · "
            } else ""
            val res = if (item.width != null && item.height != null) "${item.width}x${item.height}" else item.container.uppercase()
            val subText = if (item.subtitles.isNotEmpty()) " · ${item.subtitles.size} sub" else ""
            Text(
                text = "$epTag${item.kind.uppercase()} · $res$subText",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            val dur = item.durationSecs
            if (dur != null && dur > 0 && item.playbackPositionSecs > 0) {
                Spacer(Modifier.height(8.dp))
                LinearProgressIndicator(
                    progress = { (item.playbackPositionSecs / dur).toFloat().coerceIn(0f, 1f) },
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            if (!item.hasPoster) {
                Spacer(Modifier.height(6.dp))
                TextButton(onClick = onRefreshThumb, contentPadding = PaddingValues(0.dp)) {
                    Text("Extract Thumbnail", style = MaterialTheme.typography.labelSmall)
                }
            }
        }
    }
}
