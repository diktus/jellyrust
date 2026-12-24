import SwiftUI

struct LibraryView: View {
    @Environment(AppState.self) private var state

    private let columns = [
        GridItem(.adaptive(minimum: 220, maximum: 280), spacing: 16),
    ]

    var body: some View {
        @Bindable var bindableState = state

        NavigationSplitView {
            List(selection: $bindableState.selectedSection) {
                Section("Beranda") {
                    Text("Semua Media & Resume")
                        .tag(SidebarSection.home)
                    Text("TV Shows & Seasons")
                        .tag(SidebarSection.shows)
                }

                Section("Libraries") {
                    ForEach(state.libraries) { lib in
                        HStack {
                            Text(lib.name)
                            Spacer()
                            Text("\(lib.itemCount)")
                                .foregroundStyle(.secondary)
                                .font(.caption)
                        }
                        .tag(SidebarSection.library(lib.id))
                    }
                }
            }
            .navigationTitle("JellyRust")
            .onChange(of: state.selectedSection) {
                state.activeSeriesDetail = nil
                Task { await state.refreshAll() }
            }
            .toolbar {
                ToolbarItem {
                    Button("Keluar") { state.logout() }
                }
            }
        } detail: {
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    if state.selectedSection == .shows {
                        if let detail = state.activeSeriesDetail {
                            seriesDetailSection(detail)
                        } else {
                            showsGridSection
                        }
                    } else {
                        catalogSection
                    }
                }
                .padding(24)
            }
            .searchable(text: $bindableState.searchQuery, prompt: "Cari film, serial, atau musik...")
            .onChange(of: state.searchQuery) {
                Task { await state.refreshAll() }
            }
            .toolbar {
                if state.selectedLibraryId != nil {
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
    private var showsGridSection: some View {
        Text("TV Shows")
            .font(.title2.bold())
        if state.shows.isEmpty {
            ContentUnavailableView(
                "Belum ada TV Shows",
                systemImage: "tv",
                description: Text("Tambahkan folder serial (format S01E01 atau Season 01) lalu Scan Folder.")
            )
        } else {
            LazyVGrid(columns: columns, spacing: 16) {
                ForEach(state.shows) { show in
                    VStack(alignment: .leading, spacing: 8) {
                        PosterThumbnailView(relativePath: show.posterUrl, fallbackLabel: "TV SERIES")
                        Text(show.name)
                            .font(.headline)
                            .lineLimit(1)
                        Text("\(show.seasonCount) Season · \(show.episodeCount) Episode")
                            .font(.caption)
                            .foregroundStyle(Color(red: 0.90, green: 0.60, blue: 0.24))
                        Button("Buka Seasons") {
                            Task { await state.openSeries(show.id) }
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(Color(red: 0.90, green: 0.60, blue: 0.24))
                        .frame(maxWidth: .infinity)
                    }
                    .padding(12)
                    .background(Color(white: 0.11), in: RoundedRectangle(cornerRadius: 12))
                }
            }
        }
    }

    @ViewBuilder
    private func seriesDetailSection(_ detail: SeriesDetailDto) -> some View {
        @Bindable var bindableState = state
        HStack {
            Button("← Semua TV Shows") { state.activeSeriesDetail = nil }
                .buttonStyle(.bordered)
            Spacer()
        }
        Text(detail.series.name)
            .font(.title.bold())
        if let ov = detail.series.overview, !ov.isEmpty {
            Text(ov)
                .font(.subheadline)
                .foregroundStyle(.secondary)
        }
        Picker("Season", selection: $bindableState.selectedSeasonNumber) {
            ForEach(detail.seasons) { season in
                Text("\(season.name) (\(season.episodeCount))").tag(season.seasonNumber)
            }
        }
        .pickerStyle(.segmented)

        let episodes = detail.seasons.first(where: { $0.seasonNumber == state.selectedSeasonNumber })?.episodes ?? []
        LazyVGrid(columns: columns, spacing: 16) {
            ForEach(episodes) { ep in
                MediaCardView(
                    item: ep,
                    onPlay: { state.activeItem = ep },
                    onRefreshThumb: { Task { await state.refreshItemArtwork(ep.id) } }
                )
            }
        }
    }

    @ViewBuilder
    private var catalogSection: some View {
        if !state.resumeItems.isEmpty && state.selectedSection == .home && state.searchQuery.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                Text("Lanjutkan Menonton")
                    .font(.title3.bold())
                LazyVGrid(columns: columns, spacing: 16) {
                    ForEach(state.resumeItems) { item in
                        MediaCardView(
                            item: item,
                            onPlay: { state.activeItem = item },
                            onRefreshThumb: { Task { await state.refreshItemArtwork(item.id) } }
                        )
                    }
                }
            }
        }

        VStack(alignment: .leading, spacing: 12) {
            Text("Katalog Media")
                .font(.title3.bold())
            if state.items.isEmpty {
                ContentUnavailableView(
                    "Belum ada media",
                    systemImage: "film.stack",
                    description: Text("Tambahkan library di server dan klik Scan Folder.")
                )
            } else {
                LazyVGrid(columns: columns, spacing: 16) {
                    ForEach(state.items) { item in
                        MediaCardView(
                            item: item,
                            onPlay: { state.activeItem = item },
                            onRefreshThumb: { Task { await state.refreshItemArtwork(item.id) } }
                        )
                    }
                }
            }
        }
    }
}

private struct PosterThumbnailView: View {
    @Environment(AppState.self) private var state
    let relativePath: String?
    let fallbackLabel: String
    @State private var resolvedURL: URL? = nil

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 10)
                .fill(
                    LinearGradient(
                        colors: [Color(white: 0.16), Color(white: 0.09)],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    )
                )
                .aspectRatio(16 / 9, contentMode: .fit)

