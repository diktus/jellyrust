import Foundation

struct PublicSystemInfo: Codable, Sendable {
    let id: String
    let serverName: String
    let version: String
    let productName: String
    let transcodingEnabled: Bool

    enum CodingKeys: String, CodingKey {
        case id, version
        case serverName = "server_name"
        case productName = "product_name"
        case transcodingEnabled = "transcoding_enabled"
    }
}

struct UserDto: Codable, Identifiable, Sendable {
    let id: String
    let username: String
    let isAdmin: Bool
    let createdAt: String

    enum CodingKeys: String, CodingKey {
        case id, username
        case isAdmin = "is_admin"
        case createdAt = "created_at"
    }
}

struct AuthenticateRequest: Codable, Sendable {
    let username: String
    let password: String
}

struct AuthResponse: Codable, Sendable {
    let user: UserDto
    let accessToken: String
    let tokenType: String
    let serverId: String

    enum CodingKeys: String, CodingKey {
        case user
        case accessToken = "access_token"
        case tokenType = "token_type"
        case serverId = "server_id"
    }
}

struct LibraryDto: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let path: String
    let kind: String
    let itemCount: Int
    let createdAt: String

    enum CodingKeys: String, CodingKey {
        case id, name, path, kind
        case itemCount = "item_count"
        case createdAt = "created_at"
    }
}

struct SubtitleTrackDto: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let itemId: String
    let language: String
    let title: String
    let format: String
    let isExternal: Bool
    let streamIndex: Int?

    enum CodingKeys: String, CodingKey {
        case id, language, title, format
        case itemId = "item_id"
        case isExternal = "is_external"
        case streamIndex = "stream_index"
    }
}

struct MediaItemDto: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let libraryId: String
    let title: String
    let kind: String
    let container: String
    let sizeBytes: Int64
    let durationSecs: Double?
    let width: Int?
    let height: Int?
    let videoCodec: String?
    let audioCodec: String?
    let bitrate: Int64?
    let subtitles: [SubtitleTrackDto]
    let playbackPositionSecs: Double
    let played: Bool
    let updatedAt: String
    let seriesId: String?
    let seriesName: String?
    let seasonNumber: Int?
    let episodeNumber: Int?
    let episodeTitle: String?
    let overview: String?
    let hasPoster: Bool
    let posterUrl: String?
    let preferredSubtitle: String?

    var episodeCode: String {
        guard let s = seasonNumber, let e = episodeNumber else { return "" }
        return String(format: "S%02dE%02d", s, e)
    }

    var displayTitle: String {
        if let sName = seriesName, !episodeCode.isEmpty {
            if let epTitle = episodeTitle, !epTitle.isEmpty {
                return "\(sName) \(episodeCode) — \(epTitle)"
            }
            return "\(sName) \(episodeCode)"
        }
        return title
    }

    var isEpisode: Bool {
        if let sid = seriesId, !sid.isEmpty { return true }
        if seasonNumber != nil || episodeNumber != nil { return true }
        return kind.lowercased() == "episode"
    }

    var hasResume: Bool {
        playbackPositionSecs > 10 && !played
    }

    var progressRatio: Double {
        if played { return 1.0 }
        guard let dur = durationSecs, dur > 0, playbackPositionSecs > 0 else { return 0 }
        return min(max(playbackPositionSecs / dur, 0.03), 1.0)
    }

    enum CodingKeys: String, CodingKey {
        case id, title, kind, container, width, height, bitrate, subtitles, played, overview
        case libraryId = "library_id"
        case sizeBytes = "size_bytes"
        case durationSecs = "duration_secs"
        case videoCodec = "video_codec"
        case audioCodec = "audio_codec"
        case playbackPositionSecs = "playback_position_secs"
        case updatedAt = "updated_at"
        case seriesId = "series_id"
        case seriesName = "series_name"
        case seasonNumber = "season_number"
        case episodeNumber = "episode_number"
        case episodeTitle = "episode_title"
        case hasPoster = "has_poster"
        case posterUrl = "poster_url"
        case preferredSubtitle = "preferred_subtitle"
    }
}

struct ItemsResponse: Codable, Sendable {
    let items: [MediaItemDto]
    let totalRecordCount: Int

    enum CodingKeys: String, CodingKey {
        case items
        case totalRecordCount = "total_record_count"
    }
}

struct SeriesDto: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let libraryId: String
    let name: String
    let overview: String?
    let hasPoster: Bool
    let posterUrl: String?
    let seasonCount: Int
    let episodeCount: Int
    let updatedAt: String

    enum CodingKeys: String, CodingKey {
        case id, name, overview
        case libraryId = "library_id"
        case hasPoster = "has_poster"
        case posterUrl = "poster_url"
        case seasonCount = "season_count"
        case episodeCount = "episode_count"
        case updatedAt = "updated_at"
    }
}

