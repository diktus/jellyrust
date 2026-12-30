package dev.jellyrust.android.data.api

import dev.jellyrust.android.data.model.ArtworkRefreshResult
import dev.jellyrust.android.data.model.AuthResponse
import dev.jellyrust.android.data.model.AuthenticateRequest
import dev.jellyrust.android.data.model.ItemsResponse
import dev.jellyrust.android.data.model.LibraryDto
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.PlaybackProgressDto
import dev.jellyrust.android.data.model.PlaybackProgressRequest
import dev.jellyrust.android.data.model.PublicSystemInfoDto
import dev.jellyrust.android.data.model.ScanReportDto
import dev.jellyrust.android.data.model.SeasonDto
import dev.jellyrust.android.data.model.SeriesDetailDto
import dev.jellyrust.android.data.model.SeriesListResponse
import dev.jellyrust.android.data.model.SubtitlePreferenceRequest
import dev.jellyrust.android.data.model.SubtitlePreferenceResponse
import dev.jellyrust.android.data.model.SubtitleTrackDto
import dev.jellyrust.android.data.model.UploadSubtitleRequest
import dev.jellyrust.android.data.model.UserDto
import retrofit2.http.Body
import retrofit2.http.GET
import retrofit2.http.POST
import retrofit2.http.Path
import retrofit2.http.Query

interface JellyRustApi {
    @GET("System/Info/Public")
    suspend fun getPublicInfo(): PublicSystemInfoDto

    @POST("Users/Register")
    suspend fun register(@Body request: AuthenticateRequest): AuthResponse

    @POST("Users/AuthenticateByName")
    suspend fun login(@Body request: AuthenticateRequest): AuthResponse

    @GET("Users/Me")
    suspend fun me(): UserDto

    @GET("Libraries")
    suspend fun listLibraries(): List<LibraryDto>

    @POST("Libraries/{id}/Scan")
    suspend fun scanLibrary(@Path("id") libraryId: String): ScanReportDto

    @GET("Items")
    suspend fun listItems(
        @Query("library_id") libraryId: String? = null,
        @Query("search") search: String? = null,
    ): ItemsResponse

    @GET("Items/Resume")
    suspend fun getResumeItems(): ItemsResponse

    @GET("Items/{id}")
    suspend fun getItem(@Path("id") id: String): MediaItemDto

    @GET("Shows")
    suspend fun listShows(
        @Query("library_id") libraryId: String? = null,
        @Query("search") search: String? = null,
    ): SeriesListResponse

    @GET("Shows/{id}")
    suspend fun getShowDetail(@Path("id") seriesId: String): SeriesDetailDto

    @GET("Shows/{id}/Seasons")
    suspend fun getShowSeasons(@Path("id") seriesId: String): List<SeasonDto>

    @POST("Items/{id}/Images/Refresh")
    suspend fun refreshItemArtwork(@Path("id") itemId: String): ArtworkRefreshResult

    @POST("Shows/{id}/Images/Refresh")
    suspend fun refreshShowArtwork(@Path("id") seriesId: String): ArtworkRefreshResult

    @POST("Items/{id}/Subtitles")
    suspend fun uploadSubtitle(
        @Path("id") itemId: String,
        @Body request: UploadSubtitleRequest,
    ): SubtitleTrackDto

    @POST("Items/{id}/SubtitlePreference")
    suspend fun setSubtitlePreference(
        @Path("id") itemId: String,
        @Body request: SubtitlePreferenceRequest,
    ): SubtitlePreferenceResponse

    @GET("Iptv/Channels")
    suspend fun listIptvChannels(
        @Query("library_id") libraryId: String? = null,
        @Query("category") category: String? = null,
        @Query("country") country: String? = null,
        @Query("search") search: String? = null,
        @Query("hide_offline") hideOffline: Boolean? = null,
        @Query("online_only") onlineOnly: Boolean? = null,
        @Query("limit") limit: Int = 120,
        @Query("offset") offset: Int = 0,
    ): dev.jellyrust.android.data.model.IptvChannelsResponse

    @POST("Iptv/CheckStatus")
    suspend fun checkIptvStatus(
        @Body request: dev.jellyrust.android.data.model.IptvHealthCheckRequest,
    ): dev.jellyrust.android.data.model.IptvHealthCheckResponse

    @POST("Iptv/Channels/{id}/Status")
    suspend fun reportIptvStatus(
        @Path("id") channelId: String,
        @Body request: dev.jellyrust.android.data.model.IptvStatusReportRequest,
    ): kotlinx.serialization.json.JsonObject

    @POST("Sessions/Playing/Progress")
    suspend fun reportProgress(@Body request: PlaybackProgressRequest): PlaybackProgressDto

    @POST("Sessions/Playing/Stopped")
    suspend fun reportStopped(@Body request: PlaybackProgressRequest): PlaybackProgressDto
}
