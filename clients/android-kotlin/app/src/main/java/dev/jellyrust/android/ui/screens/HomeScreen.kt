package dev.jellyrust.android.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.rounded.Logout
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.LiveTv
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Public
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Tv
import androidx.compose.material.icons.rounded.VideoLibrary
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil.compose.AsyncImage
import dev.jellyrust.android.data.model.IptvCategoryDto
import dev.jellyrust.android.data.model.IptvChannelDto
import dev.jellyrust.android.data.model.LibraryDto
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.SeriesDetailDto
import dev.jellyrust.android.data.model.SeriesDto
import dev.jellyrust.android.ui.components.*
import dev.jellyrust.android.ui.theme.CinemaColors

enum class MainTab(val label: String) {
    HOME("Beranda"),
    LIBRARY("Pustaka"),
    SHOWS("Serial"),
    IPTV("Live TV"),
    SEARCH("Cari"),
}

@Composable
fun HomeScreen(
    username: String,
    isAdmin: Boolean,
    serverName: String,
    activeTab: MainTab,
    libraries: List<LibraryDto>,
    selectedLibraryId: String?,
    selectedIptvLibraryId: String?,
    shows: List<SeriesDto>,
    activeSeriesDetail: SeriesDetailDto?,
    selectedSeasonNumber: Int,
    resumeItems: List<MediaItemDto>,
    allItems: List<MediaItemDto>,
    searchQuery: String,
    searchItems: List<MediaItemDto>,
    searchShows: List<SeriesDto>,
    iptvChannels: List<IptvChannelDto>,
    iptvCategories: List<IptvCategoryDto>,
    iptvCountries: List<IptvCategoryDto>,
    iptvTotalCount: Long,
    iptvSelectedCategory: String,
    iptvSelectedCountry: String,
    iptvSearchQuery: String,
    iptvHideOffline: Boolean,
    iptvOnlineOnly: Boolean,
    isLoadingIptv: Boolean,
    iptvHasLoaded: Boolean,
    iptvError: String?,
    isCheckingIptvStatus: Boolean,
    isScanning: Boolean,
    statusBanner: String?,
    posterUrlFor: (String?) -> String?,
    onSelectTab: (MainTab) -> Unit,
    onSelectLibrary: (String?) -> Unit,
    onSelectIptvLibrary: (String?) -> Unit,
    onOpenSeries: (String) -> Unit,
    onSelectSeason: (Int) -> Unit,
    onBackToShows: () -> Unit,
    onOpenItemDetail: (MediaItemDto) -> Unit,
    onPlayItem: (MediaItemDto, Boolean, List<MediaItemDto>) -> Unit,
    onSearchQueryChange: (String) -> Unit,
    onIptvCategoryChange: (String) -> Unit,
    onIptvCountryChange: (String) -> Unit,
    onIptvSearchChange: (String) -> Unit,
    onIptvHideOfflineChange: (Boolean) -> Unit,
    onIptvOnlineOnlyChange: (Boolean) -> Unit,
    onIptvLoadMore: () -> Unit,
    onIptvRetry: () -> Unit,
    onPlayIptvChannel: (IptvChannelDto) -> Unit,
    onCheckIptvStatus: () -> Unit,
    onScanIptv: () -> Unit,
    onScanAll: () -> Unit,
    onScanLibrary: (String) -> Unit,
    onRefreshShowArtwork: (String) -> Unit,
    onLogout: () -> Unit,
) {
    val iptvLibraries = remember(libraries) {
        libraries.filter { it.kind.equals("iptv", ignoreCase = true) }
    }

    Scaffold(
        containerColor = CinemaColors.Canvas,
        bottomBar = {
            NavigationBar(
                containerColor = CinemaColors.Surface.copy(alpha = 0.96f),
                tonalElevation = 0.dp,
            ) {
                NavigationBarItem(
                    selected = activeTab == MainTab.HOME,
                    onClick = { onSelectTab(MainTab.HOME) },
                    icon = { Icon(Icons.Rounded.Home, contentDescription = null) },
                    label = { Text(MainTab.HOME.label, maxLines = 1) },
                    colors = navBarItemColors(),
                )
                NavigationBarItem(
                    selected = activeTab == MainTab.LIBRARY,
                    onClick = { onSelectTab(MainTab.LIBRARY) },
                    icon = { Icon(Icons.Rounded.VideoLibrary, contentDescription = null) },
                    label = { Text(MainTab.LIBRARY.label, maxLines = 1) },
                    colors = navBarItemColors(),
                )
                NavigationBarItem(
                    selected = activeTab == MainTab.SHOWS,
                    onClick = { onSelectTab(MainTab.SHOWS) },
                    icon = { Icon(Icons.Rounded.Tv, contentDescription = null) },
                    label = { Text(MainTab.SHOWS.label, maxLines = 1) },
                    colors = navBarItemColors(),
                )
                NavigationBarItem(
                    selected = activeTab == MainTab.IPTV,
                    onClick = { onSelectTab(MainTab.IPTV) },
                    icon = { Icon(Icons.Rounded.LiveTv, contentDescription = null) },
                    label = { Text(MainTab.IPTV.label, maxLines = 1) },
                    colors = navBarItemColors(),
                )
                NavigationBarItem(
                    selected = activeTab == MainTab.SEARCH,
                    onClick = { onSelectTab(MainTab.SEARCH) },
                    icon = { Icon(Icons.Rounded.Search, contentDescription = null) },
                    label = { Text(MainTab.SEARCH.label, maxLines = 1) },
                    colors = navBarItemColors(),
                )
            }
        },
    ) { innerPadding ->
        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(bottom = innerPadding.calculateBottomPadding()),
        ) {
            when (activeTab) {
                MainTab.HOME -> NetflixHomeTab(
                    username = username,
                    isAdmin = isAdmin,
                    serverName = serverName,
                    libraries = libraries,
                    shows = shows,
                    resumeItems = resumeItems,
                    allItems = allItems,
                    isScanning = isScanning,
                    posterUrlFor = posterUrlFor,
                    onOpenLibrary = { libId ->
                        onSelectLibrary(libId)
                        onSelectTab(MainTab.LIBRARY)
                    },
                    onOpenIptv = { libId ->
                        onSelectIptvLibrary(libId)
                        onSelectTab(MainTab.IPTV)
                    },
                    onOpenSeries = { sid ->
                        onSelectTab(MainTab.SHOWS)
                        onOpenSeries(sid)
                    },
                    onOpenItemDetail = onOpenItemDetail,
                    onPlayItem = { item, resume -> onPlayItem(item, resume, emptyList()) },
                    onScanAll = onScanAll,
                    onLogout = onLogout,
                )

                MainTab.LIBRARY -> LibraryGridTab(
                    libraries = libraries,
                    selectedLibraryId = selectedLibraryId,
                    allItems = allItems,
                    shows = shows,
                    isAdmin = isAdmin,
                    isScanning = isScanning,
                    posterUrlFor = posterUrlFor,
                    onSelectLibrary = onSelectLibrary,
                    onOpenItemDetail = onOpenItemDetail,
                    onOpenSeries = { sid ->
                        onSelectTab(MainTab.SHOWS)
                        onOpenSeries(sid)
                    },
                    onScanLibrary = onScanLibrary,
                )

                MainTab.SHOWS -> {
                    if (activeSeriesDetail != null) {
                        SeriesDetailView(
                            detail = activeSeriesDetail,
                            selectedSeasonNumber = selectedSeasonNumber,
                            isAdmin = isAdmin,
                            posterUrlFor = posterUrlFor,
                            onBack = onBackToShows,
                            onSelectSeason = onSelectSeason,
                            onPlayEpisode = { ep, queue ->
                                onPlayItem(ep, ep.playbackPositionSecs > 10.0 && !ep.played, queue)
                            },
                            onOpenEpisodeDetail = onOpenItemDetail,
                            onRefreshArtwork = { onRefreshShowArtwork(activeSeriesDetail.series.id) },
                        )
                    } else {
                        ShowsGridTab(
                            shows = shows,
                            posterUrlFor = posterUrlFor,
                            onOpenSeries = onOpenSeries,
                        )
                    }
                }

                MainTab.IPTV -> IptvTab(
                    iptvLibraries = iptvLibraries,
                    selectedIptvLibraryId = selectedIptvLibraryId,
                    onSelectIptvLibrary = onSelectIptvLibrary,
                    channels = iptvChannels,
                    categories = iptvCategories,
                    countries = iptvCountries,
                    totalCount = iptvTotalCount,
                    selectedCategory = iptvSelectedCategory,
                    selectedCountry = iptvSelectedCountry,
                    searchQuery = iptvSearchQuery,
                    hideOffline = iptvHideOffline,
                    onlineOnly = iptvOnlineOnly,
                    isLoading = isLoadingIptv,
                    hasLoaded = iptvHasLoaded,
                    errorMessage = iptvError,
                    isCheckingStatus = isCheckingIptvStatus,
                    isAdmin = isAdmin,
                    isScanning = isScanning,
                    onCategoryChange = onIptvCategoryChange,
                    onCountryChange = onIptvCountryChange,
                    onSearchChange = onIptvSearchChange,
                    onHideOfflineChange = onIptvHideOfflineChange,
                    onOnlineOnlyChange = onIptvOnlineOnlyChange,
                    onLoadMore = onIptvLoadMore,
                    onRetry = onIptvRetry,
                    onPlayChannel = onPlayIptvChannel,
                    onCheckStatus = onCheckIptvStatus,
                    onScanIptv = onScanIptv,
                )

                MainTab.SEARCH -> SearchTab(
                    query = searchQuery,
                    items = searchItems,
                    shows = searchShows,
                    posterUrlFor = posterUrlFor,
                    onQueryChange = onSearchQueryChange,
                    onOpenItemDetail = onOpenItemDetail,
                    onOpenSeries = { sid ->
                        onSelectTab(MainTab.SHOWS)
                        onOpenSeries(sid)
                    },
                )
            }

            if (!statusBanner.isNullOrBlank()) {
                Surface(
                    color = CinemaColors.SurfaceElevated,
                    shape = RoundedCornerShape(12.dp),
                    border = BorderStroke(1.dp, CinemaColors.AccentCyan.copy(alpha = 0.45f)),
                    modifier = Modifier
                        .align(Alignment.BottomCenter)
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                ) {
                    Text(
                        text = statusBanner,
                        style = MaterialTheme.typography.bodySmall,
                        color = CinemaColors.TextPrimary,
                        modifier = Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun navBarItemColors() = NavigationBarItemDefaults.colors(
    selectedIconColor = CinemaColors.AccentCyanBright,
    selectedTextColor = CinemaColors.AccentCyanBright,
    indicatorColor = CinemaColors.AccentCyan.copy(alpha = 0.16f),
    unselectedIconColor = CinemaColors.TextSecondary,
    unselectedTextColor = CinemaColors.TextSecondary,
)

@Composable
private fun NetflixHomeTab(
    username: String,
    isAdmin: Boolean,
    serverName: String,
    libraries: List<LibraryDto>,
    shows: List<SeriesDto>,
    resumeItems: List<MediaItemDto>,
    allItems: List<MediaItemDto>,
    isScanning: Boolean,
    posterUrlFor: (String?) -> String?,
    onOpenLibrary: (String) -> Unit,
    onOpenIptv: (String?) -> Unit,
    onOpenSeries: (String) -> Unit,
    onOpenItemDetail: (MediaItemDto) -> Unit,
    onPlayItem: (MediaItemDto, Boolean) -> Unit,
    onScanAll: () -> Unit,
    onLogout: () -> Unit,
) {
    val heroItem = resumeItems.firstOrNull()
        ?: allItems.firstOrNull { it.kind == "movie" && it.hasPoster }
        ?: allItems.firstOrNull { it.kind == "movie" }
        ?: allItems.firstOrNull()
    val heroShow = if (heroItem == null) shows.firstOrNull() else null
    val mediaLibraries = remember(libraries) {
        libraries
            .filterNot { it.kind.equals("iptv", ignoreCase = true) }
            .sortedBy {
                when (it.kind.lowercase()) {
                    "movies" -> 0
                    "shows" -> 1
                    else -> 2
                }
            }
    }
    val iptvLibraries = remember(libraries) {
        libraries.filter { it.kind.equals("iptv", ignoreCase = true) }
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(bottom = 28.dp),
        verticalArrangement = Arrangement.spacedBy(22.dp),
    ) {
        // 1. Full-Bleed Netflix-style Hero Spotlight + Top Brand Chrome
        item {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(455.dp),
            ) {
                when {
                    heroItem != null -> {
                        CinemaPosterImage(
                            url = posterUrlFor(heroItem.posterUrl),
                            title = displayItemTitle(heroItem),
                            badgeLabel = "Pilihan",
                            modifier = Modifier.fillMaxSize(),
                            showFallbackTitle = false,
                        )
                    }
                    heroShow != null -> {
                        CinemaPosterImage(
                            url = posterUrlFor(heroShow.posterUrl),
                            title = heroShow.name,
                            badgeLabel = "Serial TV",
                            modifier = Modifier.fillMaxSize(),
                            showFallbackTitle = false,
                        )
                    }
                    else -> {
                        Box(
                            modifier = Modifier
                                .fillMaxSize()
                                .background(
                                    Brush.verticalGradient(
                                        listOf(Color(0xFF0C2230), CinemaColors.Canvas)
                                    )
                                ),
                        )
                    }
                }

                // Multi-stop cinema scrim
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(
                            Brush.verticalGradient(
                                colorStops = arrayOf(
                                    0.0f to Color.Black.copy(alpha = 0.72f),
                                    0.24f to Color.Black.copy(alpha = 0.18f),
                                    0.60f to CinemaColors.Canvas.copy(alpha = 0.48f),
                                    0.86f to CinemaColors.Canvas.copy(alpha = 0.94f),
                                    1.0f to CinemaColors.Canvas,
                                )
                            )
                        ),
                )

                // Translucent Top App Bar
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .statusBarsPadding()
                        .padding(horizontal = 16.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(9.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(32.dp)
                                .clip(RoundedCornerShape(9.dp))
                                .background(
                                    Brush.linearGradient(
                                        listOf(CinemaColors.AccentCyanBright, Color(0xFF0070A0))
                                    )
                                ),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.PlayArrow,
                                contentDescription = null,
                                tint = Color(0xFF03131B),
                                modifier = Modifier.size(20.dp),
                            )
                        }
                        Column {
                            Text(
                                text = "JellyRust",
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.ExtraBold,
                                color = Color.White,
                            )
                            Text(
                                text = serverName,
                                style = MaterialTheme.typography.labelSmall,
                                color = CinemaColors.TextSecondary,
                                maxLines = 1,
                            )
                        }
                    }

                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        if (isAdmin) {
                            IconButton(
                                onClick = onScanAll,
                                enabled = !isScanning,
                                modifier = Modifier
                                    .size(36.dp)
                                    .clip(CircleShape)
                                    .background(Color.Black.copy(alpha = 0.45f)),
                            ) {
                                if (isScanning) {
                                    CircularProgressIndicator(
                                        strokeWidth = 2.dp,
                                        color = CinemaColors.AccentCyanBright,
                                        modifier = Modifier.size(16.dp),
                                    )
                                } else {
                                    Icon(
                                        imageVector = Icons.Rounded.Refresh,
                                        contentDescription = "Scan semua library",
                                        tint = Color.White,
                                        modifier = Modifier.size(19.dp),
                                    )
                                }
                            }
                        }

                        Surface(
                            color = Color.Black.copy(alpha = 0.45f),
                            shape = CircleShape,
                            border = BorderStroke(1.dp, Color.White.copy(alpha = 0.14f)),
                        ) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier.padding(start = 10.dp, end = 4.dp, top = 3.dp, bottom = 3.dp),
                            ) {
                                Text(
                                    text = username,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = Color.White,
                                )
                                IconButton(
                                    onClick = onLogout,
                                    modifier = Modifier.size(28.dp),
                                ) {
                                    Icon(
                                        imageVector = Icons.AutoMirrored.Rounded.Logout,
                                        contentDescription = "Keluar",
                                        tint = CinemaColors.TextSecondary,
                                        modifier = Modifier.size(16.dp),
                                    )
                                }
                            }
                        }
                    }
                }

                // Hero Spotlight Content at Bottom
                Column(
                    modifier = Modifier
                        .align(Alignment.BottomStart)
                        .fillMaxWidth()
                        .padding(horizontal = 18.dp, vertical = 14.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    when {
                        heroItem != null -> {
                            val isResuming = heroItem.playbackPositionSecs > 10.0 && !heroItem.played
                            val res = formatResolution(heroItem.width, heroItem.height)
                            val dur = formatDuration(heroItem.durationSecs)

                            Text(
                                text = if (isResuming) "LANJUTKAN MENONTON" else "SOROTAN PERPUSTAKAAN",
                                style = MaterialTheme.typography.labelSmall,
                                color = CinemaColors.AccentCyanBright,
                            )
                            Text(
                                text = displayItemTitle(heroItem),
                                style = MaterialTheme.typography.headlineLarge,
                                color = Color.White,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                if (res.isNotEmpty()) TechBadge(res, accent = true)
                                if (dur.isNotEmpty()) TechBadge(dur)
                                TechBadge(heroItem.container.uppercase())
                                if (heroItem.subtitles.isNotEmpty()) TechBadge("${heroItem.subtitles.size} Sub", watched = true)
                            }
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(top = 4.dp),
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                Button(
                                    onClick = { onPlayItem(heroItem, isResuming) },
                                    shape = RoundedCornerShape(10.dp),
                                    colors = ButtonDefaults.buttonColors(
                                        containerColor = Color.White,
                                        contentColor = Color(0xFF0A0D12),
                                    ),
                                    modifier = Modifier
                                        .weight(1f)
                                        .height(46.dp),
                                ) {
                                    Icon(Icons.Rounded.PlayArrow, contentDescription = null)
                                    Spacer(Modifier.width(4.dp))
                                    Text(
                                        text = if (isResuming) "Lanjutkan" else "Putar",
                                        fontWeight = FontWeight.Bold,
                                    )
                                }
                                OutlinedButton(
                                    onClick = { onOpenItemDetail(heroItem) },
                                    shape = RoundedCornerShape(10.dp),
                                    border = BorderStroke(1.dp, Color.White.copy(alpha = 0.28f)),
                                    colors = ButtonDefaults.outlinedButtonColors(
                                        containerColor = Color.White.copy(alpha = 0.12f),
                                        contentColor = Color.White,
                                    ),
                                    modifier = Modifier
                                        .weight(1f)
                                        .height(46.dp),
                                ) {
                                    Icon(Icons.Rounded.Info, contentDescription = null, modifier = Modifier.size(18.dp))
                                    Spacer(Modifier.width(6.dp))
                                    Text("Info Detail", fontWeight = FontWeight.SemiBold)
                                }
                            }
                        }

                        heroShow != null -> {
                            Text("SERIAL TV PILIHAN", style = MaterialTheme.typography.labelSmall, color = CinemaColors.AccentCyanBright)
                            Text(heroShow.name, style = MaterialTheme.typography.headlineLarge, color = Color.White)
                            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                TechBadge("${heroShow.seasonCount} Season", accent = true)
                                TechBadge("${heroShow.episodeCount} Episode")
                            }
                            Button(
                                onClick = { onOpenSeries(heroShow.id) },
                                shape = RoundedCornerShape(10.dp),
                                colors = ButtonDefaults.buttonColors(containerColor = Color.White, contentColor = Color(0xFF0A0D12)),
                                modifier = Modifier.height(46.dp),
                            ) {
                                Icon(Icons.Rounded.PlayArrow, contentDescription = null)
                                Spacer(Modifier.width(6.dp))
                                Text("Lihat Episode", fontWeight = FontWeight.Bold)
                            }
                        }

                        else -> {
                            Text("Perpustakaan Kosong", style = MaterialTheme.typography.headlineMedium, color = Color.White)
                            Text(
                                "Tambahkan folder Movie / Serial dari Google Drive di panel WebUI STB lalu tekan tombol refresh di atas.",
                                style = MaterialTheme.typography.bodySmall,
                                color = CinemaColors.TextSecondary,
                            )
                        }
                    }
                }
            }
        }

        // 2. Continue Watching Shelf (Netflix/Emby wide 16:9 cards)
        if (resumeItems.isNotEmpty()) {
            item {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    ShelfHeader(title = "Lanjutkan Menonton", onSeeAll = null)
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 16.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        items(resumeItems, key = { "resume-${it.id}" }) { item ->
                            ContinueWatchingCard(
                                item = item,
                                posterUrl = posterUrlFor(item.posterUrl),
                                onPlay = { onPlayItem(item, true) },
                                onDetail = { onOpenItemDetail(item) },
                            )
                        }
                    }
                }
            }
        }

        // 3. Per-Library Horizontal Poster Shelves (Film dulu, lalu Serial TV)
        items(mediaLibraries, key = { it.id }) { lib ->
            val isShowsLib = lib.kind.equals("shows", ignoreCase = true)
            val isMoviesLib = lib.kind.equals("movies", ignoreCase = true)
            val libShows = if (isShowsLib) shows.filter { it.libraryId == lib.id } else emptyList()
            val libItems = allItems.filter {
                it.libraryId == lib.id && (!isMoviesLib || it.kind != "episode")
            }

            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                ShelfHeader(
                    title = lib.name,
                    subtitle = "${lib.itemCount} item",
                    onSeeAll = { onOpenLibrary(lib.id) },
                )

                if (isShowsLib && libShows.isNotEmpty()) {
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 16.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        items(libShows.take(20), key = { it.id }) { show ->
                            SeriesPosterCard(
                                show = show,
                                posterUrl = posterUrlFor(show.posterUrl),
                                onClick = { onOpenSeries(show.id) },
                                modifier = Modifier.width(126.dp),
                            )
                        }
                    }
                } else if (libItems.isNotEmpty()) {
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 16.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        items(libItems.take(20), key = { it.id }) { item ->
                            PosterCard(
                                item = item,
                                posterUrl = posterUrlFor(item.posterUrl),
                                onClick = { onOpenItemDetail(item) },
                                modifier = Modifier.width(126.dp),
                            )
                        }
                    }
                } else {
                    Text(
                        text = "Belum ada video terindeks di ${lib.name}.",
                        style = MaterialTheme.typography.bodySmall,
                        color = CinemaColors.TextMuted,
                        modifier = Modifier.padding(horizontal = 16.dp),
                    )
                }
            }
        }

        // 4. Live TV (IPTV) selalu paling bawah (di bawah Film & Serial TV)
        if (iptvLibraries.isNotEmpty()) {
            val totalIptv = iptvLibraries.sumOf { it.itemCount }
            item(key = "home-iptv-header") {
                ShelfHeader(
                    title = "Live TV (IPTV)",
                    subtitle = "$totalIptv channel",
                    onSeeAll = { onOpenIptv(null) },
                )
            }
            items(iptvLibraries, key = { "iptv-${it.id}" }) { lib ->
                Surface(
                    onClick = { onOpenIptv(lib.id) },
                    color = CinemaColors.Surface,
                    shape = RoundedCornerShape(14.dp),
                    border = BorderStroke(1.dp, CinemaColors.Border),
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp),
                ) {
                    Row(
                        modifier = Modifier.padding(horizontal = 14.dp, vertical = 14.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(42.dp)
                                .clip(CircleShape)
                                .background(Color(0xFFE53935).copy(alpha = 0.18f)),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.LiveTv,
                                contentDescription = null,
                                tint = Color(0xFFFF5252),
                            )
                        }
                        Column(modifier = Modifier.weight(1f)) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                Text(
                                    text = lib.name,
                                    style = MaterialTheme.typography.titleMedium,
                                    color = CinemaColors.TextPrimary,
                                )
                                Text(
                                    text = "• ${lib.itemCount} channel",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = CinemaColors.AccentCyanBright,
                                )
                            }
                            Text(
                                text = "Tonton Live TV IPTV dengan filter kategori & negara",
                                style = MaterialTheme.typography.bodySmall,
                                color = CinemaColors.TextSecondary,
                            )
                        }
                        Icon(
                            imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                            contentDescription = null,
                            tint = CinemaColors.AccentCyanBright,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun ShelfHeader(
    title: String,
    subtitle: String? = null,
    onSeeAll: (() -> Unit)?,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleLarge,
                color = CinemaColors.TextPrimary,
            )
            if (!subtitle.isNullOrBlank()) {
                Text(
                    text = subtitle,
                    style = MaterialTheme.typography.labelSmall,
                    color = CinemaColors.TextMuted,
                )
            }
        }
        if (onSeeAll != null) {
            TextButton(
                onClick = onSeeAll,
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
            ) {
                Text("Semua", color = CinemaColors.AccentCyanBright, style = MaterialTheme.typography.labelMedium)
                Icon(
                    imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                    contentDescription = null,
                    tint = CinemaColors.AccentCyanBright,
                    modifier = Modifier.size(18.dp),
                )
            }
        }
    }
}