struct SeriesListResponse: Codable, Sendable {
    let series: [SeriesDto]
    let totalRecordCount: Int

    enum CodingKeys: String, CodingKey {
        case series
        case totalRecordCount = "total_record_count"
    }
}

struct SeasonDto: Codable, Identifiable, Hashable, Sendable {
    let seriesId: String
    let seriesName: String
    let seasonNumber: Int
    let name: String
    let episodeCount: Int
    let posterUrl: String?
    let episodes: [MediaItemDto]

    var id: String { "\(seriesId)-S\(seasonNumber)" }

    enum CodingKeys: String, CodingKey {
        case name, episodes
        case seriesId = "series_id"
        case seriesName = "series_name"
        case seasonNumber = "season_number"
        case episodeCount = "episode_count"
        case posterUrl = "poster_url"
    }
}

struct SeriesDetailDto: Codable, Sendable {
    let series: SeriesDto
    let seasons: [SeasonDto]
}

struct ArtworkRefreshResult: Codable, Sendable {
    let targetId: String
    let source: String
    let posterUrl: String?
    let overview: String?
    let cachedLocally: Bool

    enum CodingKeys: String, CodingKey {
        case source, overview
        case targetId = "target_id"
        case posterUrl = "poster_url"
        case cachedLocally = "cached_locally"
    }
}

struct PlaybackProgressRequest: Codable, Sendable {
    let itemId: String
    let positionSecs: Double
    let isPaused: Bool
    let played: Bool?

    enum CodingKeys: String, CodingKey {
        case played
        case itemId = "item_id"
        case positionSecs = "position_secs"
        case isPaused = "is_paused"
    }
}

struct UploadSubtitleRequest: Codable, Sendable {
    let filename: String
    let content: String
    let language: String?
    let title: String?
}

struct SubtitlePreferenceRequest: Codable, Sendable {
    let preferredSubtitle: String?

    enum CodingKeys: String, CodingKey {
        case preferredSubtitle = "preferred_subtitle"
    }
}

struct IptvCategoryDto: Codable, Identifiable, Hashable, Sendable {
    let name: String
    let count: Int

    var id: String { name }

    init(name: String, count: Int) {
        self.name = name
        self.count = count
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = (try? c.decodeIfPresent(String.self, forKey: .name)) ?? "Umum"
        count = (try? c.decodeIfPresent(Int.self, forKey: .count)) ?? 0
    }
}

struct IptvChannelDto: Codable, Identifiable, Hashable, Sendable {
    let id: String
    let libraryId: String
    let name: String
    let streamUrl: String
    let category: String
    let logoUrl: String?
    let tvgId: String?
    let country: String?
    let language: String?
    let httpReferrer: String?
    let httpUserAgent: String?
    let status: String?
    let lastCheckedAt: String?
    let nowPlaying: String?
    let updatedAt: String

    var isOnline: Bool { status?.lowercased() == "online" }
    var isOffline: Bool { status?.lowercased() == "offline" }

    var liveHeaders: [String: String] {
        var out: [String: String] = [:]
        if let ref = httpReferrer?.trimmingCharacters(in: .whitespacesAndNewlines), !ref.isEmpty {
            out["Referer"] = ref
            if let comps = URLComponents(string: ref), let scheme = comps.scheme, let host = comps.host {
                let portStr = comps.port.map { ":\($0)" } ?? ""
                out["Origin"] = "\(scheme)://\(host)\(portStr)"
            }
        }
        if let ua = httpUserAgent?.trimmingCharacters(in: .whitespacesAndNewlines), !ua.isEmpty {
            out["User-Agent"] = ua
        }
        return out
    }

