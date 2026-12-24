import Foundation
import Observation

enum SidebarSection: Hashable {
    case home
    case shows
    case library(String)
}

@MainActor
@Observable
final class AppState {
    var serverURL: String = "http://127.0.0.1:8096"
    var user: UserDto?
    var libraries: [LibraryDto] = []
    var selectedSection: SidebarSection = .home
    var shows: [SeriesDto] = []
    var activeSeriesDetail: SeriesDetailDto? = nil
    var selectedSeasonNumber: Int = 1
    var resumeItems: [MediaItemDto] = []
    var items: [MediaItemDto] = []
    var searchQuery: String = ""
    var activeItem: MediaItemDto? = nil
    var errorMessage: String? = nil
    var statusMessage: String? = nil
    var isLoading: Bool = false

    private(set) var client: JellyRustClient?

    var selectedLibraryId: String? {
        if case let .library(id) = selectedSection { return id }
        return nil
    }

    func authenticate(url: String, username: String, password: String, register: Bool) async {
        isLoading = true
        errorMessage = nil
        let api = JellyRustClient(baseURL: url)
        do {
            let auth = try await api.authenticate(username: username, password: password, register: register)
            self.serverURL = url
            self.client = api
            self.user = auth.user
            await refreshAll()
        } catch {
            self.errorMessage = error.localizedDescription
        }
        isLoading = false
    }

    func logout() {
        client = nil
        user = nil
        activeItem = nil
        activeSeriesDetail = nil
        libraries = []
        shows = []
        items = []
        resumeItems = []
    }

    func refreshAll() async {
        guard let client else { return }
        do {
            libraries = try await client.listLibraries()
            shows = try await client.listShows()
            resumeItems = try await client.getResumeItems()
            items = try await client.listItems(libraryId: selectedLibraryId, search: searchQuery)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func openSeries(_ seriesId: String) async {
        guard let client else { return }
        do {
            let detail = try await client.getShowDetail(seriesId: seriesId)
            activeSeriesDetail = detail
            selectedSeasonNumber = detail.seasons.first?.seasonNumber ?? 1
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func refreshItemArtwork(_ itemId: String) async {
        guard let client else { return }
        if let res = try? await client.refreshItemArtwork(itemId: itemId) {
            statusMessage = "Thumbnail diperbarui (\(res.source))."
            await refreshAll()
        }
    }

    func scanSelectedLibrary() async {
        guard let client, let libId = selectedLibraryId else { return }
        statusMessage = "Memindai folder library..."
        do {
            try await client.scanLibrary(id: libId)
            await refreshAll()
            statusMessage = "Scan library selesai."
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