@Composable
private fun LibraryGridTab(
    libraries: List<LibraryDto>,
    selectedLibraryId: String?,
    allItems: List<MediaItemDto>,
    shows: List<SeriesDto>,
    isAdmin: Boolean,
    isScanning: Boolean,
    posterUrlFor: (String?) -> String?,
    onSelectLibrary: (String?) -> Unit,
    onOpenItemDetail: (MediaItemDto) -> Unit,
    onOpenSeries: (String) -> Unit,
    onScanLibrary: (String) -> Unit,
) {
    var unwatchedOnly by remember { mutableStateOf(false) }
    val selectedLib = libraries.firstOrNull { it.id == selectedLibraryId }
    val isShowsLib = selectedLib?.kind.equals("shows", ignoreCase = true)

    val gridShows = if (isShowsLib && selectedLib != null) {
        shows.filter { it.libraryId == selectedLib.id }
    } else emptyList()

    val gridItems = remember(allItems, selectedLibraryId, unwatchedOnly) {
        allItems
            .filter { selectedLibraryId == null || it.libraryId == selectedLibraryId }
            .filter { !unwatchedOnly || !it.played }
            .sortedBy { it.title.lowercase() }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .statusBarsPadding(),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = selectedLib?.name ?: "Semua Pustaka",
                style = MaterialTheme.typography.headlineMedium,
                color = CinemaColors.TextPrimary,
            )
            if (isAdmin && selectedLib != null) {
                FilledTonalButton(
                    onClick = { onScanLibrary(selectedLib.id) },
                    enabled = !isScanning,
                    shape = RoundedCornerShape(10.dp),
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                ) {
                    Icon(Icons.Rounded.Refresh, contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(6.dp))
                    Text(if (isScanning) "Scanning..." else "Scan", style = MaterialTheme.typography.labelMedium)
                }
            }
        }

        // Library Selector Chips
        LazyRow(
            contentPadding = PaddingValues(horizontal = 16.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            item {
                FilterChip(
                    selected = selectedLibraryId == null,
                    onClick = { onSelectLibrary(null) },
                    label = { Text("Semua (${allItems.size})") },
                )
            }
            items(libraries, key = { it.id }) { lib ->
                FilterChip(
                    selected = selectedLibraryId == lib.id,
                    onClick = { onSelectLibrary(lib.id) },
                    label = { Text("${lib.name} (${lib.itemCount})") },
                )
            }
            if (!isShowsLib) {
                item {
                    FilterChip(
                        selected = unwatchedOnly,
                        onClick = { unwatchedOnly = !unwatchedOnly },
                        label = { Text("Belum Ditonton") },
                    )
                }
            }
        }

        Spacer(Modifier.height(10.dp))

        if (isShowsLib && gridShows.isNotEmpty()) {
            LazyVerticalGrid(
                columns = GridCells.Adaptive(minSize = 112.dp),
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
                modifier = Modifier.fillMaxSize(),
            ) {
                items(gridShows, key = { it.id }) { show ->
                    SeriesPosterCard(
                        show = show,
                        posterUrl = posterUrlFor(show.posterUrl),
                        onClick = { onOpenSeries(show.id) },
                    )
                }
            }
        } else if (gridItems.isEmpty()) {
            Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text("Tidak ada media pada tampilan ini.", color = CinemaColors.TextSecondary)
            }
        } else {
            LazyVerticalGrid(
                columns = GridCells.Adaptive(minSize = 112.dp),
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
                modifier = Modifier.fillMaxSize(),
            ) {
                items(gridItems, key = { it.id }) { item ->
                    PosterCard(
                        item = item,
                        posterUrl = posterUrlFor(item.posterUrl),
                        onClick = { onOpenItemDetail(item) },
                    )
                }
            }
        }
    }
}

