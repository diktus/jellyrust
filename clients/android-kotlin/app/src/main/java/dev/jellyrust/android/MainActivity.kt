package dev.jellyrust.android

import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import dev.jellyrust.android.data.model.LibraryDto
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.SeriesDetailDto
import dev.jellyrust.android.data.model.SeriesDto
import dev.jellyrust.android.data.model.UserDto
import dev.jellyrust.android.data.repository.JellyRustRepository
import dev.jellyrust.android.ui.screens.HomeScreen
import dev.jellyrust.android.ui.screens.ItemDetailScreen
import dev.jellyrust.android.ui.screens.LoginScreen
import dev.jellyrust.android.ui.screens.MainTab
import dev.jellyrust.android.ui.screens.PlayerScreen
import dev.jellyrust.android.ui.theme.CinemaColors
import dev.jellyrust.android.ui.theme.JellyRustTheme
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
        )
        super.onCreate(savedInstanceState)
        setContent {
            JellyRustTheme {
                JellyRustAndroidApp()
            }
        }
    }
}

private data class ActivePlayback(
    val item: MediaItemDto,
    val resume: Boolean,
    val queue: List<MediaItemDto> = emptyList(),
)

@Composable
private fun JellyRustAndroidApp() {
    val context = LocalContext.current
    val repository = remember { JellyRustRepository(context) }
    val scope = rememberCoroutineScope()

    var restoring by remember { mutableStateOf(true) }
    var currentUser by remember { mutableStateOf<UserDto?>(null) }
    var isLoading by remember { mutableStateOf(false) }
    var errorMsg by remember { mutableStateOf<String?>(null) }

    var activeTab by remember { mutableStateOf(MainTab.HOME) }
    var libraries by remember { mutableStateOf<List<LibraryDto>>(emptyList()) }
    var selectedLibraryId by remember { mutableStateOf<String?>(null) }
    var shows by remember { mutableStateOf<List<SeriesDto>>(emptyList()) }
    var activeSeriesDetail by remember { mutableStateOf<SeriesDetailDto?>(null) }
    var selectedSeasonNumber by remember { mutableIntStateOf(1) }
    var resumeItems by remember { mutableStateOf<List<MediaItemDto>>(emptyList()) }
    var allItems by remember { mutableStateOf<List<MediaItemDto>>(emptyList()) }

    var detailItem by remember { mutableStateOf<MediaItemDto?>(null) }
    var activePlayback by remember { mutableStateOf<ActivePlayback?>(null) }

    var searchQuery by remember { mutableStateOf("") }
    var searchItems by remember { mutableStateOf<List<MediaItemDto>>(emptyList()) }
    var searchShows by remember { mutableStateOf<List<SeriesDto>>(emptyList()) }

    var isScanning by remember { mutableStateOf(false) }
    var statusBanner by remember { mutableStateOf<String?>(null) }

    fun showBanner(msg: String) {
        statusBanner = msg
        scope.launch {
            delay(3200)
            if (statusBanner == msg) statusBanner = null
        }
    }

    fun refreshCatalog() {
        scope.launch {
            runCatching {
                libraries = repository.listLibraries()
                shows = repository.listShows()
                resumeItems = repository.getResumeItems()
                allItems = repository.listItems(libraryId = null)
            }
        }
    }

    fun openSeries(seriesId: String) {
        scope.launch {
            runCatching {
                val detail = repository.getShowDetail(seriesId)
                activeSeriesDetail = detail
                selectedSeasonNumber = detail.seasons.firstOrNull()?.seasonNumber ?: 1
            }.onFailure {
                showBanner("Gagal memuat detail serial: ${it.localizedMessage}")
            }
        }
    }

    fun openItemDetail(item: MediaItemDto) {
        detailItem = item
        scope.launch {
            runCatching {
                detailItem = repository.getItem(item.id)
            }
        }
    }

    // Auto-restore saved STB session on launch
    LaunchedEffect(Unit) {
        val restored = repository.tryRestoreSession()
        if (restored != null) {
            currentUser = restored
            refreshCatalog()
        }
        restoring = false
    }

    // Debounced live search
    LaunchedEffect(searchQuery, currentUser) {
        if (currentUser == null) return@LaunchedEffect
        val q = searchQuery.trim()
        if (q.length < 2) {
            searchItems = emptyList()
            searchShows = emptyList()
            return@LaunchedEffect
        }
        delay(260)
        runCatching {
            searchItems = repository.listItems(search = q)
            searchShows = repository.listShows(search = q)
        }
    }

    // Intuitive Android hardware/gesture Back navigation
    BackHandler(enabled = activePlayback != null || detailItem != null || activeSeriesDetail != null || activeTab != MainTab.HOME) {
        when {
            activePlayback != null -> {
                activePlayback = null
                refreshCatalog()
            }
            detailItem != null -> detailItem = null
            activeSeriesDetail != null -> activeSeriesDetail = null
            activeTab != MainTab.HOME -> activeTab = MainTab.HOME
        }
    }

    when {
        restoring -> {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(CinemaColors.Canvas),
                contentAlignment = Alignment.Center,
            ) {
                CircularProgressIndicator(color = CinemaColors.AccentCyan)
            }
        }

        currentUser == null -> {
            LoginScreen(
                initialServerUrl = repository.serverUrl,
                initialUsername = repository.savedUsername(),
                errorMessage = errorMsg,
                isLoading = isLoading,
                onAuthenticate = { url, user, pass, register ->
                    scope.launch {
                        isLoading = true
                        errorMsg = null
                        runCatching {
                            val auth = repository.authenticate(url, user, pass, register)
                            currentUser = auth.user
                            refreshCatalog()
                        }.onFailure { err ->
                            errorMsg = err.localizedMessage ?: "Autentikasi gagal — periksa URL server STB."
                        }
                        isLoading = false
                    }
                },
            )
        }

        activePlayback != null -> {
            val pb = activePlayback!!
            PlayerScreen(
                item = pb.item,
                resume = pb.resume,
                nextQueue = pb.queue,
                repository = repository,
                onPlayNext = { nextItem, remaining ->
                    activePlayback = ActivePlayback(nextItem, resume = false, queue = remaining)
                },
                onClose = {
                    activePlayback = null
                    refreshCatalog()
                    detailItem?.let { current ->
                        scope.launch { runCatching { detailItem = repository.getItem(current.id) } }
                    }
                },
            )
        }

        detailItem != null -> {
            val item = detailItem!!
            ItemDetailScreen(
                item = item,
                posterUrl = repository.buildPosterUrl(item.posterUrl),
                isAdmin = currentUser?.isAdmin == true,
                onBack = { detailItem = null },
                onPlay = { shouldResume ->
                    activePlayback = ActivePlayback(item, resume = shouldResume)
                },
                onToggleWatched = {
                    scope.launch {
                        runCatching {
                            val nextPlayed = !item.played
                            repository.reportStopped(
                                itemId = item.id,
                                positionSecs = if (nextPlayed) (item.durationSecs ?: 0.0) else 0.0,
                                played = nextPlayed,
                            )
                            detailItem = repository.getItem(item.id)
                            refreshCatalog()
                        }
                    }
                },
                onRefreshArtwork = {
                    scope.launch {
                        runCatching {
                            val res = repository.refreshItemArtwork(item.id)
                            detailItem = repository.getItem(item.id)
                            refreshCatalog()
                            showBanner("Poster diperbarui (${res.source})")
                        }.onFailure {
                            showBanner("Poster tidak ditemukan di sumber publik")
                        }
                    }
                },
                onOpenSeries = item.seriesId?.let { sid ->
                    {
                        detailItem = null
                        activeTab = MainTab.SHOWS
                        openSeries(sid)
                    }
                },
            )
        }

        else -> {
            HomeScreen(
                username = currentUser!!.username,
                isAdmin = currentUser!!.isAdmin,
                serverName = repository.serverInfo?.serverName ?: "JellyRust STB",
                activeTab = activeTab,
                libraries = libraries,
                selectedLibraryId = selectedLibraryId,
                shows = shows,
                activeSeriesDetail = activeSeriesDetail,
                selectedSeasonNumber = selectedSeasonNumber,
                resumeItems = resumeItems,
                allItems = allItems,
                searchQuery = searchQuery,
                searchItems = searchItems,
                searchShows = searchShows,
                isScanning = isScanning,
                statusBanner = statusBanner,
                posterUrlFor = { rel -> repository.buildPosterUrl(rel) },
                onSelectTab = { tab ->
                    activeTab = tab
                    if (tab != MainTab.SHOWS) activeSeriesDetail = null
                },
                onSelectLibrary = { id -> selectedLibraryId = id },
                onOpenSeries = { sid -> openSeries(sid) },
                onSelectSeason = { sn -> selectedSeasonNumber = sn },
                onBackToShows = { activeSeriesDetail = null },
                onOpenItemDetail = { item -> openItemDetail(item) },
                onPlayItem = { item, resume, queue ->
                    activePlayback = ActivePlayback(item, resume = resume, queue = queue)
                },
                onSearchQueryChange = { q -> searchQuery = q },
                onScanAll = {
                    scope.launch {
                        isScanning = true
                        var totalAdded = 0
                        runCatching {
                            for (lib in libraries) {
                                val rep = repository.scanLibrary(lib.id)
                                totalAdded += rep.addedItems
                            }
                            refreshCatalog()
                            showBanner("Scan selesai (${libraries.size} library, $totalAdded baru)")
                        }.onFailure {
                            showBanner("Gagal scan: ${it.localizedMessage}")
                        }
                        isScanning = false
                    }
                },
                onScanLibrary = { libId ->
                    scope.launch {
                        isScanning = true
                        runCatching {
                            val rep = repository.scanLibrary(libId)
                            refreshCatalog()
                            showBanner("Scan selesai: ${rep.scannedFiles} file, ${rep.addedItems} baru")
                        }.onFailure {
                            showBanner("Gagal scan: ${it.localizedMessage}")
                        }
                        isScanning = false
                    }
                },
                onRefreshShowArtwork = { seriesId ->
                    scope.launch {
                        runCatching {
                            val res = repository.refreshShowArtwork(seriesId)
                            openSeries(seriesId)
                            refreshCatalog()
                            showBanner("Poster serial diperbarui (${res.source})")
                        }.onFailure {
                            showBanner("Poster serial tidak ditemukan")
                        }
                    }
                },
                onLogout = {
                    repository.logout()
                    currentUser = null
                    detailItem = null
                    activeSeriesDetail = null
                    activePlayback = null
                    activeTab = MainTab.HOME
                },
            )
        }
    }
}