            if let url = resolvedURL {
                AsyncImage(url: url) { phase in
                    if let img = phase.image {
                        img.resizable().scaledToFill()
                    } else {
                        badgeView
                    }
                }
                .aspectRatio(16 / 9, contentMode: .fill)
                .clipShape(RoundedRectangle(cornerRadius: 10))
            } else {
                badgeView
            }
        }
        .task(id: relativePath) {
            guard let client = state.client else { return }
            resolvedURL = await client.posterURL(relativePath: relativePath)
        }
    }

    private var badgeView: some View {
        Text(fallbackLabel)
            .font(.caption.bold())
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(.black.opacity(0.6), in: Capsule())
            .foregroundStyle(Color(red: 0.90, green: 0.60, blue: 0.24))
    }
}

private struct MediaCardView: View {
    let item: MediaItemDto
    let onPlay: () -> Void
    let onRefreshThumb: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            let res = (item.width != nil && item.height != nil)
                ? "\(item.width!)x\(item.height!)"
                : item.container.uppercased()
            PosterThumbnailView(
                relativePath: item.posterUrl,
                fallbackLabel: "\(item.kind.uppercased()) · \(res)"
            )

            Text(item.title)
                .font(.headline)
                .lineLimit(1)

            if let dur = item.durationSecs, dur > 0, item.playbackPositionSecs > 0 {
                ProgressView(value: min(item.playbackPositionSecs / dur, 1.0))
                    .tint(Color(red: 0.90, green: 0.60, blue: 0.24))
            }

            HStack(spacing: 8) {
                Button(item.playbackPositionSecs > 5 ? "Lanjutkan" : "Putar", action: onPlay)
                    .buttonStyle(.borderedProminent)
                    .tint(Color(red: 0.90, green: 0.60, blue: 0.24))
                    .frame(maxWidth: .infinity)
                Button("Thumb", action: onRefreshThumb)
                    .buttonStyle(.bordered)
            }
        }
        .padding(12)
        .background(Color(white: 0.11), in: RoundedRectangle(cornerRadius: 12))
    }
}
