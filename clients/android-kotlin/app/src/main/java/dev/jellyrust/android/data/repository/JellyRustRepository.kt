package dev.jellyrust.android.data.repository

import android.content.Context
import dev.jellyrust.android.data.api.JellyRustApi
import dev.jellyrust.android.data.model.ArtworkRefreshResult
import dev.jellyrust.android.data.model.AuthResponse
import dev.jellyrust.android.data.model.AuthenticateRequest
import dev.jellyrust.android.data.model.LibraryDto
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.PlaybackProgressRequest
import dev.jellyrust.android.data.model.PublicSystemInfoDto
import dev.jellyrust.android.data.model.ScanReportDto
import dev.jellyrust.android.data.model.SeriesDetailDto
import dev.jellyrust.android.data.model.SeriesDto
import dev.jellyrust.android.data.model.StreamMode
import dev.jellyrust.android.data.model.UserDto
import kotlinx.serialization.json.Json
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import retrofit2.Retrofit
import retrofit2.converter.kotlinx.serialization.asConverterFactory
import java.util.concurrent.TimeUnit

class JellyRustRepository(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences("jellyrust_session", Context.MODE_PRIVATE)
    private val json = Json {
        ignoreUnknownKeys = true
        coerceInputValues = true
    }

    var serverUrl: String = prefs.getString(KEY_SERVER_URL, "http://192.168.101.21:8096") ?: "http://192.168.101.21:8096"
        private set
    var accessToken: String? = prefs.getString(KEY_TOKEN, null)
        private set
    var serverInfo: PublicSystemInfoDto? = null
        private set

    val transcodingEnabled: Boolean
        get() = serverInfo?.transcodingEnabled == true

    private var api: JellyRustApi? = null

    private fun ensureClient(baseUrl: String): JellyRustApi {
        val clean = baseUrl.trim().let {
            if (it.startsWith("http://") || it.startsWith("https://")) it else "http://$it"
        }.trimEnd('/')
        val normalized = "$clean/"
        if (api != null && serverUrl == clean) {
            return api!!
        }
        serverUrl = clean
        val okHttp = OkHttpClient.Builder()
            .connectTimeout(15, TimeUnit.SECONDS)
            .readTimeout(120, TimeUnit.SECONDS)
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

    suspend fun tryRestoreSession(): UserDto? {
        val savedTok = prefs.getString(KEY_TOKEN, null) ?: return null
        val savedUrl = prefs.getString(KEY_SERVER_URL, null) ?: return null
        accessToken = savedTok
        val client = ensureClient(savedUrl)
        return runCatching {
            serverInfo = runCatching { client.getPublicInfo() }.getOrNull()
            client.me()
        }.onFailure {
            accessToken = null
            prefs.edit().remove(KEY_TOKEN).apply()
        }.getOrNull()
    }

    suspend fun authenticate(url: String, username: String, password: String, register: Boolean): AuthResponse {
        val client = ensureClient(url)
        val body = AuthenticateRequest(username.trim(), password)
        val res = if (register) client.register(body) else client.login(body)
        accessToken = res.accessToken
        serverInfo = runCatching { client.getPublicInfo() }.getOrNull()
        prefs.edit()
            .putString(KEY_SERVER_URL, serverUrl)
            .putString(KEY_TOKEN, res.accessToken)
            .putString(KEY_USERNAME, res.user.username)
            .apply()
        return res
    }

    fun savedUsername(): String = prefs.getString(KEY_USERNAME, "") ?: ""

    fun logout() {
        accessToken = null
        prefs.edit().remove(KEY_TOKEN).apply()
    }

    suspend fun listLibraries(): List<LibraryDto> = requireNotNull(api).listLibraries()

    suspend fun scanLibrary(libraryId: String): ScanReportDto = requireNotNull(api).scanLibrary(libraryId)

    suspend fun listItems(libraryId: String? = null, search: String? = null): List<MediaItemDto> =
        requireNotNull(api).listItems(libraryId, search).items

    suspend fun getItem(id: String): MediaItemDto = requireNotNull(api).getItem(id)

    suspend fun getResumeItems(): List<MediaItemDto> = requireNotNull(api).getResumeItems().items

    suspend fun listShows(libraryId: String? = null, search: String? = null): List<SeriesDto> =
        requireNotNull(api).listShows(libraryId, search).series

    suspend fun getShowDetail(seriesId: String): SeriesDetailDto =
        requireNotNull(api).getShowDetail(seriesId)

    suspend fun listIptvChannels(
        libraryId: String? = null,
        category: String? = null,
        country: String? = null,
        search: String? = null,
        hideOffline: Boolean = false,
        onlineOnly: Boolean = false,
        limit: Int = 120,
        offset: Int = 0,
    ) = requireNotNull(api).listIptvChannels(
        libraryId = libraryId,
        category = category,
        country = country,
        search = search,
        hideOffline = if (!onlineOnly && hideOffline) true else null,
        onlineOnly = if (onlineOnly) true else null,
        limit = limit,
        offset = offset,
    )

    suspend fun checkIptvStatus(
        libraryId: String? = null,
        country: String? = null,
        category: String? = null,
        search: String? = null,
        limit: Int = 200,
    ) = requireNotNull(api).checkIptvStatus(
        dev.jellyrust.android.data.model.IptvHealthCheckRequest(
            libraryId = libraryId,
            country = country,
            category = category,
            search = search,
            limit = limit,
        )
    )

    suspend fun reportIptvStatus(channelId: String, online: Boolean) {
        runCatching {
            requireNotNull(api).reportIptvStatus(
                channelId,
                dev.jellyrust.android.data.model.IptvStatusReportRequest(
                    status = if (online) "online" else "offline",
                ),
            )
        }
    }

    suspend fun refreshItemArtwork(itemId: String): ArtworkRefreshResult =
        requireNotNull(api).refreshItemArtwork(itemId)

    suspend fun refreshShowArtwork(seriesId: String): ArtworkRefreshResult =
        requireNotNull(api).refreshShowArtwork(seriesId)

    suspend fun uploadSubtitle(
        itemId: String,
        filename: String,
        content: String,
        language: String? = null,
        title: String? = null,
    ) = requireNotNull(api).uploadSubtitle(
        itemId,
        dev.jellyrust.android.data.model.UploadSubtitleRequest(
            filename = filename,
            content = content,
            language = language,
            title = title,
        ),
    )

    suspend fun setSubtitlePreference(itemId: String, preferredSubtitle: String?) {
        requireNotNull(api).setSubtitlePreference(
            itemId,
            dev.jellyrust.android.data.model.SubtitlePreferenceRequest(
                preferredSubtitle = preferredSubtitle,
            ),
        )
    }

    suspend fun reportProgress(itemId: String, positionSecs: Double, isPaused: Boolean, played: Boolean? = null) {
        requireNotNull(api).reportProgress(
            PlaybackProgressRequest(
                itemId = itemId,
                positionSecs = positionSecs,
                isPaused = isPaused,
                played = played,
            )
        )
    }

    suspend fun reportStopped(itemId: String, positionSecs: Double, played: Boolean? = null) {
        requireNotNull(api).reportStopped(
            PlaybackProgressRequest(
                itemId = itemId,
                positionSecs = positionSecs,
                isPaused = true,
                played = played,
            )
        )
    }

    fun buildStreamUrl(itemId: String, mode: StreamMode): String {
        val tok = accessToken.orEmpty()
        return when (mode) {
            StreamMode.DIRECT -> "$serverUrl/Videos/$itemId/stream?api_key=$tok"
            StreamMode.HLS -> "$serverUrl/Videos/$itemId/master.m3u8?api_key=$tok"
        }
    }

    fun buildSubtitleUrl(itemId: String, subtitleId: String, offsetSecs: Double = 0.0): String {
        val tok = accessToken.orEmpty()
        val off = if (kotlin.math.abs(offsetSecs) >= 0.0005) {
            String.format(java.util.Locale.US, "&offset=%.2f", offsetSecs)
        } else {
            ""
        }
        return "$serverUrl/Videos/$itemId/Subtitles/$subtitleId/Stream.vtt?api_key=$tok$off"
    }

    fun buildPosterUrl(relativePath: String?): String? {
        if (relativePath.isNullOrBlank()) return null
        val tok = accessToken.orEmpty()
        val sep = if (relativePath.contains("?")) "&" else "?"
        return "$serverUrl$relativePath${sep}api_key=$tok"
    }

    companion object {
        private const val KEY_SERVER_URL = "server_url"
        private const val KEY_TOKEN = "access_token"
        private const val KEY_USERNAME = "username"
    }
}
