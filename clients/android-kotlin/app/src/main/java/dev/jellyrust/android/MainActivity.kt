package dev.jellyrust.android

import android.app.PictureInPictureParams
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.util.Rational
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
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import dev.jellyrust.android.data.model.IptvCategoryDto
import dev.jellyrust.android.data.model.IptvChannelDto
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
    var isInPipMode by mutableStateOf(false)
        private set

    private var pipPlaybackActive: Boolean = false
    private var pipAspectRatio: Rational = Rational(16, 9)

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
        )
        super.onCreate(savedInstanceState)
        setContent {
            JellyRustTheme {
                JellyRustAndroidApp(
                    isInPipMode = isInPipMode,
                    onSetFullscreen = { fullscreen -> setImmersiveFullscreen(fullscreen) },
                    onEnterPip = { ratio -> enterPopUpPipMode(ratio) },
                    onUpdateAutoPip = { active, ratio -> updateAutoPip(active, ratio) },
                )
            }
        }
    }

    override fun onPictureInPictureModeChanged(
        isInPictureInPictureMode: Boolean,
        newConfig: Configuration,
    ) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        isInPipMode = isInPictureInPictureMode
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        if (pipPlaybackActive && !isInPipMode && Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            enterPopUpPipMode(pipAspectRatio)
        }
    }

    private fun clampPipAspectRatio(ratio: Rational): Rational {
        val value = if (ratio.denominator == 0) 16f / 9f else ratio.toFloat()
        return when {
            value < 0.45f -> Rational(1, 2)
            value > 2.35f -> Rational(235, 100)
            else -> ratio
        }
    }

    private fun buildPipParams(ratio: Rational, autoEnter: Boolean): PictureInPictureParams {
        val safeRatio = clampPipAspectRatio(ratio)
        val builder = PictureInPictureParams.Builder().setAspectRatio(safeRatio)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            builder.setAutoEnterEnabled(autoEnter)
            builder.setSeamlessResizeEnabled(true)
        }
        return builder.build()
    }

    fun updateAutoPip(active: Boolean, ratio: Rational = Rational(16, 9)) {
        pipPlaybackActive = active
        pipAspectRatio = clampPipAspectRatio(ratio)
        if (!packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)) return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            runCatching {
                setPictureInPictureParams(buildPipParams(pipAspectRatio, active))
            }
        }
    }

    fun enterPopUpPipMode(ratio: Rational = pipAspectRatio): Boolean {
        if (!packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)) {
            return false
        }
        pipAspectRatio = clampPipAspectRatio(ratio)
        return runCatching {
            enterPictureInPictureMode(buildPipParams(pipAspectRatio, pipPlaybackActive))
        }.getOrDefault(false)
    }

    fun setImmersiveFullscreen(fullscreen: Boolean) {
        WindowCompat.setDecorFitsSystemWindows(window, false)
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        controller.systemBarsBehavior =
            WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        if (fullscreen) {
            controller.hide(WindowInsetsCompat.Type.systemBars())
            requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        } else {
            controller.show(WindowInsetsCompat.Type.systemBars())
            requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        }
    }
}

private data class ActivePlayback(
    val item: MediaItemDto,
    val resume: Boolean,
    val queue: List<MediaItemDto> = emptyList(),
    val liveStreamUrl: String? = null,
    val liveChannelId: String? = null,
    val liveHeaders: Map<String, String> = emptyMap(),
)

