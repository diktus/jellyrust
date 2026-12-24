package dev.jellyrust.android.data.repository

import dev.jellyrust.android.data.api.JellyRustApi
import dev.jellyrust.android.data.model.ArtworkRefreshResult
import dev.jellyrust.android.data.model.AuthResponse
import dev.jellyrust.android.data.model.AuthenticateRequest
import dev.jellyrust.android.data.model.LibraryDto
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.PlaybackProgressRequest
import dev.jellyrust.android.data.model.SeriesDetailDto
import dev.jellyrust.android.data.model.SeriesDto
import dev.jellyrust.android.data.model.StreamMode
import kotlinx.serialization.json.Json
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import retrofit2.Retrofit
import retrofit2.converter.kotlinx.serialization.asConverterFactory

class JellyRustRepository {
    private val json = Json { ignoreUnknownKeys = true }

    var serverUrl: String = ""
        private set
    var accessToken: String? = null
        private set

    private var api: JellyRustApi? = null

    private fun ensureClient(baseUrl: String): JellyRustApi {
        val normalized = baseUrl.trimEnd('/') + "/"
        if (api != null && serverUrl == normalized.trimEnd('/')) {
            return api!!
        }
        serverUrl = normalized.trimEnd('/')
        val okHttp = OkHttpClient.Builder()
            .addInterceptor { chain ->
                val reqBuilder = chain.request().newBuilder()
                accessToken?.let { tok ->
                    reqBuilder
                        .header("Authorization", "Bearer $tok")
                        .header("X-Emby-Token", tok)
                }
                chain.proceed(reqBuilder.build())
            }
            .build()

        val retrofit = Retrofit.Builder()
            .baseUrl(normalized)
            .client(okHttp)
            .addConverterFactory(json.asConverterFactory("application/json".toMediaType()))
            .build()

        return retrofit.create(JellyRustApi::class.java).also { api = it }
    }

    suspend fun authenticate(url: String, username: String, password: String, register: Boolean): AuthResponse {
        val client = ensureClient(url)
        val body = AuthenticateRequest(username, password)
        val res = if (register) client.register(body) else client.login(body)
        accessToken = res.accessToken
        return res
    }

    fun logout() {
        accessToken = null
    }

    suspend fun listLibraries(): List<LibraryDto> = requireNotNull(api).listLibraries()

    suspend fun listItems(libraryId: String? = null, search: String? = null): List<MediaItemDto> =
        requireNotNull(api).listItems(libraryId, search).items

    suspend fun getResumeItems(): List<MediaItemDto> = requireNotNull(api).getResumeItems().items

    suspend fun listShows(libraryId: String? = null): List<SeriesDto> =
        requireNotNull(api).listShows(libraryId).series

    suspend fun getShowDetail(seriesId: String): SeriesDetailDto =
        requireNotNull(api).getShowDetail(seriesId)

    suspend fun refreshItemArtwork(itemId: String): ArtworkRefreshResult =
        requireNotNull(api).refreshItemArtwork(itemId)

    suspend fun refreshShowArtwork(seriesId: String): ArtworkRefreshResult =
        requireNotNull(api).refreshShowArtwork(seriesId)

    suspend fun reportProgress(itemId: String, positionSecs: Double, isPaused: Boolean) {
        requireNotNull(api).reportProgress(
            PlaybackProgressRequest(itemId = itemId, positionSecs = positionSecs, isPaused = isPaused)
        )
    }

    fun buildStreamUrl(itemId: String, mode: StreamMode): String {
        val tok = accessToken.orEmpty()
        return when (mode) {
            StreamMode.DIRECT -> "$serverUrl/Videos/$itemId/stream?api_key=$tok"
            StreamMode.HLS -> "$serverUrl/Videos/$itemId/master.m3u8?api_key=$tok"
        }
    }

    fun buildSubtitleUrl(itemId: String, subtitleId: String): String {
        val tok = accessToken.orEmpty()
        return "$serverUrl/Videos/$itemId/Subtitles/$subtitleId/Stream.vtt?api_key=$tok"
    }

    fun buildPosterUrl(relativePath: String?): String? {
        if (relativePath.isNullOrBlank()) return null
        val tok = accessToken.orEmpty()
        val sep = if (relativePath.contains("?")) "&" else "?"
        return "$serverUrl$relativePath${sep}api_key=$tok"
    }
}