    enum CodingKeys: String, CodingKey {
        case id, name, category, country, language, status
        case libraryId = "library_id"
        case streamUrl = "stream_url"
        case logoUrl = "logo_url"
        case tvgId = "tvg_id"
        case httpReferrer = "http_referrer"
        case httpUserAgent = "http_user_agent"
        case lastCheckedAt = "last_checked_at"
        case nowPlaying = "now_playing"
        case updatedAt = "updated_at"
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        libraryId = (try? c.decodeIfPresent(String.self, forKey: .libraryId)) ?? ""
        name = (try? c.decodeIfPresent(String.self, forKey: .name)) ?? "Channel TV"
        streamUrl = (try? c.decodeIfPresent(String.self, forKey: .streamUrl)) ?? ""
        category = (try? c.decodeIfPresent(String.self, forKey: .category)) ?? "Umum"
        logoUrl = try? c.decodeIfPresent(String.self, forKey: .logoUrl)
        tvgId = try? c.decodeIfPresent(String.self, forKey: .tvgId)
        country = try? c.decodeIfPresent(String.self, forKey: .country)
        language = try? c.decodeIfPresent(String.self, forKey: .language)
        httpReferrer = try? c.decodeIfPresent(String.self, forKey: .httpReferrer)
        httpUserAgent = try? c.decodeIfPresent(String.self, forKey: .httpUserAgent)
        status = try? c.decodeIfPresent(String.self, forKey: .status)
        lastCheckedAt = try? c.decodeIfPresent(String.self, forKey: .lastCheckedAt)
        nowPlaying = try? c.decodeIfPresent(String.self, forKey: .nowPlaying)
        updatedAt = (try? c.decodeIfPresent(String.self, forKey: .updatedAt)) ?? ""
    }
}

struct IptvChannelsResponse: Codable, Sendable {
    let channels: [IptvChannelDto]
    let totalCount: Int
    let categories: [IptvCategoryDto]
    let countries: [IptvCategoryDto]

    enum CodingKeys: String, CodingKey {
        case channels, categories, countries
        case totalCount = "total_count"
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        channels = (try? c.decodeIfPresent([IptvChannelDto].self, forKey: .channels)) ?? []
        totalCount = (try? c.decodeIfPresent(Int.self, forKey: .totalCount)) ?? channels.count
        categories = (try? c.decodeIfPresent([IptvCategoryDto].self, forKey: .categories)) ?? []
        countries = (try? c.decodeIfPresent([IptvCategoryDto].self, forKey: .countries)) ?? []
    }
}

struct IptvStatusReportRequest: Codable, Sendable {
    let status: String
}

struct IptvHealthCheckRequest: Codable, Sendable {
    let libraryId: String?
    let country: String?
    let category: String?
    let search: String?
    let limit: Int

    enum CodingKeys: String, CodingKey {
        case country, category, search, limit
        case libraryId = "library_id"
    }
}

struct IptvHealthCheckResponse: Codable, Sendable {
    let checked: Int
    let online: Int
    let offline: Int
}

struct PlaybackRequest: Identifiable, Sendable {
    let id = UUID()
    let item: MediaItemDto
    let resume: Bool
    let nextQueue: [MediaItemDto]
    let liveStreamURL: URL?
    let liveChannelId: String?
    let liveHeaders: [String: String]
    let isLiveStream: Bool

    init(
        item: MediaItemDto,
        resume: Bool,
        nextQueue: [MediaItemDto] = [],
        liveStreamURL: URL? = nil,
        liveChannelId: String? = nil,
        liveHeaders: [String: String] = [:],
        isLiveStream: Bool = false
    ) {
        self.item = item
        self.resume = resume
        self.nextQueue = nextQueue
        self.liveStreamURL = liveStreamURL
        self.liveChannelId = liveChannelId
        self.liveHeaders = liveHeaders
        self.isLiveStream = isLiveStream
    }

    static func liveChannel(_ ch: IptvChannelDto) -> PlaybackRequest? {
        guard let url = URL(string: ch.streamUrl) else { return nil }
        let subtitleTag = [ch.category, ch.country, ch.nowPlaying].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
        let pseudoItem = MediaItemDto(
            id: "iptv-\(ch.id)",
            libraryId: ch.libraryId,
            title: ch.name,
            kind: "video",
            container: "hls",
            sizeBytes: 0,
            durationSecs: nil,
            width: nil,
            height: nil,
            videoCodec: "LIVE TV",
            audioCodec: subtitleTag.isEmpty ? "IPTV" : subtitleTag,
            bitrate: nil,
            subtitles: [],
            playbackPositionSecs: 0,
            played: false,
            updatedAt: ch.updatedAt,
            seriesId: nil,
            seriesName: nil,
            seasonNumber: nil,
            episodeNumber: nil,
            episodeTitle: nil,
            overview: ch.nowPlaying,
            hasPoster: false,
            posterUrl: nil,
            preferredSubtitle: nil
        )
        return PlaybackRequest(
            item: pseudoItem,
            resume: false,
            nextQueue: [],
            liveStreamURL: url,
            liveChannelId: ch.id,
            liveHeaders: ch.liveHeaders,
            isLiveStream: true
        )
    }
}

enum StreamMode: String, CaseIterable, Identifiable {
    case direct = "Direct Play"
    case hls = "HLS Transcode"

    var id: String { rawValue }
}
