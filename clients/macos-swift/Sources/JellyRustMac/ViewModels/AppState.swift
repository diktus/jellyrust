import Foundation
import Observation

enum SidebarSection: Hashable {
    case home
    case allLibraries
    case shows
    case iptv
    case search
    case library(String)
}

enum LibrarySortMode: String, CaseIterable, Identifiable {
    case recent = "Terbaru"
    case title = "Judul A–Z"

    var id: String { rawValue }
}

enum IptvLoadTarget: Hashable {
    case all
    case library(String)

    var libraryId: String? {
        if case let .library(id) = self { return id }
        return nil
    }
}

@MainActor
@Observable
final class AppState {
    private static let urlKey = "jellyrust_server_url"
    private static let tokenKey = "jellyrust_access_token"

    var serverURL: String = UserDefaults.standard.string(forKey: AppState.urlKey) ?? "http://192.168.101.21:8096"
    var accessToken: String = UserDefaults.standard.string(forKey: AppState.tokenKey) ?? ""
    var serverName: String = "JellyRust STB"
    var transcodingEnabled: Bool = false
    var user: UserDto?
    var libraries: [LibraryDto] = []
    var selectedSection: SidebarSection = .home
    var filterUnwatched: Bool = false
    var sortMode: LibrarySortMode = .recent
    var shows: [SeriesDto] = []
    var activeSeriesDetail: SeriesDetailDto? = nil
    var selectedSeasonNumber: Int = 1
    var selectedItem: MediaItemDto? = nil
    var resumeItems: [MediaItemDto] = []
    var items: [MediaItemDto] = []
    var searchQuery: String = ""
    var searchItems: [MediaItemDto] = []
    var searchShows: [SeriesDto] = []
    var isSearching: Bool = false
    var hasLoadedCatalog: Bool = false
    var isRefreshingCatalog: Bool = false
    var iptvChannels: [IptvChannelDto] = []
    var iptvCategories: [IptvCategoryDto] = []
    var iptvCountries: [IptvCategoryDto] = []
    var iptvTotalCount: Int = 0
    var iptvSelectedCategory: String = ""
    var iptvSelectedCountry: String = ""
    var iptvSearchQuery: String = ""
    var iptvHideOffline: Bool = false
    var iptvOnlineOnly: Bool = false
    var isLoadingIptv: Bool = false
    var hasLoadedIptv: Bool = false
    var iptvError: String? = nil
    var isCheckingIptvStatus: Bool = false
    var activePlayback: PlaybackRequest? = nil
    var isPipMode: Bool = false
    var errorMessage: String? = nil
    var statusMessage: String? = nil
    var isLoading: Bool = false

    private(set) var client: JellyRustClient?
    private var refreshGeneration: Int = 0
    private var iptvLoadGeneration: Int = 0
    private var searchGeneration: Int = 0
    private var lastCatalogRefreshAt: Date? = nil
    private var lastLoadedIptvTarget: IptvLoadTarget? = nil

    var selectedLibraryId: String? {
        if case let .library(id) = selectedSection { return id }
        return nil
    }

    var selectedLibrary: LibraryDto? {
        guard let id = selectedLibraryId else { return nil }
        return libraries.first(where: { $0.id == id })
    }

    var isShowingIptv: Bool {
        selectedSection == .iptv || selectedLibrary?.kind.lowercased() == "iptv"
    }

    var currentIptvTarget: IptvLoadTarget {
        if let lib = selectedIptvLibrary {
            return .library(lib.id)
        }
        return .all
    }

    /// Stable task identifier for SwiftUI `.task(id:)` on `iptvSection` so opening or switching any IPTV library always loads.
    var iptvSectionTaskId: String {
        switch currentIptvTarget {
        case .all:
            return "iptv:all"
        case let .library(id):
            return "iptv:lib:\(id)"
        }
    }

    var iptvLibraries: [LibraryDto] {
        libraries.filter { $0.kind.lowercased() == "iptv" }
    }