@Composable
private fun JellyRustAndroidApp(
    isInPipMode: Boolean,
    onSetFullscreen: (Boolean) -> Unit,
    onEnterPip: (Rational) -> Unit,
    onUpdateAutoPip: (Boolean, Rational) -> Unit,
) {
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

    var selectedIptvLibraryId by remember { mutableStateOf<String?>(null) }
    var iptvLoadSeq by remember { mutableIntStateOf(0) }
    var iptvChannels by remember { mutableStateOf<List<IptvChannelDto>>(emptyList()) }
    var iptvCategories by remember { mutableStateOf<List<IptvCategoryDto>>(emptyList()) }
    var iptvCountries by remember { mutableStateOf<List<IptvCategoryDto>>(emptyList()) }
    var iptvTotalCount by remember { mutableLongStateOf(0L) }
    var iptvSelectedCategory by remember { mutableStateOf("") }
    var iptvSelectedCountry by remember { mutableStateOf("") }
    var iptvSearchQuery by remember { mutableStateOf("") }
    var iptvHideOffline by remember { mutableStateOf(false) }
    var iptvOnlineOnly by remember { mutableStateOf(false) }
    var isLoadingIptv by remember { mutableStateOf(false) }
    var iptvHasLoaded by remember { mutableStateOf(false) }
    var iptvError by remember { mutableStateOf<String?>(null) }
    var isCheckingIptvStatus by remember { mutableStateOf(false) }

    var isScanning by remember { mutableStateOf(false) }
    var statusBanner by remember { mutableStateOf<String?>(null) }

    fun showBanner(msg: String) {
        statusBanner = msg
        scope.launch {
            delay(3200)
            if (statusBanner == msg) statusBanner = null
        }
    }

    fun selectIptvLibrary(libId: String?) {
        if (selectedIptvLibraryId != libId) {
            selectedIptvLibraryId = libId
            iptvSelectedCategory = ""
            iptvSelectedCountry = ""
        }
    }

    fun loadIptvChannels(append: Boolean = false, overrideLibraryId: String? = selectedIptvLibraryId) {
        val seq = ++iptvLoadSeq
        isLoadingIptv = true
        if (!append) iptvError = null
        scope.launch {
            runCatching {
                val offset = if (append) iptvChannels.size else 0
                val resp = repository.listIptvChannels(
                    libraryId = overrideLibraryId,
                    category = iptvSelectedCategory.takeIf { it.isNotBlank() },
                    country = iptvSelectedCountry.takeIf { it.isNotBlank() },
                    search = iptvSearchQuery.trim().takeIf { it.isNotBlank() },
                    hideOffline = iptvHideOffline,
                    onlineOnly = iptvOnlineOnly,
                    limit = 120,
                    offset = offset,
                )
                if (seq != iptvLoadSeq) return@launch
                iptvChannels = if (append) iptvChannels + resp.channels else resp.channels
                iptvTotalCount = resp.totalCount
                iptvCategories = resp.categories
                if (!append) {
                    iptvCountries = resp.countries
                }
                iptvHasLoaded = true
                iptvError = null
            }.onFailure {
                if (seq != iptvLoadSeq) return@launch
                iptvHasLoaded = true
                val msg = it.localizedMessage ?: "Gagal memuat channel IPTV"
                iptvError = msg
                showBanner("Gagal memuat channel IPTV: $msg")
            }
            if (seq == iptvLoadSeq) {
                isLoadingIptv = false
            }
        }
    }

    fun refreshCatalog() {
        scope.launch {
            runCatching {
                val freshLibs = repository.listLibraries()
                libraries = freshLibs
                shows = repository.listShows()
                resumeItems = repository.getResumeItems()
                allItems = repository.listItems(libraryId = null)
                if (!iptvHasLoaded && freshLibs.any { it.kind.equals("iptv", ignoreCase = true) }) {
                    loadIptvChannels(append = false, overrideLibraryId = selectedIptvLibraryId)
                }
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

    // Auto-refresh Continue Watching & catalog whenever the app returns to foreground (e.g. after watching on macOS)
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, currentUser, activePlayback) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME && currentUser != null && activePlayback == null) {
                refreshCatalog()
                detailItem?.let { current ->
                    scope.launch { runCatching { detailItem = repository.getItem(current.id) } }
                }
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
        }
    }

    // Load & filter Live TV (IPTV) channels when Live TV tab, selected IPTV source, or filters change
    LaunchedEffect(activeTab, currentUser, selectedIptvLibraryId, iptvSelectedCategory, iptvSelectedCountry, iptvSearchQuery, iptvHideOffline, iptvOnlineOnly) {
        if (currentUser == null || activeTab != MainTab.IPTV) return@LaunchedEffect
        if (iptvSearchQuery.isNotBlank()) {
            delay(280)
        }
        loadIptvChannels(append = false, overrideLibraryId = selectedIptvLibraryId)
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

    // Intuitive Android hardware/gesture Back navigation (PlayerScreen handles its own Back to sync stop progress first)
    BackHandler(enabled = activePlayback == null && (detailItem != null || activeSeriesDetail != null || activeTab != MainTab.HOME)) {
        when {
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
                isInPipMode = isInPipMode,
                onSetFullscreen = onSetFullscreen,
                onEnterPip = onEnterPip,
                onUpdateAutoPip = onUpdateAutoPip,
                onPlayNext = { nextItem, remaining ->
                    activePlayback = ActivePlayback(nextItem, resume = false, queue = remaining)
                },
                onClose = {
                    onSetFullscreen(false)
                    onUpdateAutoPip(false, Rational(16, 9))
                    val wasLive = pb.liveStreamUrl != null
                    activePlayback = null
                    if (wasLive) {
                        if (activeTab == MainTab.IPTV) {
                            loadIptvChannels(append = false, overrideLibraryId = selectedIptvLibraryId)
                        }
                    } else {
                        refreshCatalog()
                        detailItem?.let { current ->
                            scope.launch { runCatching { detailItem = repository.getItem(current.id) } }
                        }
                    }
                },
                liveStreamUrl = pb.liveStreamUrl,
                liveChannelId = pb.liveChannelId,
                liveHeaders = pb.liveHeaders,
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
                selectedIptvLibraryId = selectedIptvLibraryId,
                shows = shows,
                activeSeriesDetail = activeSeriesDetail,
                selectedSeasonNumber = selectedSeasonNumber,
                resumeItems = resumeItems,
                allItems = allItems,
                searchQuery = searchQuery,
                searchItems = searchItems,
                searchShows = searchShows,
                iptvChannels = iptvChannels,
                iptvCategories = iptvCategories,
                iptvCountries = iptvCountries,
                iptvTotalCount = iptvTotalCount,
                iptvSelectedCategory = iptvSelectedCategory,
                iptvSelectedCountry = iptvSelectedCountry,
                iptvSearchQuery = iptvSearchQuery,
                iptvHideOffline = iptvHideOffline,
                iptvOnlineOnly = iptvOnlineOnly,
                isLoadingIptv = isLoadingIptv,
                iptvHasLoaded = iptvHasLoaded,
                iptvError = iptvError,
                isCheckingIptvStatus = isCheckingIptvStatus,
                isScanning = isScanning,
                statusBanner = statusBanner,
                posterUrlFor = { rel -> repository.buildPosterUrl(rel) },
                onSelectTab = { tab ->
                    activeTab = tab
                    if (tab != MainTab.SHOWS) activeSeriesDetail = null
                    if (tab == MainTab.HOME) refreshCatalog()
                },
                onSelectLibrary = { id ->
                    val target = libraries.firstOrNull { it.id == id }
                    if (target != null && target.kind.equals("iptv", ignoreCase = true)) {
                        selectIptvLibrary(target.id)
                        activeTab = MainTab.IPTV
                    } else {
                        selectedLibraryId = id
                    }
                },
                onSelectIptvLibrary = { libId ->
                    selectIptvLibrary(libId)
                },
                onOpenSeries = { sid -> openSeries(sid) },
                onSelectSeason = { sn -> selectedSeasonNumber = sn },
                onBackToShows = { activeSeriesDetail = null },
                onOpenItemDetail = { item -> openItemDetail(item) },
                onPlayItem = { item, resume, queue ->
                    activePlayback = ActivePlayback(item, resume = resume, queue = queue)
                },
                onSearchQueryChange = { q -> searchQuery = q },
                onIptvCategoryChange = { cat -> iptvSelectedCategory = cat },
                onIptvCountryChange = { country -> iptvSelectedCountry = country },
                onIptvSearchChange = { q -> iptvSearchQuery = q },
                onIptvHideOfflineChange = { hide ->
                    iptvHideOffline = hide
                    if (hide) iptvOnlineOnly = false
                },
                onIptvOnlineOnlyChange = { only ->
                    iptvOnlineOnly = only
                    if (only) iptvHideOffline = false
                },
                onIptvLoadMore = { loadIptvChannels(append = true, overrideLibraryId = selectedIptvLibraryId) },
                onIptvRetry = { loadIptvChannels(append = false, overrideLibraryId = selectedIptvLibraryId) },
                onPlayIptvChannel = { ch ->
                    activePlayback = ActivePlayback(
                        item = ch.toLiveMediaItem(),
                        resume = false,
                        liveStreamUrl = ch.streamUrl,
                        liveChannelId = ch.id,
                        liveHeaders = ch.liveHeaders(),
                    )
                },
                onCheckIptvStatus = {
                    scope.launch {
                        if (isCheckingIptvStatus) return@launch
                        isCheckingIptvStatus = true
                        showBanner("Mengecek status channel IPTV (maks. 200 channel)...")
                        runCatching {
                            val rep = repository.checkIptvStatus(
                                libraryId = selectedIptvLibraryId,
                                country = iptvSelectedCountry.takeIf { it.isNotBlank() },
                                category = iptvSelectedCategory.takeIf { it.isNotBlank() },
                                search = iptvSearchQuery.trim().takeIf { it.isNotBlank() },
                                limit = 200,
                            )
                            loadIptvChannels(append = false, overrideLibraryId = selectedIptvLibraryId)
                            showBanner("Cek status: ${rep.online} online, ${rep.offline} offline (dari ${rep.checked})")
                        }.onFailure {
                            showBanner("Gagal cek status: ${it.localizedMessage}")
                        }
                        isCheckingIptvStatus = false
                    }
                },
                onScanIptv = {
                    scope.launch {
                        val iptvLib = libraries.firstOrNull {
                            selectedIptvLibraryId != null && it.id == selectedIptvLibraryId
                        } ?: libraries.firstOrNull { it.kind.equals("iptv", ignoreCase = true) }
                        if (iptvLib == null) {
                            showBanner("Belum ada library IPTV di server.")
                            return@launch
                        }
                        isScanning = true
                        showBanner("Memperbarui daftar channel ${iptvLib.name}...")
                        runCatching {
                            val rep = repository.scanLibrary(iptvLib.id)
                            refreshCatalog()
                            loadIptvChannels(append = false, overrideLibraryId = selectedIptvLibraryId)
                            showBanner("${iptvLib.name} diperbarui: ${rep.scannedFiles} channel")
                        }.onFailure {
                            showBanner("Gagal update IPTV: ${it.localizedMessage}")
                        }
                        isScanning = false
                    }
                },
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
                    onSetFullscreen(false)
                    onUpdateAutoPip(false, Rational(16, 9))
                    repository.logout()
                    currentUser = null
                    detailItem = null
                    activeSeriesDetail = null
                    activePlayback = null
                    selectedIptvLibraryId = null
                    iptvChannels = emptyList()
                    iptvCategories = emptyList()
                    iptvCountries = emptyList()
                    iptvTotalCount = 0L
                    iptvHasLoaded = false
                    iptvError = null
                    activeTab = MainTab.HOME
                },
            )
        }
    }
}
