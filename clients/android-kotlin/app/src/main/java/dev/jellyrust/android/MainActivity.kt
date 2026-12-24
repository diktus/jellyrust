package dev.jellyrust.android

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.*
import dev.jellyrust.android.data.model.LibraryDto
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.SeriesDetailDto
import dev.jellyrust.android.data.model.SeriesDto
import dev.jellyrust.android.data.repository.JellyRustRepository
import dev.jellyrust.android.ui.screens.HomeScreen
import dev.jellyrust.android.ui.screens.LoginScreen
import dev.jellyrust.android.ui.screens.PlayerScreen
import dev.jellyrust.android.ui.theme.JellyRustTheme
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            JellyRustTheme {
                JellyRustAndroidApp()
            }
        }
    }
}

@Composable
private fun JellyRustAndroidApp() {
    val repository = remember { JellyRustRepository() }
    val scope = rememberCoroutineScope()

    var loggedInUser by remember { mutableStateOf<String?>(null) }
    var isLoading by remember { mutableStateOf(false) }
    var errorMsg by remember { mutableStateOf<String?>(null) }

    var libraries by remember { mutableStateOf<List<LibraryDto>>(emptyList()) }
    var selectedLibraryId by remember { mutableStateOf<String?>(null) }
    var showingShowsTab by remember { mutableStateOf(false) }
    var shows by remember { mutableStateOf<List<SeriesDto>>(emptyList()) }
    var activeSeriesDetail by remember { mutableStateOf<SeriesDetailDto?>(null) }
    var selectedSeasonNumber by remember { mutableIntStateOf(1) }
    var resumeItems by remember { mutableStateOf<List<MediaItemDto>>(emptyList()) }
    var items by remember { mutableStateOf<List<MediaItemDto>>(emptyList()) }
    var activeItem by remember { mutableStateOf<MediaItemDto?>(null) }

    fun refreshCatalog(libId: String? = selectedLibraryId) {
        scope.launch {
            runCatching {
                libraries = repository.listLibraries()
                shows = repository.listShows()
                resumeItems = repository.getResumeItems()
                items = repository.listItems(libraryId = libId)
            }
        }
    }

    when {
        loggedInUser == null -> {
            LoginScreen(
                errorMessage = errorMsg,
                isLoading = isLoading,
                onAuthenticate = { url, user, pass, register ->
                    scope.launch {
                        isLoading = true
                        errorMsg = null
                        runCatching {
                            val auth = repository.authenticate(url, user, pass, register)
                            loggedInUser = auth.user.username
                            refreshCatalog(null)
                        }.onFailure { err ->
                            errorMsg = err.localizedMessage ?: "Autentikasi gagal"
                        }
                        isLoading = false
                    }
                },
            )
        }
        activeItem != null -> {
            PlayerScreen(
                item = activeItem!!,
                repository = repository,
                onClose = {
                    activeItem = null
                    refreshCatalog()
                },
            )
        }
        else -> {
            HomeScreen(
                username = loggedInUser!!,
                libraries = libraries,
                selectedLibraryId = selectedLibraryId,
                showingShowsTab = showingShowsTab,
                shows = shows,
                activeSeriesDetail = activeSeriesDetail,
                selectedSeasonNumber = selectedSeasonNumber,
                resumeItems = resumeItems,
                items = items,
                onSelectLibrary = { id ->
                    showingShowsTab = false
                    activeSeriesDetail = null
                    selectedLibraryId = id
                    refreshCatalog(id)
                },
                onSelectShowsTab = {
                    showingShowsTab = true
                    activeSeriesDetail = null
                    scope.launch { runCatching { shows = repository.listShows() } }
                },
                onOpenSeries = { seriesId ->
                    scope.launch {
                        runCatching {
                            val detail = repository.getShowDetail(seriesId)
                            activeSeriesDetail = detail
                            selectedSeasonNumber = detail.seasons.firstOrNull()?.seasonNumber ?: 1
                        }
                    }
                },
                onSelectSeason = { seasonNum -> selectedSeasonNumber = seasonNum },
                onBackToShows = { activeSeriesDetail = null },
                onRefreshThumb = { itemId ->
                    scope.launch {
                        runCatching {
                            repository.refreshItemArtwork(itemId)
                            refreshCatalog()
                        }
                    }
                },
                onPlayItem = { item -> activeItem = item },
                onLogout = {
                    repository.logout()
                    loggedInUser = null
                },
            )
        }
    }
}