@Composable
private fun ShowsGridTab(
    shows: List<SeriesDto>,
    posterUrlFor: (String?) -> String?,
    onOpenSeries: (String) -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .statusBarsPadding(),
    ) {
        Text(
            text = "Serial TV (${shows.size})",
            style = MaterialTheme.typography.headlineMedium,
            color = CinemaColors.TextPrimary,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 14.dp),
        )
        if (shows.isEmpty()) {
            Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text(
                    text = "Belum ada Serial TV terindeks.",
                    color = CinemaColors.TextSecondary,
                )
            }
        } else {
            LazyVerticalGrid(
                columns = GridCells.Adaptive(minSize = 118.dp),
                contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
                modifier = Modifier.fillMaxSize(),
            ) {
                items(shows, key = { it.id }) { show ->
                    SeriesPosterCard(
                        show = show,
                        posterUrl = posterUrlFor(show.posterUrl),
                        onClick = { onOpenSeries(show.id) },
                    )
                }
            }
        }
    }
}

@Composable
private fun SeriesDetailView(
    detail: SeriesDetailDto,
    selectedSeasonNumber: Int,
    isAdmin: Boolean,
    posterUrlFor: (String?) -> String?,
    onBack: () -> Unit,
    onSelectSeason: (Int) -> Unit,
    onPlayEpisode: (MediaItemDto, List<MediaItemDto>) -> Unit,
    onOpenEpisodeDetail: (MediaItemDto) -> Unit,
    onRefreshArtwork: () -> Unit,
) {
    val allEpisodes = remember(detail) { detail.seasons.flatMap { it.episodes } }
    val nextToPlay = allEpisodes.firstOrNull { !it.played } ?: allEpisodes.firstOrNull()
    val currentSeasonEps = detail.seasons
        .firstOrNull { it.seasonNumber == selectedSeasonNumber }
        ?.episodes
        .orEmpty()

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(bottom = 28.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(340.dp),
            ) {
                CinemaPosterImage(
                    url = posterUrlFor(detail.series.posterUrl),
                    title = detail.series.name,
                    badgeLabel = "Serial TV",
                    modifier = Modifier.fillMaxSize(),
                    showFallbackTitle = false,
                )
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(
                            Brush.verticalGradient(
                                colorStops = arrayOf(
                                    0.0f to Color.Black.copy(alpha = 0.58f),
                                    0.45f to Color.Black.copy(alpha = 0.25f),
                                    0.85f to CinemaColors.Canvas.copy(alpha = 0.92f),
                                    1.0f to CinemaColors.Canvas,
                                )
                            )
                        ),
                )

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .statusBarsPadding()
                        .padding(horizontal = 14.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    IconButton(
                        onClick = onBack,
                        modifier = Modifier
                            .size(40.dp)
                            .clip(CircleShape)
                            .background(Color.Black.copy(alpha = 0.55f)),
                    ) {
                        Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = "Kembali", tint = Color.White)
                    }
                    if (isAdmin) {
                        IconButton(
                            onClick = onRefreshArtwork,
                            modifier = Modifier
                                .size(40.dp)
                                .clip(CircleShape)
                                .background(Color.Black.copy(alpha = 0.55f)),
                        ) {
                            Icon(Icons.Rounded.Refresh, contentDescription = "Refresh Poster", tint = Color.White)
                        }
                    }
                }

                Column(
                    modifier = Modifier
                        .align(Alignment.BottomStart)
                        .padding(horizontal = 18.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(detail.series.name, style = MaterialTheme.typography.headlineMedium, color = Color.White)
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        TechBadge("${detail.series.seasonCount} Season", accent = true)
                        TechBadge("${detail.series.episodeCount} Episode")
                    }
                    if (nextToPlay != null) {
                        Button(
                            onClick = {
                                val idx = allEpisodes.indexOfFirst { it.id == nextToPlay.id }
                                val queue = if (idx >= 0) allEpisodes.drop(idx + 1) else emptyList()
                                onPlayEpisode(nextToPlay, queue)
                            },
                            shape = RoundedCornerShape(10.dp),
                            colors = ButtonDefaults.buttonColors(containerColor = Color.White, contentColor = Color(0xFF0A0D12)),
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(46.dp),
                        ) {
                            Icon(Icons.Rounded.PlayArrow, contentDescription = null)
                            Spacer(Modifier.width(6.dp))
                            Text(
                                text = "Putar ${episodeCode(nextToPlay).ifEmpty { "Episode 1" }}",
                                fontWeight = FontWeight.Bold,
                            )
                        }
                    }
                }
            }
        }

        if (!detail.series.overview.isNullOrBlank()) {
            item {
                Text(
                    text = detail.series.overview,
                    style = MaterialTheme.typography.bodyMedium,
                    color = CinemaColors.TextSecondary,
                    modifier = Modifier.padding(horizontal = 18.dp),
                )
            }
        }

        // Season Selector Pills
        item {
            LazyRow(
                contentPadding = PaddingValues(horizontal = 18.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                items(detail.seasons, key = { it.seasonNumber }) { season ->
                    FilterChip(
                        selected = season.seasonNumber == selectedSeasonNumber,
                        onClick = { onSelectSeason(season.seasonNumber) },
                        label = { Text("${season.name} (${season.episodeCount})") },
                    )
                }
            }
        }

        // Episode List
        items(currentSeasonEps, key = { it.id }) { ep ->
            val idx = allEpisodes.indexOfFirst { it.id == ep.id }
            val queue = if (idx >= 0) allEpisodes.drop(idx + 1) else emptyList()
            Box(modifier = Modifier.padding(horizontal = 16.dp)) {
                EpisodeRowCard(
                    item = ep,
                    posterUrl = posterUrlFor(ep.posterUrl ?: detail.series.posterUrl),
                    onPlay = { onPlayEpisode(ep, queue) },
                    onDetail = { onOpenEpisodeDetail(ep) },
                )
            }
        }
    }
}