    var selectedIptvLibrary: LibraryDto? {
        if let lib = selectedLibrary, lib.kind.lowercased() == "iptv" {
            return lib
        }
        return nil
    }

    var totalIptvCount: Int {
        iptvLibraries.reduce(0) { $0 + $1.itemCount }
    }

    var activeIptvLibraryId: String? {
        if let lib = selectedIptvLibrary {
            return lib.id
        }
        return iptvLibraries.first?.id
    }

    var showLibraryIds: Set<String> {
        Set(libraries.filter { $0.kind.lowercased() == "shows" }.map(\.id))
    }

    var filteredItems: [MediaItemDto] {
        filterUnwatched ? items.filter { !$0.played } : items
    }

    /// Movies / standalone videos only (strictly excludes TV series episodes & items from TV Show libraries).
    var movieItems: [MediaItemDto] {
        let showLibs = showLibraryIds
        return filteredItems.filter { item in
            if item.isEpisode { return false }
            if showLibs.contains(item.libraryId) { return false }
            if let libId = selectedLibraryId, item.libraryId != libId { return false }
            return true
        }
    }

    /// Shows strictly scoped to the selected library (or all shows when not inside a specific library).
    var scopedShows: [SeriesDto] {
        if let libId = selectedLibraryId {
            return shows.filter { $0.libraryId == libId }
        }
        return shows
    }

    /// Pure movies sorted newest first (so newly uploaded/scanned movies always appear first on Home).
    var newestMovieItems: [MediaItemDto] {
        movieItems.sorted { a, b in
            if a.updatedAt != b.updatedAt { return a.updatedAt > b.updatedAt }
            return a.title.localizedCaseInsensitiveCompare(b.title) == .orderedAscending
        }
    }

    /// Pure movies sorted according to the user's selected library sort order.
    var sortedMovieItems: [MediaItemDto] {
        switch sortMode {
        case .recent:
            return newestMovieItems
        case .title:
            return movieItems.sorted {
                $0.title.localizedCaseInsensitiveCompare($1.title) == .orderedAscending
            }
        }
    }

    /// Synchronous URL builder for 0ms PosterCache memory lookups without actor hops.
    func posterURL(for relativePath: String?) -> URL? {
        guard let relativePath, !relativePath.isEmpty else { return nil }
        let base = serverURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        let sep = relativePath.contains("?") ? "&" : "?"
        return URL(string: "\(base)\(relativePath)\(sep)api_key=\(accessToken)")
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
            accessToken = savedToken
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
            self.accessToken = auth.accessToken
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
        accessToken = ""
        activePlayback = nil
        selectedItem = nil
        activeSeriesDetail = nil
        libraries = []
        shows = []
        items = []
        searchItems = []
        searchShows = []
        resumeItems = []
        hasLoadedCatalog = false
        isRefreshingCatalog = false
        lastCatalogRefreshAt = nil
        iptvChannels = []
        iptvCategories = []
        iptvCountries = []
        iptvTotalCount = 0
        hasLoadedIptv = false
        iptvError = nil
        lastLoadedIptvTarget = nil
    }

    /// Always refreshes the complete unfiltered catalog cache so switching between Home, Movie, and Serial is instant (0ms) with zero empty-state flash.
    func refreshAll() async {
        guard let client else { return }
        refreshGeneration += 1
        let gen = refreshGeneration
        isRefreshingCatalog = true
        defer {
            if gen == refreshGeneration {
                isRefreshingCatalog = false
            }
        }

        do {
            async let librariesTask = client.listLibraries()
            async let showsTask = client.listShows(libraryId: nil, search: nil)
            async let resumeTask = client.getResumeItems()
            async let itemsTask = client.listItems(libraryId: nil, search: nil)

            let freshLibraries = try await librariesTask
            let freshShows = try await showsTask
            let freshResume = try await resumeTask
            let freshItems = try await itemsTask

            guard gen == refreshGeneration else { return }

            libraries = freshLibraries
            shows = freshShows
            resumeItems = freshResume
            items = freshItems
            hasLoadedCatalog = true
            lastCatalogRefreshAt = Date()
            errorMessage = nil

            if isShowingIptv {
                await loadIptvChannels(target: currentIptvTarget, append: false)
            }
        } catch {
            if gen == refreshGeneration {
                errorMessage = error.localizedDescription
            }
        }
    }

