package dev.jellyrust.android.data.api

import dev.jellyrust.android.data.model.ArtworkRefreshResult
import dev.jellyrust.android.data.model.AuthResponse
import dev.jellyrust.android.data.model.AuthenticateRequest
import dev.jellyrust.android.data.model.ItemsResponse
import dev.jellyrust.android.data.model.LibraryDto
import dev.jellyrust.android.data.model.MediaItemDto
import dev.jellyrust.android.data.model.PlaybackProgressDto
import dev.jellyrust.android.data.model.PlaybackProgressRequest
import dev.jellyrust.android.data.model.SeasonDto
import dev.jellyrust.android.data.model.SeriesDetailDto
import dev.jellyrust.android.data.model.SeriesListResponse
import retrofit2.http.Body
import retrofit2.http.GET
import retrofit2.http.POST
import retrofit2.http.Path
import retrofit2.http.Query

interface JellyRustApi {
    @POST("Users/Register")
    suspend fun register(@Body request: AuthenticateRequest): AuthResponse

    @POST("Users/AuthenticateByName")
    suspend fun login(@Body request: AuthenticateRequest): AuthResponse

    @GET("Libraries")
    suspend fun listLibraries(): List<LibraryDto>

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

    @POST("Sessions/Playing/Progress")
    suspend fun reportProgress(@Body request: PlaybackProgressRequest): PlaybackProgressDto
}
