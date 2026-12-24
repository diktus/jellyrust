import Foundation
import Observation

enum SidebarSection: Hashable {
    case home
    case allLibraries
    case shows
    case search
    case library(String)
}

@MainActor
@Observable
final class AppState {
    private static let urlKey = "jellyrust_server_url"
    private static let tokenKey = "jellyrust_access_token"

    var serverURL: String = UserDefaults.standard.string(forKey: AppState.urlKey) ?? "http://192.168.101.21:8096"
    var serverName: String = "JellyRust STB"
    var transcodingEnabled: Bool = false
    var user: UserDto?
    var libraries: [LibraryDto] = []
    var selectedSection: SidebarSection = .home
    var filterUnwatched: Bool = false
    var shows: [SeriesDto] = []
    var activeSeriesDetail: SeriesDetailDto? = nil
    var selectedSeasonNumber: Int = 1
    var selectedItem: MediaItemDto? = nil
    var resumeItems: [MediaItemDto] = []
    var items: [MediaItemDto] = []
    var searchQuery: String = ""
    var activePlayback: PlaybackRequest? = nil
    var errorMessage: String? = nil
    var statusMessage: String? = nil
    var isLoading: Bool = false

    private(set) var client: JellyRustClient?

    var selectedLibraryId: String? {
        if case let .library(id) = selectedSection { return id }
        return nil
    }

    var filteredItems: [MediaItemDto] {
        filterUnwatched ? items.filter { !$0.played } : items
    }

    func restoreSessionIfAvailable() async {
        guard user == nil,
              let savedURL = UserDefaults.standard.string(forKey: Self.urlKey),
              let savedToken = UserDefaults.standard.string(forKey: Self.tokenKey),
              !savedToken.isEmpty else { return }
        isLoading = true
        let api = JellyRustClient(baseURL: savedURL, token: savedToken)
        if let info = try? await api.publicInfo() {
            serverName = info.serverName
            transcodingEnabled = info.transcodingEnabled
        }
        if let me = try? await api.me() {
            serverURL = savedURL
            client = api
            user = me
            await refreshAll()
        }
        isLoading = false
    }

    func authenticate(url: String, username: String, password: String, register: Bool) async {
        isLoading = true
        errorMessage = nil
        let cleanURL = url.trimmingCharacters(in: .whitespacesAndNewlines)
        let api = JellyRustClient(baseURL: cleanURL)
        do {
            if let info = try? await api.publicInfo() {
                serverName = info.serverName
                transcodingEnabled = info.transcodingEnabled
            }
            let auth = try await api.authenticate(username: username, password: password, register: register)
            UserDefaults.standard.set(cleanURL, forKey: Self.urlKey)
            UserDefaults.standard.set(auth.accessToken, forKey: Self.tokenKey)
            self.serverURL = cleanURL
            self.client = api
            self.user = auth.user
            await refreshAll()
        } catch {
            self.errorMessage = error.localizedDescription
        }
        isLoading = false
    }

    func logout() {
        UserDefaults.standard.removeObject(forKey: Self.tokenKey)
        client = nil
        user = nil
        activePlayback = nil
        selectedItem = nil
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
            let query = selectedSection == .search ? searchQuery : nil
            shows = try await client.listShows(libraryId: selectedLibraryId, search: query)
            resumeItems = try await client.getResumeItems()
            items = try await client.listItems(libraryId: selectedLibraryId, search: query)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func openItemDetail(_ item: MediaItemDto) async {
        guard let client else {
            selectedItem = item
            return
        }
        if let fresh = try? await client.getItem(itemId: item.id) {
            selectedItem = fresh
        } else {
            selectedItem = item
        }
    }

    func startPlayback(_ item: MediaItemDto, resume: Bool, queue: [MediaItemDto] = []) {
        activePlayback = PlaybackRequest(item: item, resume: resume, nextQueue: queue)
    }

    func toggleWatched(_ item: MediaItemDto) async {
        guard let client else { return }
        let nextPlayed = !item.played
        let pos = nextPlayed ? (item.durationSecs ?? 0) : 0
        await client.reportStopped(itemId: item.id, positionSecs: pos, played: nextPlayed)
        statusMessage = nextPlayed ? "Ditandai sudah ditonton." : "Ditandai belum ditonton."
        await refreshAll()
        if selectedItem?.id == item.id {
            selectedItem = try? await client.getItem(itemId: item.id)
        }
    }

    func openSeries(_ seriesId: String) async {
        guard let client else { return }
        do {
            let detail = try await client.getShowDetail(seriesId: seriesId)
            selectedItem = nil
            selectedSection = .shows
            activeSeriesDetail = detail
            selectedSeasonNumber = detail.seasons.first?.seasonNumber ?? 1
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func refreshItemArtwork(_ itemId: String) async {
        guard let client else { return }
        if let res = try? await client.refreshItemArtwork(itemId: itemId) {
            statusMessage = "Poster diperbarui (\(res.source))."
            await refreshAll()
            if selectedItem?.id == itemId {
                selectedItem = try? await client.getItem(itemId: itemId)
            }
        }
    }

    func refreshShowArtwork(_ seriesId: String) async {
        guard let client else { return }
        if let res = try? await client.refreshShowArtwork(seriesId: seriesId) {
            statusMessage = "Poster serial diperbarui (\(res.source))."
            await refreshAll()
            if activeSeriesDetail?.series.id == seriesId {
                await openSeries(seriesId)
            }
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