    func selectIptvLibrary(_ libId: String?) {
        let target: IptvLoadTarget = libId.map { .library($0) } ?? .all
        let targetSection: SidebarSection = libId.map { .library($0) } ?? .iptv
        let switchedTarget = lastLoadedIptvTarget != target
        if switchedTarget {
            iptvSelectedCategory = ""
            iptvSelectedCountry = ""
            iptvChannels = []
            iptvTotalCount = 0
            iptvError = nil
            hasLoadedIptv = false
        }
        if selectedSection == targetSection {
            Task { await loadIptvChannels(target: target, append: false) }
        } else {
            selectedSection = targetSection
        }
    }

    /// Guaranteed entry point invoked by `.task(id: state.iptvSectionTaskId)` whenever the IPTV view appears or switches source.
    func ensureIptvLoadedForCurrentSection() async {
        guard isShowingIptv else { return }
        let target = currentIptvTarget
        let switchedTarget = lastLoadedIptvTarget != target
        if switchedTarget {
            iptvSelectedCategory = ""
            iptvSelectedCountry = ""
            iptvChannels = []
            iptvTotalCount = 0
            iptvError = nil
        }
        if !hasLoadedIptv || iptvChannels.isEmpty || switchedTarget {
            await loadIptvChannels(target: target, append: false)
        }
    }

    /// Handles sidebar tab/library switches without clearing cached Movie/Serial catalogs.
    func handleSectionChange() async {
        selectedItem = nil
        activeSeriesDetail = nil

        if isShowingIptv {
            await ensureIptvLoadedForCurrentSection()
            return
        }

        if selectedSection == .search {
            await performSearch()
            return
        }

        // For Home / All Libraries / Shows / Movie / Serial: cached data is already in memory (0ms render).
        // Refresh silently in background only on cold boot, when returning to Home (to sync Continue Watching), or if cache is stale (> 30s).
        let isStale = lastCatalogRefreshAt.map { Date().timeIntervalSince($0) > 30 } ?? true
        if !hasLoadedCatalog || selectedSection == .home || isStale {
            await refreshAll()
        }
    }

    func performSearch() async {
        guard let client else { return }
        let trimmed = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        searchGeneration += 1
        let gen = searchGeneration
        if trimmed.isEmpty {
            searchItems = []
            searchShows = []
            isSearching = false
            return
        }
        isSearching = true
        defer {
            if gen == searchGeneration {
                isSearching = false
            }
        }
        do {
            async let showsTask = client.listShows(libraryId: nil, search: trimmed)
            async let itemsTask = client.listItems(libraryId: nil, search: trimmed)
            let (foundShows, foundItems) = try await (showsTask, itemsTask)
            guard gen == searchGeneration else { return }
            searchShows = foundShows
            searchItems = foundItems
        } catch {
            if gen == searchGeneration {
                errorMessage = error.localizedDescription
            }
        }
    }

