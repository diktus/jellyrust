import SwiftUI

struct LibraryView: View {
    @Environment(AppState.self) private var state

    private let posterGridColumns = [
        GridItem(.adaptive(minimum: 150, maximum: 180), spacing: 16),
    ]

    var body: some View {
        @Bindable var bindableState = state

        NavigationSplitView {
            List(selection: $bindableState.selectedSection) {
                Section("Jelajahi") {
                    Label("Beranda", systemImage: "house.fill")
                        .tag(SidebarSection.home)
                    Label("Pustaka", systemImage: "square.grid.2x2.fill")
                        .tag(SidebarSection.allLibraries)
                    Label("Serial TV", systemImage: "tv.fill")
                        .tag(SidebarSection.shows)
                    Label("Cari", systemImage: "magnifyingglass")
                        .tag(SidebarSection.search)
                }

                Section("Perpustakaan Saya") {
                    ForEach(state.libraries) { lib in
                        HStack {
                            Label(
                                lib.name,
                                systemImage: lib.kind == "shows" ? "tv" : lib.kind == "movies" ? "film" : "folder"
                            )
                            Spacer()
                            Text("\(lib.itemCount)")
                                .foregroundStyle(CinemaColors.textMuted)
                                .font(.caption)
                        }
                        .tag(SidebarSection.library(lib.id))
                    }
                }
            }
            .navigationTitle("JellyRust")
            .onChange(of: state.selectedSection) {
                state.selectedItem = nil
                state.activeSeriesDetail = nil
                Task { await state.refreshAll() }
            }
            .toolbar {
                ToolbarItem {
                    Button("Keluar") { state.logout() }
                }
            }
        } detail: {
            Group {
                if let detailItem = state.selectedItem {
                    ItemDetailView(
                        item: detailItem,
                        onBack: { state.selectedItem = nil },
                        onPlay: { resume in
                            state.startPlayback(detailItem, resume: resume)
                        }
                    )
                } else if let seriesDetail = state.activeSeriesDetail {
                    seriesDetailView(seriesDetail)
                } else {
                    mainStage
                }
            }
            .background(CinemaColors.canvas)
            .toolbar {
                ToolbarItem {
                    Button {
                        Task { await state.refreshCatalogManually() }
                    } label: {
                        Label("Refresh", systemImage: "arrow.clockwise")
                    }
                    .help("Sinkronkan katalog film terbaru & Lanjutkan Menonton dari server")
                }
                if state.selectedLibraryId != nil && state.user?.isAdmin == true {
                    ToolbarItem {
                        Button("Scan Folder") {
                            Task { await state.scanSelectedLibrary() }
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var mainStage: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 26) {
                if let err = state.errorMessage {
                    HStack {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .foregroundStyle(.yellow)
                        Text(err)
                            .font(.caption.bold())
                            .foregroundStyle(CinemaColors.textPrimary)
                        Spacer()
                        Button("✕") { state.errorMessage = nil }
                            .buttonStyle(.plain)
                            .foregroundStyle(CinemaColors.textSecondary)
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .background(Color.red.opacity(0.22), in: RoundedRectangle(cornerRadius: 10))
                }

                if let msg = state.statusMessage {
                    HStack {
                        Image(systemName: "info.circle.fill")
                            .foregroundStyle(CinemaColors.accentCyanBright)
                        Text(msg)
                            .font(.caption.bold())
                            .foregroundStyle(CinemaColors.textPrimary)
                        Spacer()
                        Button("✕") { state.statusMessage = nil }
                            .buttonStyle(.plain)
                            .foregroundStyle(CinemaColors.textSecondary)
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .background(CinemaColors.accentCyan.opacity(0.16), in: RoundedRectangle(cornerRadius: 10))
                }

                switch state.selectedSection {
                case .home:
                    homeCinemaSection
                case .shows:
                    showsGridSection
                case .search:
                    searchSection
                case .allLibraries, .library:
                    libraryGridSection
                }
            }
            .padding(24)
        }
    }

    // MARK: - Beranda (Netflix Hero + Continue Watching + 2:3 Shelves)
    @ViewBuilder
    private var homeCinemaSection: some View {
        if let hero = state.resumeItems.first ?? state.newestMovieItems.first ?? state.items.first {
            HeroSpotlightView(
                item: hero,
                onPlay: { state.startPlayback(hero, resume: hero.hasResume) },
                onDetail: { Task { await state.openItemDetail(hero) } }
            )
        }

        if !state.resumeItems.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                Text("Lanjutkan Menonton")
                    .font(.title3.bold())
                    .foregroundStyle(CinemaColors.textPrimary)
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(spacing: 14) {
                        ForEach(state.resumeItems) { item in
                            ContinueWatchingCardView(item: item) {
                                state.startPlayback(item, resume: true)
                            }
                        }
                    }
                }
            }
        }

        if !state.shows.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text("Serial TV")
                        .font(.title3.bold())
                        .foregroundStyle(CinemaColors.textPrimary)
                    Spacer()
                    Button("Lihat Semua →") { state.selectedSection = .shows }
                        .buttonStyle(.plain)
                        .foregroundStyle(CinemaColors.accentCyanBright)
                        .font(.caption.bold())
                }
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(spacing: 14) {
                        ForEach(state.shows.prefix(16)) { show in
                            SeriesPosterCardView(show: show) {
                                Task { await state.openSeries(show.id) }
                            }
                            .frame(width: 154)
                        }
                    }
                }
            }
        }

        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Film Terbaru")
                    .font(.title3.bold())
                    .foregroundStyle(CinemaColors.textPrimary)
                Spacer()
                Button("Lihat Semua →") {
                    if let movieLib = state.libraries.first(where: { $0.kind.lowercased() == "movies" }) {
                        state.selectedSection = .library(movieLib.id)
                    } else {
                        state.selectedSection = .allLibraries
                    }
                }
                .buttonStyle(.plain)
                .foregroundStyle(CinemaColors.accentCyanBright)
                .font(.caption.bold())
            }
            if state.newestMovieItems.isEmpty {
                ContentUnavailableView(
                    "Belum ada film",
                    systemImage: "film.stack",
                    description: Text("Tambahkan library film di server dan klik Scan Folder.")
                )
            } else {
                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(spacing: 14) {
                        ForEach(state.newestMovieItems.prefix(24)) { item in
                            PosterCardView(item: item) {
                                Task { await state.openItemDetail(item) }
                            }
                            .frame(width: 154)
                        }
                    }
                }
            }
        }
    }

    // MARK: - Pustaka Grid (Consistent Serial TV vs Movie Grouping)
    @ViewBuilder
    private var libraryGridSection: some View {
        @Bindable var bindableState = state
        let currentLib = state.selectedLibrary
        let isShowsLibrary = currentLib?.kind.lowercased() == "shows"
        let isMoviesLibrary = currentLib?.kind.lowercased() == "movies"
        let scopedShows = state.scopedShows
        let sortedMovies = state.sortedMovieItems

        HStack(spacing: 12) {
            if isMoviesLibrary {
                Text("\(currentLib?.name ?? "Film") (\(sortedMovies.count))")
                    .font(.title.bold())
                    .foregroundStyle(CinemaColors.textPrimary)
            } else if isShowsLibrary {
                Text("\(currentLib?.name ?? "Serial TV") (\(scopedShows.count))")
                    .font(.title.bold())
                    .foregroundStyle(CinemaColors.textPrimary)
            } else {
                Text(currentLib?.name ?? "Semua Pustaka")
                    .font(.title.bold())
                    .foregroundStyle(CinemaColors.textPrimary)
            }
            Spacer()
            if !isShowsLibrary {
                Picker("Urutkan", selection: $bindableState.sortMode) {
                    ForEach(LibrarySortMode.allCases) { mode in
                        Text(mode.rawValue).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
                .frame(width: 180)

                Toggle("Belum Ditonton", isOn: $bindableState.filterUnwatched)
                    .toggleStyle(.button)
                    .tint(CinemaColors.accentCyan)
            }
        }

        if isShowsLibrary {
            // Library Serial TV: selalu tampilkan per serial (bukan episode acak!)
            if scopedShows.isEmpty {
                ContentUnavailableView(
                    "Belum ada Serial TV",
                    systemImage: "tv",
                    description: Text("Tambahkan folder serial (format S01E01 atau Season 01) lalu Scan Folder.")
                )
            } else {
                LazyVGrid(columns: posterGridColumns, spacing: 18) {
                    ForEach(scopedShows) { show in
                        SeriesPosterCardView(show: show) {
                            Task { await state.openSeries(show.id) }
                        }
                    }
                }
            }
        } else if isMoviesLibrary {
            // Library Movie: hanya tampilkan film saja (tanpa serial / episode TV)
            if sortedMovies.isEmpty {
                ContentUnavailableView(
                    "Tidak ada film",
                    systemImage: "film.stack",
                    description: Text("Belum ada film yang sesuai filter ini. Klik tombol Refresh di kanan atas jika baru selesai scan.")
                )
            } else {
                LazyVGrid(columns: posterGridColumns, spacing: 18) {
                    ForEach(sortedMovies) { item in
                        PosterCardView(item: item) {
                            Task { await state.openItemDetail(item) }
                        }
                    }
                }
            }
        } else {
            // Semua Pustaka / Mixed: pisahkan secara konsisten Serial TV (per serial) & Film murni
            if !scopedShows.isEmpty {
                Text("Serial TV (\(scopedShows.count))")
                    .font(.title3.bold())
                    .foregroundStyle(CinemaColors.textPrimary)
                LazyVGrid(columns: posterGridColumns, spacing: 18) {
                    ForEach(scopedShows) { show in
                        SeriesPosterCardView(show: show) {
                            Task { await state.openSeries(show.id) }
                        }
                    }
                }
            }

            if !sortedMovies.isEmpty {
                Text("Film (\(sortedMovies.count))")
                    .font(.title3.bold())
                    .foregroundStyle(CinemaColors.textPrimary)
                    .padding(.top, scopedShows.isEmpty ? 0 : 8)
                LazyVGrid(columns: posterGridColumns, spacing: 18) {
                    ForEach(sortedMovies) { item in
                        PosterCardView(item: item) {
                            Task { await state.openItemDetail(item) }
                        }
                    }
                }
            }

            if scopedShows.isEmpty && sortedMovies.isEmpty {
                ContentUnavailableView(
                    "Tidak ada media",
                    systemImage: "film.stack",
                    description: Text("Belum ada media yang sesuai filter ini.")
                )
            }
        }
    }

    // MARK: - Serial TV Grid
    @ViewBuilder
    private var showsGridSection: some View {
        Text("Serial TV (\(state.shows.count))")
            .font(.title.bold())
            .foregroundStyle(CinemaColors.textPrimary)
        if state.shows.isEmpty {
            ContentUnavailableView(
                "Belum ada Serial TV",
                systemImage: "tv",
                description: Text("Tambahkan folder serial (format S01E01 atau Season 01) lalu Scan Folder.")
            )
        } else {
            LazyVGrid(columns: posterGridColumns, spacing: 18) {
                ForEach(state.shows) { show in
                    SeriesPosterCardView(show: show) {
                        Task { await state.openSeries(show.id) }
                    }
                }
            }
        }
    }

    // MARK: - Series Detail & Seasons
    @ViewBuilder
    private func seriesDetailView(_ detail: SeriesDetailDto) -> some View {
        @Bindable var bindableState = state
        let allEpisodes = detail.seasons.flatMap(\.episodes)
        let firstUnplayed = allEpisodes.first(where: { !$0.played }) ?? allEpisodes.first

        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack {
                    Button {
                        state.activeSeriesDetail = nil
                    } label: {
                        Label("Kembali", systemImage: "chevron.left")
                            .font(.subheadline.bold())
                    }
                    .buttonStyle(.bordered)
                    Spacer()
                    if state.user?.isAdmin == true {
                        Button("Refresh Poster") {
                            Task { await state.refreshShowArtwork(detail.series.id) }
                        }
                        .buttonStyle(.bordered)
                    }
                }

                HStack(alignment: .top, spacing: 22) {
                    PosterImageView(
                        relativePath: detail.series.posterUrl,
                        title: detail.series.name,
                        badgeLabel: "SERIAL TV",
                        aspectRatio: 2 / 3
                    )
                    .frame(width: 150)

                    VStack(alignment: .leading, spacing: 10) {
                        Text(detail.series.name)
                            .font(.system(size: 28, weight: .heavy))
                            .foregroundStyle(CinemaColors.textPrimary)
                        HStack(spacing: 6) {
                            TechBadgeView(text: "\(detail.series.seasonCount) Season", accent: true)
                            TechBadgeView(text: "\(detail.series.episodeCount) Episode")
                        }
                        if let ov = detail.series.overview, !ov.isEmpty {
                            Text(ov)
                                .font(.body)
                                .foregroundStyle(CinemaColors.textSecondary)
                        }
                        if let first = firstUnplayed {
                            Button {
                                let idx = allEpisodes.firstIndex(where: { $0.id == first.id }) ?? 0
                                let queue = Array(allEpisodes.dropFirst(idx + 1))
                                state.startPlayback(first, resume: first.hasResume, queue: queue)
                            } label: {
                                Label("Putar \(first.episodeCode.isEmpty ? "Episode 1" : first.episodeCode)", systemImage: "play.fill")
                                    .fontWeight(.bold)
                                    .foregroundStyle(CinemaColors.playWhiteInk)
                                    .padding(.horizontal, 20)
                                    .padding(.vertical, 10)
                                    .background(Color.white, in: RoundedRectangle(cornerRadius: 10))
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }

                Picker("Season", selection: $bindableState.selectedSeasonNumber) {
                    ForEach(detail.seasons) { season in
                        Text("\(season.name) (\(season.episodeCount))").tag(season.seasonNumber)
                    }
                }
                .pickerStyle(.segmented)

                let episodes = detail.seasons.first(where: { $0.seasonNumber == state.selectedSeasonNumber })?.episodes ?? []
                VStack(spacing: 12) {
                    ForEach(episodes) { ep in
                        EpisodeRowView(
                            episode: ep,
                            fallbackPoster: detail.series.posterUrl,
                            onPlay: {
                                let idx = allEpisodes.firstIndex(where: { $0.id == ep.id }) ?? 0
                                let queue = Array(allEpisodes.dropFirst(idx + 1))
                                state.startPlayback(ep, resume: ep.hasResume, queue: queue)
                            },
                            onDetail: { Task { await state.openItemDetail(ep) } }
                        )
                    }
                }
            }
            .padding(24)
        }
    }

    // MARK: - Search View
    @ViewBuilder
    private var searchSection: some View {
        @Bindable var bindableState = state
        Text("Cari Film & Serial")
            .font(.title.bold())
            .foregroundStyle(CinemaColors.textPrimary)

        TextField("Ketik judul film, serial, atau episode...", text: $bindableState.searchQuery)
            .textFieldStyle(.roundedBorder)
            .onChange(of: state.searchQuery) {
                Task { await state.refreshAll() }
            }

        if !state.shows.isEmpty {
            Text("Serial TV (\(state.shows.count))")
                .font(.headline)
                .foregroundStyle(CinemaColors.textPrimary)
            LazyVGrid(columns: posterGridColumns, spacing: 16) {
                ForEach(state.shows) { show in
                    SeriesPosterCardView(show: show) {
                        Task { await state.openSeries(show.id) }
                    }
                }
            }
        }

        if !state.items.isEmpty {
            Text("Film & Episode (\(state.items.count))")
                .font(.headline)
                .foregroundStyle(CinemaColors.textPrimary)
            LazyVGrid(columns: posterGridColumns, spacing: 16) {
                ForEach(state.items) { item in
                    PosterCardView(item: item) {
                        Task { await state.openItemDetail(item) }
                    }
                }
            }
        }
    }
}

// MARK: - Cinema Subcomponents (2:3 Poster, 16:9 Continue Watching, Hero Spotlight, Episode Row)

private struct PosterImageView: View {
    @Environment(AppState.self) private var state
    let relativePath: String?
    let title: String
    let badgeLabel: String
    let aspectRatio: CGFloat

    var body: some View {
        let resolvedURL = state.posterURL(for: relativePath)
        ZStack {
            LinearGradient(
                colors: CinemaFormat.fallbackGradient(for: title),
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )
            CachedPosterView(url: resolvedURL, maxPixelSize: 480) {
                fallbackContent
            }
        }
        .aspectRatio(aspectRatio, contentMode: .fit)
        .clipShape(RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(CinemaColors.border, lineWidth: 1))
    }

    private var fallbackContent: some View {
        VStack(spacing: 6) {
            Text(badgeLabel)
                .font(.system(size: 10, weight: .heavy))
                .foregroundStyle(CinemaColors.accentCyanBright)
            Text(title)
                .font(.system(size: 13, weight: .bold))
                .foregroundStyle(CinemaColors.textPrimary)
                .multilineTextAlignment(.center)
                .lineLimit(3)
                .padding(.horizontal, 10)
        }
    }
}

private struct HeroSpotlightView: View {
    @Environment(AppState.self) private var state
    let item: MediaItemDto
    let onPlay: () -> Void
    let onDetail: () -> Void

    var body: some View {
        let backdropURL = state.posterURL(for: item.posterUrl)
        ZStack(alignment: .bottomLeading) {
            ZStack {
                LinearGradient(colors: CinemaFormat.fallbackGradient(for: item.displayTitle), startPoint: .topLeading, endPoint: .bottomTrailing)
                CachedPosterView(url: backdropURL, maxPixelSize: 1400) {
                    Color.clear
                }
            }
            .frame(height: 310)
            .clipped()

            LinearGradient(
                colors: [CinemaColors.canvas.opacity(0.96), CinemaColors.canvas.opacity(0.72), CinemaColors.canvas.opacity(0.22)],
                startPoint: .leading,
                endPoint: .trailing
            )
            .frame(height: 310)

            VStack(alignment: .leading, spacing: 10) {
                Text(item.hasResume ? "LANJUTKAN MENONTON" : "SOROTAN PERPUSTAKAAN")
                    .font(.system(size: 11, weight: .heavy))
                    .foregroundStyle(CinemaColors.accentCyanBright)

                Text(item.displayTitle)
                    .font(.system(size: 30, weight: .heavy))
                    .foregroundStyle(CinemaColors.textPrimary)
                    .lineLimit(2)

                HStack(spacing: 6) {
                    let res = CinemaFormat.resolutionTag(width: item.width, height: item.height)
                    if !res.isEmpty { TechBadgeView(text: res, accent: true) }
                    if let vc = CinemaFormat.prettyCodec(item.videoCodec) { TechBadgeView(text: vc) }
                    if let ac = CinemaFormat.prettyCodec(item.audioCodec) { TechBadgeView(text: ac) }
                    TechBadgeView(text: item.container.uppercased())
                }

                if let ov = item.overview, !ov.isEmpty {
                    Text(ov)
                        .font(.subheadline)
                        .foregroundStyle(CinemaColors.textSecondary)
                        .lineLimit(2)
                        .frame(maxWidth: 560, alignment: .leading)
                }

                HStack(spacing: 10) {
                    Button(action: onPlay) {
                        Label(
                            item.hasResume ? "Lanjutkan (\(CinemaFormat.clock(item.playbackPositionSecs)))" : "Putar Sekarang",
                            systemImage: "play.fill"
                        )
                        .fontWeight(.bold)
                        .foregroundStyle(CinemaColors.playWhiteInk)
                        .padding(.horizontal, 20)
                        .padding(.vertical, 10)
                        .background(Color.white, in: RoundedRectangle(cornerRadius: 9))
                    }
                    .buttonStyle(.plain)

                    Button(action: onDetail) {
                        Text("Info Detail")
                            .fontWeight(.semibold)
                            .foregroundStyle(CinemaColors.textPrimary)
                            .padding(.horizontal, 16)
                            .padding(.vertical, 10)
                            .background(CinemaColors.elevated.opacity(0.9), in: RoundedRectangle(cornerRadius: 9))
                            .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(CinemaColors.border, lineWidth: 1))
                    }
                    .buttonStyle(.plain)
                }
                .padding(.top, 4)
            }
            .padding(26)
        }
        .clipShape(RoundedRectangle(cornerRadius: 18))
        .overlay(RoundedRectangle(cornerRadius: 18).strokeBorder(CinemaColors.border, lineWidth: 1))
    }
}

private struct ContinueWatchingCardView: View {
    let item: MediaItemDto
    let onPlay: () -> Void

    var body: some View {
        Button(action: onPlay) {
            VStack(alignment: .leading, spacing: 6) {
                ZStack(alignment: .bottom) {
                    PosterImageView(
                        relativePath: item.posterUrl,
                        title: item.displayTitle,
                        badgeLabel: item.episodeCode.isEmpty ? "LANJUTKAN" : item.episodeCode,
                        aspectRatio: 16 / 9
                    )
                    .overlay(
                        Image(systemName: "play.circle.fill")
                            .font(.system(size: 36))
                            .foregroundStyle(.white.opacity(0.92))
                            .shadow(radius: 8)
                    )
                    ProgressView(value: item.progressRatio)
                        .tint(CinemaColors.accentCyan)
                        .padding(.horizontal, 4)
                        .padding(.bottom, 2)
                }
                .frame(width: 240)

                Text(item.displayTitle)
                    .font(.subheadline.bold())
                    .foregroundStyle(CinemaColors.textPrimary)
                    .lineLimit(1)
                Text("Posisi \(CinemaFormat.clock(item.playbackPositionSecs))")
                    .font(.caption)
                    .foregroundStyle(CinemaColors.accentCyanBright)
            }
            .frame(width: 240, alignment: .leading)
        }
        .buttonStyle(.plain)
    }
}

private struct PosterCardView: View {
    let item: MediaItemDto
    let onOpen: () -> Void

    var body: some View {
        Button(action: onOpen) {
            VStack(alignment: .leading, spacing: 7) {
                ZStack(alignment: .topTrailing) {
                    PosterImageView(
                        relativePath: item.posterUrl,
                        title: item.title,
                        badgeLabel: item.isEpisode ? "EPISODE" : "MOVIE",
                        aspectRatio: 2 / 3
                    )

                    let res = CinemaFormat.resolutionTag(width: item.width, height: item.height)
                    if item.played {
                        TechBadgeView(text: "✓ Selesai", watched: true)
                            .padding(7)
                    } else if !res.isEmpty {
                        TechBadgeView(text: res)
                            .padding(7)
                    }
                }
                .overlay(alignment: .bottom) {
                    if item.progressRatio > 0 && !item.played {
                        ProgressView(value: item.progressRatio)
                            .tint(CinemaColors.accentCyan)
                            .padding(.horizontal, 4)
                            .padding(.bottom, 2)
                    }
                }

                Text(item.episodeTitle ?? item.title)
                    .font(.subheadline.bold())
                    .foregroundStyle(CinemaColors.textPrimary)
                    .lineLimit(1)

                let sub = [
                    CinemaFormat.resolutionTag(width: item.width, height: item.height),
                    item.videoCodec?.uppercased() ?? "",
                    item.container.uppercased(),
                ].filter { !$0.isEmpty }.joined(separator: " · ")

                Text(sub.isEmpty ? "Direct Play" : sub)
                    .font(.caption)
                    .foregroundStyle(CinemaColors.textMuted)
                    .lineLimit(1)
            }
        }
        .buttonStyle(.plain)
    }
}

private struct SeriesPosterCardView: View {
    let show: SeriesDto
    let onOpen: () -> Void

    var body: some View {
        Button(action: onOpen) {
            VStack(alignment: .leading, spacing: 7) {
                ZStack(alignment: .topTrailing) {
                    PosterImageView(
                        relativePath: show.posterUrl,
                        title: show.name,
                        badgeLabel: "SERIAL TV",
                        aspectRatio: 2 / 3
                    )
                    TechBadgeView(text: "\(show.seasonCount)S · \(show.episodeCount) Ep")
                        .padding(7)
                }
                Text(show.name)
                    .font(.subheadline.bold())
                    .foregroundStyle(CinemaColors.textPrimary)
                    .lineLimit(1)
                Text("\(show.seasonCount) Season · \(show.episodeCount) Episode")
                    .font(.caption)
                    .foregroundStyle(CinemaColors.textMuted)
                    .lineLimit(1)
            }
        }
        .buttonStyle(.plain)
    }
}

private struct EpisodeRowView: View {
    let episode: MediaItemDto
    let fallbackPoster: String?
    let onPlay: () -> Void
    let onDetail: () -> Void

    var body: some View {
        HStack(spacing: 14) {
            PosterImageView(
                relativePath: episode.posterUrl ?? fallbackPoster,
                title: episode.episodeTitle ?? episode.title,
                badgeLabel: episode.episodeCode.isEmpty ? "EP" : episode.episodeCode,
                aspectRatio: 16 / 9
            )
            .frame(width: 150)

            VStack(alignment: .leading, spacing: 5) {
                Text("\(episode.episodeCode)\(episode.played ? " · ✓ Ditonton" : "")")
                    .font(.caption.bold())
                    .foregroundStyle(CinemaColors.accentCyanBright)
                Text(episode.episodeTitle ?? episode.title)
                    .font(.headline)
                    .foregroundStyle(CinemaColors.textPrimary)
                    .lineLimit(1)
                HStack(spacing: 6) {
                    let res = CinemaFormat.resolutionTag(width: episode.width, height: episode.height)
                    if !res.isEmpty { TechBadgeView(text: res, accent: true) }
                    if let vc = CinemaFormat.prettyCodec(episode.videoCodec) { TechBadgeView(text: vc) }
                    if let ac = CinemaFormat.prettyCodec(episode.audioCodec) { TechBadgeView(text: ac) }
                    TechBadgeView(text: episode.container.uppercased())
                }
            }
            Spacer()
            Button("Detail", action: onDetail)
                .buttonStyle(.bordered)
            Button(action: onPlay) {
                Label("Putar", systemImage: "play.fill")
                    .fontWeight(.bold)
                    .foregroundStyle(CinemaColors.playWhiteInk)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .background(Color.white, in: RoundedRectangle(cornerRadius: 8))
            }
            .buttonStyle(.plain)
        }
        .padding(12)
        .background(CinemaColors.card, in: RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(CinemaColors.border, lineWidth: 1))
    }
}