@Composable
private fun SearchTab(
    query: String,
    items: List<MediaItemDto>,
    shows: List<SeriesDto>,
    posterUrlFor: (String?) -> String?,
    onQueryChange: (String) -> Unit,
    onOpenItemDetail: (MediaItemDto) -> Unit,
    onOpenSeries: (String) -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .statusBarsPadding()
            .padding(horizontal = 16.dp),
    ) {
        Spacer(Modifier.height(12.dp))
        OutlinedTextField(
            value = query,
            onValueChange = onQueryChange,
            placeholder = { Text("Cari film, serial, atau episode...") },
            leadingIcon = { Icon(Icons.Rounded.Search, contentDescription = null) },
            trailingIcon = {
                if (query.isNotEmpty()) {
                    IconButton(onClick = { onQueryChange("") }) {
                        Icon(Icons.Rounded.Close, contentDescription = "Bersihkan")
                    }
                }
            },
            singleLine = true,
            shape = RoundedCornerShape(14.dp),
            colors = OutlinedTextFieldDefaults.colors(
                focusedContainerColor = CinemaColors.Surface,
                unfocusedContainerColor = CinemaColors.Surface,
                focusedBorderColor = CinemaColors.AccentCyan,
                unfocusedBorderColor = CinemaColors.Border,
            ),
            modifier = Modifier.fillMaxWidth(),
        )

        Spacer(Modifier.height(14.dp))

        if (query.trim().length < 2) {
            Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text(
                    text = "Ketik minimal 2 huruf untuk mencari di seluruh koleksi Anda.",
                    style = MaterialTheme.typography.bodySmall,
                    color = CinemaColors.TextSecondary,
                )
            }
        } else if (shows.isEmpty() && items.isEmpty()) {
            Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text(
                    text = "Tidak ditemukan hasil untuk \"$query\".",
                    color = CinemaColors.TextSecondary,
                )
            }
        } else {
            LazyColumn(
                verticalArrangement = Arrangement.spacedBy(18.dp),
                contentPadding = PaddingValues(bottom = 24.dp),
            ) {
                if (shows.isNotEmpty()) {
                    item {
                        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            Text("Serial TV (${shows.size})", style = MaterialTheme.typography.titleMedium)
                            LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                items(shows, key = { it.id }) { show ->
                                    SeriesPosterCard(
                                        show = show,
                                        posterUrl = posterUrlFor(show.posterUrl),
                                        onClick = { onOpenSeries(show.id) },
                                        modifier = Modifier.width(124.dp),
                                    )
                                }
                            }
                        }
                    }
                }

                if (items.isNotEmpty()) {
                    item {
                        Text("Film & Episode (${items.size})", style = MaterialTheme.typography.titleMedium)
                    }
                    items(items.chunked(3)) { rowItems ->
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            rowItems.forEach { item ->
                                PosterCard(
                                    item = item,
                                    posterUrl = posterUrlFor(item.posterUrl),
                                    onClick = { onOpenItemDetail(item) },
                                    modifier = Modifier.weight(1f),
                                )
                            }
                            repeat(3 - rowItems.size) {
                                Spacer(Modifier.weight(1f))
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun IptvTab(
    iptvLibraries: List<LibraryDto>,
    selectedIptvLibraryId: String?,
    onSelectIptvLibrary: (String?) -> Unit,
    channels: List<IptvChannelDto>,
    categories: List<IptvCategoryDto>,
    countries: List<IptvCategoryDto>,
    totalCount: Long,
    selectedCategory: String,
    selectedCountry: String,
    searchQuery: String,
    hideOffline: Boolean,
    onlineOnly: Boolean,
    isLoading: Boolean,
    hasLoaded: Boolean,
    errorMessage: String?,
    isCheckingStatus: Boolean,
    isAdmin: Boolean,
    isScanning: Boolean,
    onCategoryChange: (String) -> Unit,
    onCountryChange: (String) -> Unit,
    onSearchChange: (String) -> Unit,
    onHideOfflineChange: (Boolean) -> Unit,
    onOnlineOnlyChange: (Boolean) -> Unit,
    onLoadMore: () -> Unit,
    onRetry: () -> Unit,
    onPlayChannel: (IptvChannelDto) -> Unit,
    onCheckStatus: () -> Unit,
    onScanIptv: () -> Unit,
) {
    var showCountryMenu by remember { mutableStateOf(false) }
    val activeIptvLib = remember(iptvLibraries, selectedIptvLibraryId) {
        iptvLibraries.firstOrNull { it.id == selectedIptvLibraryId }
    }
    val totalAllIptv = remember(iptvLibraries) { iptvLibraries.sumOf { it.itemCount } }
    val headerTitle = activeIptvLib?.name ?: "Semua Live TV"
    val sourceSubtitle = when {
        activeIptvLib != null -> "Sumber aktif: ${activeIptvLib.name} • ${activeIptvLib.itemCount} channel"
        iptvLibraries.size > 1 -> "Sumber aktif: Gabungan ${iptvLibraries.size} sumber IPTV"
        iptvLibraries.size == 1 -> "Sumber aktif: ${iptvLibraries.first().name}"
        else -> "Sumber aktif: Live TV (IPTV)"
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .statusBarsPadding(),
    ) {
        // Header with green live dot + active IPTV source title & subtitle + Admin buttons
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .size(10.dp)
                            .clip(CircleShape)
                            .background(Color(0xFF22C55E)),
                    )
                    Text(
                        text = "$headerTitle ($totalCount)",
                        style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.Bold,
                        color = CinemaColors.TextPrimary,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Text(
                    text = sourceSubtitle,
                    style = MaterialTheme.typography.labelSmall,
                    color = CinemaColors.AccentCyanBright,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }

            if (isAdmin) {
                Spacer(Modifier.width(8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    OutlinedButton(
                        onClick = onCheckStatus,
                        enabled = !isCheckingStatus && !isScanning,
                        shape = RoundedCornerShape(10.dp),
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp),
                    ) {
                        Text(
                            text = if (isCheckingStatus) "Cek..." else "Cek Status",
                            style = MaterialTheme.typography.labelMedium,
                        )
                    }
                    FilledTonalButton(
                        onClick = onScanIptv,
                        enabled = !isScanning && !isCheckingStatus,
                        shape = RoundedCornerShape(10.dp),
                        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp),
                    ) {
                        Icon(Icons.Rounded.Refresh, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(4.dp))
                        Text(
                            text = if (isScanning) "..." else "Update",
                            style = MaterialTheme.typography.labelMedium,
                        )
                    }
                }
            }
        }

        // IPTV Source Switcher Chips (Semua IPTV + masing-masing library IPTV)
        if (iptvLibraries.isNotEmpty()) {
            LazyRow(
                contentPadding = PaddingValues(horizontal = 16.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                item(key = "iptv-src-all") {
                    FilterChip(
                        selected = activeIptvLib == null,
                        onClick = { onSelectIptvLibrary(null) },
                        label = { Text("Semua IPTV ($totalAllIptv)") },
                    )
                }
                items(iptvLibraries, key = { "iptv-src-${it.id}" }) { lib ->
                    FilterChip(
                        selected = activeIptvLib?.id == lib.id,
                        onClick = { onSelectIptvLibrary(lib.id) },
                        label = { Text("${lib.name} (${lib.itemCount})") },
                    )
                }
            }
            Spacer(Modifier.height(8.dp))
        }

        // Search bar + Country selector button
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            OutlinedTextField(
                value = searchQuery,
                onValueChange = onSearchChange,
                placeholder = { Text("Cari channel (RCTI, CNN, Sports...)", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                leadingIcon = { Icon(Icons.Rounded.Search, contentDescription = null) },
                trailingIcon = {
                    if (searchQuery.isNotEmpty()) {
                        IconButton(onClick = { onSearchChange("") }) {
                            Icon(Icons.Rounded.Close, contentDescription = "Bersihkan")
                        }
                    }
                },
                singleLine = true,
                shape = RoundedCornerShape(12.dp),
                colors = OutlinedTextFieldDefaults.colors(
                    focusedContainerColor = CinemaColors.Surface,
                    unfocusedContainerColor = CinemaColors.Surface,
                    focusedBorderColor = CinemaColors.AccentCyan,
                    unfocusedBorderColor = CinemaColors.Border,
                ),
                modifier = Modifier.weight(1f),
            )

            if (countries.isNotEmpty()) {
                Box {
                    OutlinedButton(
                        onClick = { showCountryMenu = true },
                        shape = RoundedCornerShape(12.dp),
                        border = BorderStroke(
                            1.dp,
                            if (selectedCountry.isNotEmpty()) CinemaColors.AccentCyan else CinemaColors.Border,
                        ),
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 14.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.Public,
                            contentDescription = "Negara",
                            tint = if (selectedCountry.isNotEmpty()) CinemaColors.AccentCyanBright else CinemaColors.TextSecondary,
                            modifier = Modifier.size(18.dp),
                        )
                        Spacer(Modifier.width(5.dp))
                        Text(
                            text = selectedCountry.ifEmpty { "All" },
                            style = MaterialTheme.typography.labelMedium,
                            color = CinemaColors.TextPrimary,
                        )
                    }
                    DropdownMenu(
                        expanded = showCountryMenu,
                        onDismissRequest = { showCountryMenu = false },
                        modifier = Modifier.heightIn(max = 360.dp),
                    ) {
                        DropdownMenuItem(
                            text = { Text(if (selectedCountry.isEmpty()) "✓ Semua Negara" else "Semua Negara") },
                            onClick = {
                                showCountryMenu = false
                                onCountryChange("")
                            },
                        )
                        HorizontalDivider()
                        countries.take(80).forEach { country ->
                            val isSel = selectedCountry.equals(country.name, ignoreCase = true)
                            DropdownMenuItem(
                                text = { Text("${if (isSel) "✓ " else ""}${country.name} (${country.count})") },
                                onClick = {
                                    showCountryMenu = false
                                    onCountryChange(country.name)
                                },
                            )
                        }
                    }
                }
            }
        }

        // Horizontal Category & Hide-Offline Filter Chips
        Spacer(Modifier.height(10.dp))
        LazyRow(
            contentPadding = PaddingValues(horizontal = 16.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            item {
                FilterChip(
                    selected = onlineOnly,
                    onClick = { onOnlineOnlyChange(!onlineOnly) },
                    label = { Text(if (onlineOnly) "✓ Hanya Online" else "Hanya Online") },
                )
            }
            item {
                FilterChip(
                    selected = hideOffline,
                    onClick = { onHideOfflineChange(!hideOffline) },
                    label = { Text(if (hideOffline) "✓ Sembunyikan Offline" else "Sembunyikan Offline") },
                )
            }
            if (categories.isNotEmpty()) {
                item {
                    FilterChip(
                        selected = selectedCategory.isEmpty(),
                        onClick = { onCategoryChange("") },
                        label = { Text("Semua") },
                    )
                }
                items(categories, key = { it.name }) { cat ->
                    FilterChip(
                        selected = selectedCategory.equals(cat.name, ignoreCase = true),
                        onClick = { onCategoryChange(cat.name) },
                        label = { Text("${cat.name} (${cat.count})") },
                    )
                }
            }
        }

        Spacer(Modifier.height(8.dp))

        // Channel list
        when {
            (isLoading || !hasLoaded) && channels.isEmpty() -> {
                Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        CircularProgressIndicator(color = CinemaColors.AccentCyan)
                        Text("Memuat daftar channel IPTV...", color = CinemaColors.TextSecondary)
                    }
                }
            }

            !errorMessage.isNullOrBlank() && channels.isEmpty() -> {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(horizontal = 24.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Text(
                            text = "Gagal memuat channel IPTV:\n$errorMessage",
                            style = MaterialTheme.typography.bodyMedium,
                            color = CinemaColors.TextSecondary,
                        )
                        Button(onClick = onRetry, shape = RoundedCornerShape(10.dp)) {
                            Text("Coba Lagi")
                        }
                    }
                }
            }

            channels.isEmpty() -> {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(horizontal = 24.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = "Belum ada channel IPTV untuk filter ini. Tekan tombol Update atau ubah filter.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = CinemaColors.TextSecondary,
                    )
                }
            }

            else -> {
                LazyColumn(
                    contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    items(channels, key = { it.id }) { channel ->
                        IptvChannelRowCard(
                            channel = channel,
                            onClick = { onPlayChannel(channel) },
                        )
                    }

                    if (channels.size < totalCount) {
                        item {
                            Box(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(vertical = 10.dp),
                                contentAlignment = Alignment.Center,
                            ) {
                                OutlinedButton(
                                    onClick = onLoadMore,
                                    enabled = !isLoading,
                                    shape = RoundedCornerShape(10.dp),
                                ) {
                                    if (isLoading) {
                                        CircularProgressIndicator(
                                            modifier = Modifier.size(16.dp),
                                            strokeWidth = 2.dp,
                                        )
                                        Spacer(Modifier.width(8.dp))
                                    }
                                    Text("Muat Lebih Banyak (${channels.size} / $totalCount)")
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun IptvChannelRowCard(
    channel: IptvChannelDto,
    onClick: () -> Unit,
) {
    val initials = remember(channel.name) {
        channel.name.trim().take(3).uppercase().ifEmpty { "TV" }
    }
    val statusColor = when {
        channel.isOnline -> Color(0xFF22C55E)
        channel.isOffline -> Color(0xFF94A3B8)
        else -> CinemaColors.AccentCyanBright
    }
    val statusLabel = when {
        channel.isOnline -> "ONLINE"
        channel.isOffline -> "OFFLINE"
        else -> "LIVE"
    }

    Surface(
        onClick = onClick,
        color = CinemaColors.Surface,
        shape = RoundedCornerShape(14.dp),
        border = BorderStroke(1.dp, CinemaColors.Border),
        modifier = Modifier
            .fillMaxWidth()
            .alpha(if (channel.isOffline) 0.52f else 1f),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(width = 60.dp, height = 46.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(CinemaColors.SurfaceElevated),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text = initials,
                    style = MaterialTheme.typography.labelMedium,
                    fontWeight = FontWeight.ExtraBold,
                    color = CinemaColors.TextSecondary,
                )
                if (!channel.logoUrl.isNullOrBlank()) {
                    AsyncImage(
                        model = channel.logoUrl,
                        contentDescription = channel.name,
                        contentScale = ContentScale.Fit,
                        modifier = Modifier
                            .fillMaxSize()
                            .padding(5.dp),
                    )
                }
            }

            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Text(
                    text = channel.name,
                    style = MaterialTheme.typography.titleSmall,
                    color = CinemaColors.TextPrimary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .size(6.dp)
                            .clip(CircleShape)
                            .background(statusColor),
                    )
                    Text(
                        text = statusLabel,
                        style = MaterialTheme.typography.labelSmall,
                        fontWeight = FontWeight.Bold,
                        color = statusColor,
                    )
                    Text(
                        text = "• ${channel.category}",
                        style = MaterialTheme.typography.labelSmall,
                        color = CinemaColors.AccentCyanBright,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (!channel.country.isNullOrBlank()) {
                        Text(
                            text = "• ${channel.country}",
                            style = MaterialTheme.typography.labelSmall,
                            color = CinemaColors.TextMuted,
                        )
                    }
                }
                if (!channel.nowPlaying.isNullOrBlank()) {
                    Text(
                        text = "📺 ${channel.nowPlaying}",
                        style = MaterialTheme.typography.labelSmall,
                        color = CinemaColors.TextSecondary,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }

            Box(
                modifier = Modifier
                    .size(34.dp)
                    .clip(CircleShape)
                    .background(CinemaColors.AccentCyan.copy(alpha = 0.16f)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    imageVector = Icons.Rounded.PlayArrow,
                    contentDescription = "Putar",
                    tint = CinemaColors.AccentCyanBright,
                    modifier = Modifier.size(20.dp),
                )
            }
        }
    }
}

