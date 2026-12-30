import Foundation

enum JellyRustAPIError: LocalizedError {
    case invalidURL
    case httpError(Int, String)

    var errorDescription: String? {
        switch self {
        case .invalidURL: return "URL server tidak valid."
        case let .httpError(code, body): return "HTTP \(code): \(body)"
        }
    }
}

/// Native async/await URLSession client for JellyRust Server on macOS.
actor JellyRustClient {
    private(set) var baseURL: String
    private(set) var token: String?
    private let session: URLSession

    init(baseURL: String, token: String? = nil) {
        self.baseURL = baseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        self.token = token
        let config = URLSessionConfiguration.default
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        config.urlCache = nil
        self.session = URLSession(configuration: config)
    }

    func setToken(_ token: String?) {
        self.token = token
    }

    private func makeRequest(path: String, method: String = "GET", body: Data? = nil) throws -> URLRequest {
        guard let url = URL(string: "\(baseURL)\(path)") else {
            throw JellyRustAPIError.invalidURL
        }
        var req = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        req.httpMethod = method
        req.setValue("no-cache", forHTTPHeaderField: "Cache-Control")
        if let body {
            req.httpBody = body
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        if let token {
            req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            req.setValue(token, forHTTPHeaderField: "X-Emby-Token")
        }
        return req
    }

    private func send<T: Decodable>(_ req: URLRequest) async throws -> T {
        let (data, response) = try await session.data(for: req)
        if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
            let text = String(data: data, encoding: .utf8) ?? ""
            throw JellyRustAPIError.httpError(http.statusCode, text)
        }
        return try JSONDecoder().decode(T.self, from: data)
    }

    func publicInfo() async throws -> PublicSystemInfo {
        let req = try makeRequest(path: "/System/Info/Public")
        return try await send(req)
    }

    func authenticate(username: String, password: String, register: Bool) async throws -> AuthResponse {
        let payload = try JSONEncoder().encode(AuthenticateRequest(username: username, password: password))
        let path = register ? "/Users/Register" : "/Users/AuthenticateByName"
        let req = try makeRequest(path: path, method: "POST", body: payload)
        let auth: AuthResponse = try await send(req)
        self.token = auth.accessToken
        return auth
    }

    func me() async throws -> UserDto {
        let req = try makeRequest(path: "/Users/Me")
        return try await send(req)
    }

    func listLibraries() async throws -> [LibraryDto] {
        let req = try makeRequest(path: "/Libraries")
        return try await send(req)
    }

    func scanLibrary(id: String) async throws {
        let req = try makeRequest(path: "/Libraries/\(id)/Scan", method: "POST")
        let (_, response) = try await session.data(for: req)
        if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
            throw JellyRustAPIError.httpError(http.statusCode, "Scan failed")
        }
    }

    func listItems(libraryId: String? = nil, search: String? = nil) async throws -> [MediaItemDto] {
        var comps = URLComponents(string: "\(baseURL)/Items")
        var query: [URLQueryItem] = []
        if let libraryId { query.append(.init(name: "library_id", value: libraryId)) }
        if let search, !search.trimmingCharacters(in: .whitespaces).isEmpty {
            query.append(.init(name: "search", value: search))
        }
        if !query.isEmpty { comps?.queryItems = query }
        guard let url = comps?.url else { throw JellyRustAPIError.invalidURL }
        var req = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        req.setValue("no-cache", forHTTPHeaderField: "Cache-Control")
        if let token {
            req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            req.setValue(token, forHTTPHeaderField: "X-Emby-Token")
        }
        let resp: ItemsResponse = try await send(req)
        return resp.items
    }

    func getItem(itemId: String) async throws -> MediaItemDto {
        let req = try makeRequest(path: "/Items/\(itemId)")
        return try await send(req)
    }

    func getResumeItems() async throws -> [MediaItemDto] {
        let req = try makeRequest(path: "/Items/Resume")
        let resp: ItemsResponse = try await send(req)
        return resp.items
    }

    func listShows(libraryId: String? = nil, search: String? = nil) async throws -> [SeriesDto] {
        var comps = URLComponents(string: "\(baseURL)/Shows")
        var query: [URLQueryItem] = []
        if let libraryId { query.append(.init(name: "library_id", value: libraryId)) }
        if let search, !search.trimmingCharacters(in: .whitespaces).isEmpty {
            query.append(.init(name: "search", value: search))
        }
        if !query.isEmpty { comps?.queryItems = query }
        guard let url = comps?.url else { throw JellyRustAPIError.invalidURL }
        var req = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        req.setValue("no-cache", forHTTPHeaderField: "Cache-Control")
        if let token {
            req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            req.setValue(token, forHTTPHeaderField: "X-Emby-Token")
        }
        let resp: SeriesListResponse = try await send(req)
        return resp.series
    }

    func getShowDetail(seriesId: String) async throws -> SeriesDetailDto {
        let req = try makeRequest(path: "/Shows/\(seriesId)")
        return try await send(req)
    }

    func listIptvChannels(
        libraryId: String? = nil,
        category: String? = nil,
        country: String? = nil,
        search: String? = nil,
        hideOffline: Bool = false,
        onlineOnly: Bool = false,
        limit: Int = 120,
        offset: Int = 0
    ) async throws -> IptvChannelsResponse {
        var comps = URLComponents(string: "\(baseURL)/Iptv/Channels")
        var query: [URLQueryItem] = [
            .init(name: "limit", value: String(limit)),
            .init(name: "offset", value: String(offset)),
        ]
        if let libraryId, !libraryId.isEmpty { query.append(.init(name: "library_id", value: libraryId)) }
        if let category, !category.isEmpty { query.append(.init(name: "category", value: category)) }
        if let country, !country.isEmpty { query.append(.init(name: "country", value: country)) }
        if let search, !search.trimmingCharacters(in: .whitespaces).isEmpty {
            query.append(.init(name: "search", value: search.trimmingCharacters(in: .whitespaces)))
        }
        if onlineOnly {
            query.append(.init(name: "online_only", value: "true"))
        } else if hideOffline {
            query.append(.init(name: "hide_offline", value: "true"))
        }
        comps?.queryItems = query
        guard let url = comps?.url else { throw JellyRustAPIError.invalidURL }
        var req = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        req.setValue("no-cache", forHTTPHeaderField: "Cache-Control")
        if let token {
            req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            req.setValue(token, forHTTPHeaderField: "X-Emby-Token")
        }
        return try await send(req)
    }

    func checkIptvStatus(
        libraryId: String? = nil,
        country: String? = nil,
        category: String? = nil,
        search: String? = nil,
        limit: Int = 200
    ) async throws -> IptvHealthCheckResponse {
        let payload = try JSONEncoder().encode(
            IptvHealthCheckRequest(
                libraryId: libraryId,
                country: country,
                category: category,
                search: search,
                limit: limit
            )
        )
        var req = try makeRequest(path: "/Iptv/CheckStatus", method: "POST", body: payload)
        req.timeoutInterval = 180
        return try await send(req)
    }

    func reportIptvStatus(channelId: String, online: Bool) async {
        let body = try? JSONEncoder().encode(
            IptvStatusReportRequest(status: online ? "online" : "offline")
        )
        guard let req = try? makeRequest(path: "/Iptv/Channels/\(channelId)/Status", method: "POST", body: body) else {
            return
        }
        _ = try? await session.data(for: req)
    }

    func refreshItemArtwork(itemId: String) async throws -> ArtworkRefreshResult {
        let req = try makeRequest(path: "/Items/\(itemId)/Images/Refresh", method: "POST")
        return try await send(req)
    }

    func refreshShowArtwork(seriesId: String) async throws -> ArtworkRefreshResult {
        let req = try makeRequest(path: "/Shows/\(seriesId)/Images/Refresh", method: "POST")
        return try await send(req)
    }

    func reportProgress(itemId: String, positionSecs: Double, isPaused: Bool, played: Bool? = nil) async {
        let body = try? JSONEncoder().encode(
            PlaybackProgressRequest(itemId: itemId, positionSecs: positionSecs, isPaused: isPaused, played: played)
        )
        guard let req = try? makeRequest(path: "/Sessions/Playing/Progress", method: "POST", body: body) else {
            return
        }
        _ = try? await session.data(for: req)
    }

    func reportStopped(itemId: String, positionSecs: Double, played: Bool? = nil) async {
        let body = try? JSONEncoder().encode(
            PlaybackProgressRequest(itemId: itemId, positionSecs: positionSecs, isPaused: true, played: played)
        )
        guard let req = try? makeRequest(path: "/Sessions/Playing/Stopped", method: "POST", body: body) else {
            return
        }
        _ = try? await session.data(for: req)
    }

    func streamURL(itemId: String, mode: StreamMode) -> URL? {
        let tok = token ?? ""
        switch mode {
        case .direct:
            return URL(string: "\(baseURL)/Videos/\(itemId)/stream?api_key=\(tok)")
        case .hls:
            return URL(string: "\(baseURL)/Videos/\(itemId)/master.m3u8?api_key=\(tok)")
        }
    }

    func subtitleURL(itemId: String, subtitleId: String) -> URL? {
        let tok = token ?? ""
        return URL(string: "\(baseURL)/Videos/\(itemId)/Subtitles/\(subtitleId)/Stream.vtt?api_key=\(tok)")
    }

    func uploadSubtitle(
        itemId: String,
        filename: String,
        content: String,
        language: String? = nil,
        title: String? = nil
    ) async throws -> SubtitleTrackDto {
        let payload = try JSONEncoder().encode(
            UploadSubtitleRequest(
                filename: filename,
                content: content,
                language: language,
                title: title
            )
        )
        let req = try makeRequest(path: "/Items/\(itemId)/Subtitles", method: "POST", body: payload)
        return try await send(req)
    }

    func setSubtitlePreference(itemId: String, preferredSubtitle: String?) async {
        let payload = try? JSONEncoder().encode(
            SubtitlePreferenceRequest(preferredSubtitle: preferredSubtitle)
        )
        guard let req = try? makeRequest(
            path: "/Items/\(itemId)/SubtitlePreference",
            method: "POST",
            body: payload
        ) else {
            return
        }
        _ = try? await session.data(for: req)
    }

    func posterURL(relativePath: String?) -> URL? {
        guard let relativePath, !relativePath.isEmpty else { return nil }
        let tok = token ?? ""
        let sep = relativePath.contains("?") ? "&" : "?"
        return URL(string: "\(baseURL)\(relativePath)\(sep)api_key=\(tok)")
    }

    func authHeaders() -> [String: String] {
        guard let token else { return [:] }
        return [
            "Authorization": "Bearer \(token)",
            "X-Emby-Token": token,
        ]
    }
}