    func loadIptvChannels(target: IptvLoadTarget? = nil, append: Bool = false) async {
        guard let client else { return }
        let resolvedTarget = target ?? currentIptvTarget
        iptvLoadGeneration += 1
        let gen = iptvLoadGeneration
        isLoadingIptv = true
        if !append {
            iptvError = nil
            if lastLoadedIptvTarget != resolvedTarget {
                iptvChannels = []
                iptvTotalCount = 0
            }
        }
        defer {
            if gen == iptvLoadGeneration {
                isLoadingIptv = false
            }
        }
        let offset = append ? iptvChannels.count : 0
        do {
            let resp = try await client.listIptvChannels(
                libraryId: resolvedTarget.libraryId,
                category: iptvSelectedCategory.isEmpty ? nil : iptvSelectedCategory,
                country: iptvSelectedCountry.isEmpty ? nil : iptvSelectedCountry,
                search: iptvSearchQuery.isEmpty ? nil : iptvSearchQuery,
                hideOffline: iptvHideOffline,
                onlineOnly: iptvOnlineOnly,
                limit: 120,
                offset: offset
            )
            guard gen == iptvLoadGeneration else { return }
            if append {
                iptvChannels.append(contentsOf: resp.channels)
            } else {
                iptvChannels = resp.channels
                iptvCountries = resp.countries
            }
            iptvTotalCount = resp.totalCount
            iptvCategories = resp.categories
            hasLoadedIptv = true
            lastLoadedIptvTarget = resolvedTarget
            iptvError = nil
            errorMessage = nil
        } catch {
            guard gen == iptvLoadGeneration else { return }
            hasLoadedIptv = true
            iptvError = error.localizedDescription
            errorMessage = error.localizedDescription
        }
    }

    func checkIptvStatus() async {
        guard let client, !isCheckingIptvStatus else { return }
        isCheckingIptvStatus = true
        statusMessage = "Mengecek status online/offline channel IPTV (maks. 200 channel)..."
        defer { isCheckingIptvStatus = false }
        let targetLib = selectedIptvLibrary?.id
        do {
            let rep = try await client.checkIptvStatus(
                libraryId: targetLib,
                country: iptvSelectedCountry.isEmpty ? nil : iptvSelectedCountry,
                category: iptvSelectedCategory.isEmpty ? nil : iptvSelectedCategory,
                search: iptvSearchQuery.isEmpty ? nil : iptvSearchQuery,
                limit: 200
            )
            await loadIptvChannels(append: false)
            statusMessage = "Cek status selesai: \(rep.online) online, \(rep.offline) offline (dari \(rep.checked) channel)."
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func reportIptvChannelStatus(channelId: String, online: Bool) async {
        guard let client else { return }
        await client.reportIptvStatus(channelId: channelId, online: online)
        if isShowingIptv {
            await loadIptvChannels(append: false)
        }
    }

    func startIptvPlayback(_ channel: IptvChannelDto) {
        if let req = PlaybackRequest.liveChannel(channel) {
            activePlayback = req
        } else {
            errorMessage = "URL stream channel IPTV tidak valid."
        }
    }

    func scanActiveIptvLibrary() async {
        guard let client, let libId = activeIptvLibraryId else { return }
        statusMessage = "Mengunduh & memperbarui daftar channel IPTV..."
        do {
            try await client.scanLibrary(id: libId)
            await refreshAll()
            statusMessage = "Daftar channel IPTV diperbarui (\(iptvTotalCount) channel)."
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func refreshCatalogManually() async {
        await refreshAll()
        if errorMessage == nil {
            if isShowingIptv {
                statusMessage = "IPTV diperbarui · \(iptvTotalCount) channel tersedia."
            } else {
                statusMessage = "Katalog diperbarui · \(movieItems.count) film, \(scopedShows.count) serial."
            }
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
            activeSeriesDetail = detail
            selectedSeasonNumber = detail.seasons.first?.seasonNumber ?? 1
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func refreshItemArtwork(_ itemId: String) async {
        guard let client else { return }
        if let res = try? await client.refreshItemArtwork(itemId: itemId) {
            if let existing = items.first(where: { $0.id == itemId })?.posterUrl,
               let url = posterURL(for: existing) {
                PosterCache.shared.invalidate(url: url)
            }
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
            if let existing = shows.first(where: { $0.id == seriesId })?.posterUrl,
               let url = posterURL(for: existing) {
                PosterCache.shared.invalidate(url: url)
            }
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
