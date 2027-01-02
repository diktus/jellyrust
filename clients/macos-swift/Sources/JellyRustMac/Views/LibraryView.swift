import SwiftUI

struct LibraryView: View {
    @Environment(AppState.self) private var state
    @State private var iptvSearchDebounceTask: Task<Void, Never>? = nil

    private let posterGridColumns = [
        GridItem(.adaptive(minimum: 150, maximum: 180), spacing: 16),
    ]

    private let iptvGridColumns = [
        GridItem(.adaptive(minimum: 220, maximum: 290), spacing: 14),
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
                    HStack {
                        Label("Live TV (IPTV)", systemImage: "dot.radiowaves.left.and.right")
                        Spacer()
                        if state.totalIptvCount > 0 {
                            Text("\(state.totalIptvCount)")
                                .foregroundStyle(CinemaColors.textMuted)
                                .font(.caption)
                        }
                    }
                    .tag(SidebarSection.iptv)
                    Label("Cari", systemImage: "magnifyingglass")
                        .tag(SidebarSection.search)
                }

                Section("Perpustakaan Saya") {
                    ForEach(state.libraries) { lib in
                        HStack {
                            Label(
                                lib.name,
                                systemImage: lib.kind == "shows" ? "tv" : lib.kind == "movies" ? "film" : lib.kind == "iptv" ? "dot.radiowaves.left.and.right" : "folder"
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
                        Button(state.isShowingIptv ? "Update Channel" : "Scan Folder") {
                            Task { await state.scanSelectedLibrary() }
                        }
                    }
                }
            }
        }
        .onChange(of: state.selectedSection) {
            Task { await state.handleSectionChange() }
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
                case .iptv:
                    iptvSection
                case .search:
                    searchSection
                case .allLibraries, .library:
                    if state.isShowingIptv {
                        iptvSection
                    } else {
                        libraryGridSection
                    }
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
                if !state.hasLoadedCatalog {
                    HStack(spacing: 10) {
                        ProgressView()
                        Text("Memuat pustaka film...")
                            .foregroundStyle(CinemaColors.textSecondary)
                    }
                    .padding(.vertical, 20)
                } else {
                    ContentUnavailableView(
                        "Belum ada film",
                        systemImage: "film.stack",
                        description: Text("Tambahkan library film di server dan klik Scan Folder.")
                    )
                }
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

        // Live TV (IPTV) selalu paling bawah di bawah Serial TV
        if !state.iptvLibraries.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text("Live TV (IPTV)")
                        .font(.title3.bold())
                        .foregroundStyle(CinemaColors.textPrimary)
                    Spacer()
                    Button("Semua Live TV (\(state.totalIptvCount)) →") {
                        state.selectIptvLibrary(nil)
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(CinemaColors.accentCyanBright)
                    .font(.caption.bold())
                }

                VStack(spacing: 10) {
                    ForEach(state.iptvLibraries) { lib in
                        Button {
                            state.selectIptvLibrary(lib.id)
                        } label: {
                            HStack(spacing: 14) {
                                ZStack {
                                    Circle()
                                        .fill(Color.red.opacity(0.18))
                                        .frame(width: 42, height: 42)
                                    Image(systemName: "dot.radiowaves.left.and.right")
                                        .font(.system(size: 18, weight: .bold))
                                        .foregroundStyle(Color.red)
                                }
                                VStack(alignment: .leading, spacing: 3) {
                                    HStack(spacing: 6) {
                                        Text(lib.name)
                                            .font(.subheadline.bold())
                                            .foregroundStyle(CinemaColors.textPrimary)
                                        Text("· \(lib.itemCount) Channel")
                                            .font(.caption.bold())
                                            .foregroundStyle(CinemaColors.accentCyanBright)
                                    }
                                    Text("Sumber Live TV IPTV · filter negara, kategori, dan status online")
                                        .font(.caption)
                                        .foregroundStyle(CinemaColors.textSecondary)
                                }
                                Spacer()
                                Label("Buka", systemImage: "chevron.right")
                                    .font(.caption.bold())
                                    .foregroundStyle(CinemaColors.accentCyanBright)
                            }
                            .padding(.horizontal, 16)
                            .padding(.vertical, 12)
                            .background(CinemaColors.card, in: RoundedRectangle(cornerRadius: 14))
                            .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(CinemaColors.border, lineWidth: 1))
                        }
                        .buttonStyle(.plain)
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
                if !state.hasLoadedCatalog {
                    HStack(spacing: 10) {
                        ProgressView()
                        Text("Memuat daftar Serial TV...")
                            .foregroundStyle(CinemaColors.textSecondary)
                    }
                    .padding(.vertical, 28)
                } else {
                    ContentUnavailableView(
                        "Belum ada Serial TV",
                        systemImage: "tv",
                        description: Text("Tambahkan folder serial (format S01E01 atau Season 01) lalu Scan Folder.")
                    )
                }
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
                if !state.hasLoadedCatalog {
                    HStack(spacing: 10) {
                        ProgressView()
                        Text("Memuat daftar film...")
                            .foregroundStyle(CinemaColors.textSecondary)
                    }
                    .padding(.vertical, 28)
                } else {
                    ContentUnavailableView(
                        "Tidak ada film",
                        systemImage: "film.stack",
                        description: Text("Belum ada film yang sesuai filter ini. Klik tombol Refresh di kanan atas jika baru selesai scan.")
                    )
                }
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
                if !state.hasLoadedCatalog {
                    HStack(spacing: 10) {
                        ProgressView()
                        Text("Memuat pustaka...")
                            .foregroundStyle(CinemaColors.textSecondary)
                    }
                    .padding(.vertical, 28)
                } else {
                    ContentUnavailableView(
                        "Tidak ada media",
                        systemImage: "film.stack",
                        description: Text("Belum ada media yang sesuai filter ini.")
                    )
                }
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
            if !state.hasLoadedCatalog {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Memuat daftar Serial TV...")
                        .foregroundStyle(CinemaColors.textSecondary)
                }
                .padding(.vertical, 28)
            } else {
                ContentUnavailableView(
                    "Belum ada Serial TV",
                    systemImage: "tv",
                    description: Text("Tambahkan folder serial (format S01E01 atau Season 01) lalu Scan Folder.")
                )
            }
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

    // MARK: - Live TV (IPTV) Section
    @ViewBuilder
    private var iptvSection: some View {
        @Bindable var bindableState = state
        let activeIptvLib = state.selectedIptvLibrary
        let titleText = activeIptvLib?.name ?? "Semua Live TV (IPTV)"
        let sourceSubtitle: String = {
            if let lib = activeIptvLib {
                return "Sumber aktif: \(lib.name) · \(lib.itemCount) channel terindeks"
            }
            let count = state.iptvLibraries.count
            return count > 1
                ? "Sumber aktif: Gabungan \(count) sumber IPTV · total \(state.totalIptvCount) channel"
                : "Sumber aktif: Semua Live TV · \(state.totalIptvCount) channel"
        }()

        VStack(alignment: .leading, spacing: 16) {
            HStack(alignment: .center, spacing: 10) {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 8) {
                        Circle()
                            .fill(Color.green)
                            .frame(width: 10, height: 10)
                        Text("\(titleText) (\(state.iptvTotalCount))")
                            .font(.title.bold())
                            .foregroundStyle(CinemaColors.textPrimary)
                    }
                    Text(sourceSubtitle)
                        .font(.caption)
                        .foregroundStyle(CinemaColors.accentCyanBright)
                }
                Spacer()
                Toggle("Hanya Online", isOn: $bindableState.iptvOnlineOnly)
                    .toggleStyle(.button)
                    .tint(.green)
                    .onChange(of: state.iptvOnlineOnly) {
                        if state.iptvOnlineOnly { state.iptvHideOffline = false }
                        Task { await state.loadIptvChannels(append: false) }
                    }
                Toggle("Sembunyikan Offline", isOn: $bindableState.iptvHideOffline)
                    .toggleStyle(.button)
                    .tint(CinemaColors.accentCyan)
                    .onChange(of: state.iptvHideOffline) {
                        if state.iptvHideOffline { state.iptvOnlineOnly = false }
                        Task { await state.loadIptvChannels(append: false) }
                    }
                if state.user?.isAdmin == true {
                    Button {
                        Task { await state.checkIptvStatus() }
                    } label: {
                        Label(
                            state.isCheckingIptvStatus ? "Mengecek..." : "Cek Status",
                            systemImage: "checkmark.circle"
                        )
                        .font(.caption.bold())
                    }
                    .buttonStyle(.bordered)
                    .disabled(state.isCheckingIptvStatus)
                }
                if state.user?.isAdmin == true && state.activeIptvLibraryId != nil {
                    Button {
                        Task { await state.scanActiveIptvLibrary() }
                    } label: {
                        Label("Update Channel", systemImage: "arrow.triangle.2.circlepath")
                            .font(.caption.bold())
                    }
                    .buttonStyle(.bordered)
                }
            }

            // IPTV Source Switcher Chips (Semua IPTV + masing-masing library IPTV)
            if !state.iptvLibraries.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        iptvCategoryChip(
                            title: "Semua IPTV",
                            count: state.totalIptvCount,
                            isSelected: activeIptvLib == nil
                        ) {
                            state.selectIptvLibrary(nil)
                        }
                        ForEach(state.iptvLibraries) { lib in
                            iptvCategoryChip(
                                title: lib.name,
                                count: lib.itemCount,
                                isSelected: activeIptvLib?.id == lib.id
                            ) {
                                state.selectIptvLibrary(lib.id)
                            }
                        }
                    }
                    .padding(.vertical, 2)
                }
            }

            // Search + Country filter bar
            HStack(spacing: 12) {
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass")
                        .foregroundStyle(CinemaColors.textMuted)
                    TextField("Cari nama channel TV (mis. RCTI, CNN, HBO, Sports)...", text: $bindableState.iptvSearchQuery)
                        .textFieldStyle(.plain)
                        .foregroundStyle(CinemaColors.textPrimary)
                        .onSubmit {
                            Task { await state.loadIptvChannels(append: false) }
                        }
                    if !state.iptvSearchQuery.isEmpty {
                        Button {
                            state.iptvSearchQuery = ""
                            Task { await state.loadIptvChannels(append: false) }
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .foregroundStyle(CinemaColors.textMuted)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(CinemaColors.card, in: RoundedRectangle(cornerRadius: 10))
                .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(CinemaColors.border, lineWidth: 1))

                if !state.iptvCountries.isEmpty {
                    Menu {
                        Button {
                            state.iptvSelectedCountry = ""
                            Task { await state.loadIptvChannels(append: false) }
                        } label: {
                            Text(state.iptvSelectedCountry.isEmpty ? "✓ Semua Negara" : "Semua Negara")
                        }
                        Divider()
                        ForEach(state.iptvCountries.prefix(80)) { country in
                            Button {
                                state.iptvSelectedCountry = country.name
                                Task { await state.loadIptvChannels(append: false) }
                            } label: {
                                Text("\(country.name) (\(country.count))")
                            }
                        }
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: "globe")
                            Text(state.iptvSelectedCountry.isEmpty ? "Semua Negara" : "Negara: \(state.iptvSelectedCountry)")
                                .font(.caption.bold())
                            Image(systemName: "chevron.down")
                                .font(.caption2)
                        }
                        .foregroundStyle(CinemaColors.textPrimary)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .background(CinemaColors.card, in: RoundedRectangle(cornerRadius: 10))
                        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(CinemaColors.border, lineWidth: 1))
                    }
                    .menuStyle(.borderlessButton)
                    .fixedSize()
                }
            }
            .onChange(of: state.iptvSearchQuery) {
                iptvSearchDebounceTask?.cancel()
                iptvSearchDebounceTask = Task {
                    try? await Task.sleep(for: .milliseconds(300))
                    guard !Task.isCancelled else { return }
                    await state.loadIptvChannels(append: false)
                }
            }

            // Category Filter Chips
            if !state.iptvCategories.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        iptvCategoryChip(title: "Semua Kategori", count: nil, isSelected: state.iptvSelectedCategory.isEmpty) {
                            state.iptvSelectedCategory = ""
                            Task { await state.loadIptvChannels(append: false) }
                        }
                        ForEach(state.iptvCategories) { cat in
                            iptvCategoryChip(
                                title: cat.name,
                                count: cat.count,
                                isSelected: state.iptvSelectedCategory.caseInsensitiveCompare(cat.name) == .orderedSame
                            ) {
                                state.iptvSelectedCategory = cat.name
                                Task { await state.loadIptvChannels(append: false) }
                            }
                        }
                    }
                    .padding(.vertical, 2)
                }
            }

            // Channel Grid
            if (state.isLoadingIptv || !state.hasLoadedIptv) && state.iptvChannels.isEmpty {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Memuat daftar channel Live TV...")
                        .foregroundStyle(CinemaColors.textSecondary)
                }
                .padding(.vertical, 28)
            } else if let iptvErr = state.iptvError, state.iptvChannels.isEmpty {
                VStack(spacing: 12) {
                    ContentUnavailableView(
                        "Gagal memuat channel IPTV",
                        systemImage: "exclamationmark.triangle.fill",
                        description: Text(iptvErr)
                    )
                    Button("Coba Lagi") {
                        Task { await state.loadIptvChannels(append: false) }
                    }
                    .buttonStyle(.borderedProminent)
                }
            } else if state.iptvChannels.isEmpty {
                VStack(spacing: 12) {
                    ContentUnavailableView(
                        "Belum ada channel IPTV",
                        systemImage: "dot.radiowaves.left.and.right",
                        description: Text("Klik Muat Ulang, Update Channel, atau reset filter pencarian/negara.")
                    )
                    HStack(spacing: 10) {
                        Button("Muat Ulang") {
                            Task { await state.loadIptvChannels(target: state.currentIptvTarget, append: false) }
                        }
                        .buttonStyle(.borderedProminent)
                        if !state.iptvSearchQuery.isEmpty || !state.iptvSelectedCountry.isEmpty || !state.iptvSelectedCategory.isEmpty || state.iptvOnlineOnly || state.iptvHideOffline {
                            Button("Reset Filter") {
                                state.iptvSearchQuery = ""
                                state.iptvSelectedCountry = ""
                                state.iptvSelectedCategory = ""
                                state.iptvOnlineOnly = false
                                state.iptvHideOffline = false
                                Task { await state.loadIptvChannels(target: state.currentIptvTarget, append: false) }
                            }
                            .buttonStyle(.bordered)
                        }
                    }
                }
            } else {
                LazyVGrid(columns: iptvGridColumns, spacing: 14) {
                    ForEach(state.iptvChannels) { channel in
                        IptvChannelCardView(channel: channel) {
                            state.startIptvPlayback(channel)
                        }
                    }
                }

                if state.iptvChannels.count < state.iptvTotalCount {
                    HStack {
                        Spacer()
                        Button {
                            Task { await state.loadIptvChannels(append: true) }
                        } label: {
                            HStack(spacing: 8) {
                                if state.isLoadingIptv {
                                    ProgressView().controlSize(.small)
                                }
                                Text("Muat Lebih Banyak (\(state.iptvChannels.count) / \(state.iptvTotalCount))")
                                    .font(.subheadline.bold())
                            }
                            .foregroundStyle(CinemaColors.textPrimary)
                            .padding(.horizontal, 20)
                            .padding(.vertical, 10)
                            .background(CinemaColors.elevated, in: RoundedRectangle(cornerRadius: 10))
                            .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(CinemaColors.border, lineWidth: 1))
                        }
                        .buttonStyle(.plain)
                        .disabled(state.isLoadingIptv)
                        Spacer()
                    }
                    .padding(.top, 8)
                }
            }
        }
        .task(id: state.iptvSectionTaskId) {
            await state.ensureIptvLoadedForCurrentSection()
        }
    }

    private func iptvCategoryChip(
        title: String,
        count: Int?,
        isSelected: Bool,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Text(title)
                    .font(.caption.bold())
                if let count {
                    Text("\(count)")
                        .font(.caption2.bold())
                        .opacity(isSelected ? 0.9 : 0.7)
                }
            }
            .foregroundStyle(isSelected ? CinemaColors.playWhiteInk : CinemaColors.textPrimary)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(
                isSelected ? CinemaColors.accentCyanBright : CinemaColors.card,
                in: Capsule()
            )
            .overlay(
                Capsule().strokeBorder(
                    isSelected ? CinemaColors.accentCyanBright : CinemaColors.border,
                    lineWidth: 1
                )
            )
        }
        .buttonStyle(.plain)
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
        let trimmedQuery = state.searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
        let displayedShows = trimmedQuery.isEmpty ? state.shows : state.searchShows
        let displayedItems = trimmedQuery.isEmpty ? state.items : state.searchItems

        Text("Cari Film & Serial")
            .font(.title.bold())
            .foregroundStyle(CinemaColors.textPrimary)

        TextField("Ketik judul film, serial, atau episode...", text: $bindableState.searchQuery)
            .textFieldStyle(.roundedBorder)
            .task(id: state.searchQuery) {
                try? await Task.sleep(for: .milliseconds(250))
                guard !Task.isCancelled else { return }
                await state.performSearch()
            }

        if state.isSearching {
            HStack(spacing: 10) {
                ProgressView()
                Text("Mencari...")
                    .foregroundStyle(CinemaColors.textSecondary)
            }
            .padding(.vertical, 12)
        } else if !trimmedQuery.isEmpty && displayedShows.isEmpty && displayedItems.isEmpty {
            ContentUnavailableView(
                "Tidak ditemukan hasil",
                systemImage: "magnifyingglass",
                description: Text("Tidak ada film atau serial yang cocok dengan \"\(trimmedQuery)\".")
            )
        }

        if !displayedShows.isEmpty {
            Text("Serial TV (\(displayedShows.count))")
                .font(.headline)
                .foregroundStyle(CinemaColors.textPrimary)
            LazyVGrid(columns: posterGridColumns, spacing: 16) {
                ForEach(displayedShows) { show in
                    SeriesPosterCardView(show: show) {
                        Task { await state.openSeries(show.id) }
                    }
                }
            }
        }

        if !displayedItems.isEmpty {
            Text("Film & Episode (\(displayedItems.count))")
                .font(.headline)
                .foregroundStyle(CinemaColors.textPrimary)
            LazyVGrid(columns: posterGridColumns, spacing: 16) {
                ForEach(displayedItems) { item in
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

private struct IptvChannelCardView: View {
    let channel: IptvChannelDto
    let onPlay: () -> Void

    private var initials: String {
        let trimmed = channel.name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return "TV" }
        return String(trimmed.prefix(3)).uppercased()
    }

    var body: some View {
        Button(action: onPlay) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 10)
                        .fill(
                            LinearGradient(
                                colors: CinemaFormat.fallbackGradient(for: channel.name),
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            )
                        )
                    if let raw = channel.logoUrl, let url = URL(string: raw) {
                        AsyncImage(url: url) { phase in
                            switch phase {
                            case let .success(image):
                                image
                                    .resizable()
                                    .aspectRatio(contentMode: .fit)
                                    .padding(6)
                            default:
                                Text(initials)
                                    .font(.system(size: 13, weight: .heavy))
                                    .foregroundStyle(.white.opacity(0.9))
                            }
                        }
                    } else {
                        Text(initials)
                            .font(.system(size: 13, weight: .heavy))
                            .foregroundStyle(.white.opacity(0.9))
                    }
                }
                .frame(width: 58, height: 46)
                .clipShape(RoundedRectangle(cornerRadius: 10))
                .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(CinemaColors.border, lineWidth: 1))

                VStack(alignment: .leading, spacing: 4) {
                    Text(channel.name)
                        .font(.subheadline.bold())
                        .foregroundStyle(CinemaColors.textPrimary)
                        .lineLimit(1)

                    HStack(spacing: 6) {
                        HStack(spacing: 4) {
                            Circle()
                                .fill(channel.isOnline ? Color.green : channel.isOffline ? Color.gray : CinemaColors.accentCyanBright)
                                .frame(width: 6, height: 6)
                            Text(channel.isOnline ? "ONLINE" : channel.isOffline ? "OFFLINE" : "LIVE")
                                .font(.system(size: 9, weight: .heavy))
                                .foregroundStyle(channel.isOnline ? Color.green : channel.isOffline ? Color.gray : CinemaColors.accentCyanBright)
                        }
                        Text(channel.category)
                            .font(.caption2.bold())
                            .foregroundStyle(CinemaColors.accentCyanBright)
                            .lineLimit(1)
                        if let country = channel.country, !country.isEmpty {
                            Text("· \(country)")
                                .font(.caption2)
                                .foregroundStyle(CinemaColors.textMuted)
                                .lineLimit(1)
                        }
                    }

                    if let epg = channel.nowPlaying, !epg.isEmpty {
                        Text("📺 \(epg)")
                            .font(.caption2)
                            .foregroundStyle(CinemaColors.textSecondary)
                            .lineLimit(1)
                    }
                }
                Spacer(minLength: 4)
                Image(systemName: "play.circle.fill")
                    .font(.system(size: 22))
                    .foregroundStyle(CinemaColors.accentCyanBright.opacity(0.9))
            }
            .padding(10)
            .background(CinemaColors.card, in: RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(CinemaColors.border, lineWidth: 1))
            .opacity(channel.isOffline ? 0.52 : 1.0)
        }
        .buttonStyle(.plain)
    }
}

