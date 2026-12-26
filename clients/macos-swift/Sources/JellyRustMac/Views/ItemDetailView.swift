import SwiftUI

struct ItemDetailView: View {
    @Environment(AppState.self) private var state
    let item: MediaItemDto
    let onBack: () -> Void
    let onPlay: (Bool) -> Void

    @State private var posterURL: URL? = nil

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                // Full-bleed Netflix/Emby Backdrop Header
                ZStack(alignment: .bottomLeading) {
                    ZStack {
                        LinearGradient(
                            colors: CinemaFormat.fallbackGradient(for: item.displayTitle),
                            startPoint: .topLeading,
                            endPoint: .bottomTrailing
                        )
                        if let url = posterURL {
                            AsyncImage(url: url) { phase in
                                if let img = phase.image {
                                    img.resizable().scaledToFill()
                                }
                            }
                        }
                    }
                    .frame(height: 330)
                    .clipped()

                    LinearGradient(
                        stops: [
                            .init(color: .black.opacity(0.45), location: 0.0),
                            .init(color: CinemaColors.canvas.opacity(0.70), location: 0.55),
                            .init(color: CinemaColors.canvas, location: 1.0),
                        ],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                    .frame(height: 330)

                    // Top floating back + refresh bar
                    VStack {
                        HStack {
                            Button(action: onBack) {
                                Label("Kembali", systemImage: "chevron.left")
                                    .font(.system(size: 13, weight: .semibold))
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 6)
                                    .background(.black.opacity(0.55), in: Capsule())
                            }
                            .buttonStyle(.plain)

                            Spacer()

                            if state.user?.isAdmin == true {
                                Button {
                                    Task { await state.refreshItemArtwork(item.id) }
                                } label: {
                                    Label("Refresh Poster", systemImage: "arrow.clockwise")
                                        .font(.system(size: 12, weight: .semibold))
                                        .padding(.horizontal, 12)
                                        .padding(.vertical, 6)
                                        .background(.black.opacity(0.55), in: Capsule())
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(18)
                        Spacer()
                    }
                    .frame(height: 330)

                    // Poster + Title + Codec Badges
                    HStack(alignment: .bottom, spacing: 20) {
                        ZStack {
                            RoundedRectangle(cornerRadius: 12)
                                .fill(LinearGradient(colors: CinemaFormat.fallbackGradient(for: item.title), startPoint: .top, endPoint: .bottom))
                            if let url = posterURL {
                                AsyncImage(url: url) { phase in
                                    if let img = phase.image {
                                        img.resizable().scaledToFill()
                                    }
                                }
                                .clipShape(RoundedRectangle(cornerRadius: 12))
                            }
                        }
                        .frame(width: 136, height: 200)
                        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(CinemaColors.border, lineWidth: 1))
                        .shadow(color: .black.opacity(0.6), radius: 14, y: 6)

                        VStack(alignment: .leading, spacing: 10) {
                            if !item.episodeCode.isEmpty {
                                Text("\(item.seriesName ?? "SERIAL TV") · \(item.episodeCode)".uppercased())
                                    .font(.system(size: 11, weight: .heavy))
                                    .foregroundStyle(CinemaColors.accentCyanBright)
                            }

                            Text(item.episodeTitle ?? item.title)
                                .font(.system(size: 28, weight: .heavy))
                                .foregroundStyle(CinemaColors.textPrimary)

                            HStack(spacing: 6) {
                                let res = CinemaFormat.resolutionTag(width: item.width, height: item.height)
                                if !res.isEmpty { TechBadgeView(text: res, accent: true) }
                                if let vc = CinemaFormat.prettyCodec(item.videoCodec) { TechBadgeView(text: vc, accent: true) }
                                if let ac = CinemaFormat.prettyCodec(item.audioCodec) { TechBadgeView(text: ac) }
                                TechBadgeView(text: item.container.uppercased())
                                let dur = CinemaFormat.duration(item.durationSecs)
                                if !dur.isEmpty { TechBadgeView(text: dur) }
                                if item.played { TechBadgeView(text: "✓ Ditonton", watched: true) }
                            }
                        }
                    }
                    .padding(.horizontal, 24)
                    .padding(.bottom, 12)
                }

                // Actions & Overview
                VStack(alignment: .leading, spacing: 16) {
                    HStack(spacing: 12) {
                        // Netflix crisp white primary Play CTA
                        Button {
                            onPlay(item.hasResume)
                        } label: {
                            HStack(spacing: 8) {
                                Image(systemName: "play.fill")
                                Text(item.hasResume ? "Lanjutkan (\(CinemaFormat.clock(item.playbackPositionSecs)))" : "Putar Sekarang")
                                    .fontWeight(.bold)
                            }
                            .foregroundStyle(CinemaColors.playWhiteInk)
                            .padding(.horizontal, 24)
                            .padding(.vertical, 12)
                            .background(Color.white, in: RoundedRectangle(cornerRadius: 10))
                        }
                        .buttonStyle(.plain)

                        if item.hasResume {
                            Button {
                                onPlay(false)
                            } label: {
                                Label("Putar dari Awal", systemImage: "arrow.counterclockwise")
                                    .fontWeight(.semibold)
                                    .foregroundStyle(CinemaColors.textPrimary)
                                    .padding(.horizontal, 16)
                                    .padding(.vertical, 12)
                                    .background(CinemaColors.elevated, in: RoundedRectangle(cornerRadius: 10))
                                    .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(CinemaColors.border, lineWidth: 1))
                            }
                            .buttonStyle(.plain)
                        }

                        Button {
                            Task { await state.toggleWatched(item) }
                        } label: {
                            Label(
                                item.played ? "Sudah Ditonton" : "Tandai Selesai",
                                systemImage: item.played ? "checkmark.circle.fill" : "checkmark.circle"
                            )
                            .fontWeight(.semibold)
                            .foregroundStyle(item.played ? CinemaColors.watchedGreen : CinemaColors.textPrimary)
                            .padding(.horizontal, 16)
                            .padding(.vertical, 12)
                            .background(CinemaColors.surface, in: RoundedRectangle(cornerRadius: 10))
                            .overlay(
                                RoundedRectangle(cornerRadius: 10)
                                    .strokeBorder(item.played ? CinemaColors.watchedGreen.opacity(0.5) : CinemaColors.border, lineWidth: 1)
                            )
                        }
                        .buttonStyle(.plain)

                        if let sid = item.seriesId {
                            Button {
                                Task { await state.openSeries(sid) }
                            } label: {
                                Label("Semua Season", systemImage: "tv")
                                    .fontWeight(.semibold)
                                    .foregroundStyle(CinemaColors.accentCyanBright)
                                    .padding(.horizontal, 16)
                                    .padding(.vertical, 12)
                                    .background(CinemaColors.accentCyan.opacity(0.16), in: RoundedRectangle(cornerRadius: 10))
                            }
                            .buttonStyle(.plain)
                        }
                    }

                    Text(item.overview?.isEmpty == false ? item.overview! : "Direct Play HTTP 206 Range streaming langsung dari JellyRust STB & Google Drive.")
                        .font(.body)
                        .foregroundStyle(CinemaColors.textSecondary)
                        .frame(maxWidth: 760, alignment: .leading)

                    // Technical Codec & Subtitle Info Card
                    VStack(alignment: .leading, spacing: 12) {
                        Label("Info Codec, Media & Subtitle", systemImage: "cpu")
                            .font(.headline)
                            .foregroundStyle(CinemaColors.textPrimary)

                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 160), spacing: 10)], spacing: 10) {
                            codecTile("Video Codec", CinemaFormat.prettyCodec(item.videoCodec) ?? "Auto / Hardware", accent: true)
                            codecTile("Audio Codec", CinemaFormat.prettyCodec(item.audioCodec) ?? "Auto / Native", accent: true)
                            codecTile("Resolusi", CinemaFormat.resolutionDetail(width: item.width, height: item.height))
                            codecTile("Container", item.container.uppercased())
                            codecTile("Bitrate", CinemaFormat.bitrate(item.bitrate).isEmpty ? "—" : CinemaFormat.bitrate(item.bitrate))
                            codecTile("Ukuran File", CinemaFormat.bytes(item.sizeBytes).isEmpty ? "—" : CinemaFormat.bytes(item.sizeBytes))
                            codecTile(
                                "Subtitle",
                                item.subtitles.isEmpty
                                    ? "Embedded / .SRT Lokal"
                                    : "\(item.subtitles.count) Server + Embedded / .SRT"
                            )
                            codecTile("Mode Putar", "Direct Play · HTTP 206")
                        }

                        if !item.subtitles.isEmpty {
                            HStack(spacing: 6) {
                                Image(systemName: "captions.bubble.fill")
                                    .foregroundStyle(CinemaColors.watchedGreen)
                                Text(item.subtitles.map { $0.title.isEmpty ? $0.language.uppercased() : $0.title }.joined(separator: ", "))
                                    .font(.caption)
                                    .foregroundStyle(CinemaColors.textSecondary)
                            }
                        }
                    }
                    .padding(16)
                    .background(CinemaColors.card, in: RoundedRectangle(cornerRadius: 14))
                    .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(CinemaColors.border, lineWidth: 1))
                }
                .padding(.horizontal, 24)
                .padding(.bottom, 32)
            }
        }
        .background(CinemaColors.canvas)
        .task(id: item.posterUrl) {
            guard let client = state.client else { return }
            posterURL = await client.posterURL(relativePath: item.posterUrl)
        }
    }

    private func codecTile(_ label: String, _ value: String, accent: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label.uppercased())
                .font(.system(size: 10, weight: .bold))
                .foregroundStyle(CinemaColors.textMuted)
            Text(value)
                .font(.system(size: 13, weight: .bold))
                .foregroundStyle(accent ? CinemaColors.accentCyanBright : CinemaColors.textPrimary)
                .lineLimit(1)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .background(Color.white.opacity(0.04), in: RoundedRectangle(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(CinemaColors.border, lineWidth: 1))
    }
}
