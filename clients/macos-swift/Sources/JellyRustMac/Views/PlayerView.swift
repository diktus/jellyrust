import AppKit
import AVFoundation
import AVKit
import CoreMedia
import SwiftUI

private struct LiveAVCodecInfo {
    var videoCodec: String?
    var audioCodec: String?
    var width: Int?
    var height: Int?
    var frameRate: Float?
    var bitrate: Int64?
}

/// Direct AppKit AVPlayerView wrapper (bypasses SwiftUI's _AVKit_SwiftUI bridge which crashes
/// with getSuperclassMetadata in SwiftPM-packaged macOS apps) and enables native macOS
/// fullscreen + Picture-in-Picture controls.
private struct NativeAVPlayerView: NSViewRepresentable {
    let player: AVPlayer

    func makeNSView(context: Context) -> AVPlayerView {
        let view = AVPlayerView()
        view.player = player
        view.controlsStyle = .floating
        view.showsFullScreenToggleButton = true
        view.allowsPictureInPicturePlayback = true
        view.updatesNowPlayingInfoCenter = true
        return view
    }

    func updateNSView(_ nsView: AVPlayerView, context: Context) {
        if nsView.player !== player {
            nsView.player = player
        }
    }

    static func dismantleNSView(_ nsView: AVPlayerView, coordinator: ()) {
        nsView.player?.pause()
        nsView.player = nil
    }
}

struct PlayerView: View {
    @Environment(AppState.self) private var state
    let request: PlaybackRequest
    let onPlayNext: (MediaItemDto, [MediaItemDto]) -> Void
    let onClose: () -> Void

    @State private var mode: StreamMode = .direct
    @State private var player: AVPlayer = AVPlayer()
    @State private var selectedSubtitleId: String? = nil
    @State private var timeObserver: Any? = nil
    @State private var statusObservation: NSKeyValueObservation? = nil
    @State private var playbackError: String? = nil
    @State private var copiedBanner: Bool = false
    @State private var showCodecPanel: Bool = false
    @State private var liveCodec = LiveAVCodecInfo()

    private var item: MediaItemDto { request.item }

    private var effectiveVideoCodec: String {
        liveCodec.videoCodec ?? CinemaFormat.prettyCodec(item.videoCodec) ?? "Auto / Hardware"
    }

    private var effectiveAudioCodec: String {
        liveCodec.audioCodec ?? CinemaFormat.prettyCodec(item.audioCodec) ?? "Auto / Native"
    }

    private var effectiveWidth: Int? { liveCodec.width ?? item.width }
    private var effectiveHeight: Int? { liveCodec.height ?? item.height }
    private var effectiveBitrate: Int64? { liveCodec.bitrate ?? item.bitrate }

    private var codecSummary: String {
        [
            CinemaFormat.resolutionTag(width: effectiveWidth, height: effectiveHeight),
            liveCodec.videoCodec ?? CinemaFormat.prettyCodec(item.videoCodec) ?? "",
            liveCodec.audioCodec ?? CinemaFormat.prettyCodec(item.audioCodec) ?? "",
            item.container.uppercased(),
            mode == .direct ? "Direct Play" : "HLS",
        ]
        .filter { !$0.isEmpty }
        .joined(separator: " · ")
    }

    var body: some View {
        ZStack(alignment: .top) {
            Color.black.ignoresSafeArea()

            VStack(spacing: 0) {
                // Floating Cinema Top Bar matched with Android PlayerScreen
                HStack(spacing: 12) {
                    Button {
                        Task {
                            await syncProgress(stopped: true)
                            cleanupPlayer()
                            onClose()
                        }
                    } label: {
                        Label("Kembali", systemImage: "chevron.left")
                            .font(.subheadline.bold())
                            .padding(.horizontal, 12)
                            .padding(.vertical, 6)
                            .background(Color.white.opacity(0.12), in: Capsule())
                    }
                    .buttonStyle(.plain)

                    VStack(alignment: .leading, spacing: 2) {
                        Text(item.displayTitle)
                            .font(.headline)
                            .foregroundStyle(.white)
                            .lineLimit(1)
                        Text(codecSummary)
                            .font(.caption.bold())
                            .foregroundStyle(CinemaColors.accentCyanBright)
                            .lineLimit(1)
                    }

                    Spacer()

                    Button {
                        showCodecPanel.toggle()
                    } label: {
                        Label("Info Codec", systemImage: "info.circle")
                            .font(.caption.bold())
                            .foregroundStyle(showCodecPanel ? CinemaColors.accentCyanBright : .white)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 6)
                            .background(
                                showCodecPanel ? CinemaColors.accentCyan.opacity(0.28) : Color.white.opacity(0.12),
                                in: Capsule()
                            )
                    }
                    .buttonStyle(.plain)

                    Button {
                        Task { await copyStreamURL() }
                    } label: {
                        Label(copiedBanner ? "Link Disalin" : "Salin Link VLC", systemImage: copiedBanner ? "checkmark" : "link")
                            .font(.caption.bold())
                            .foregroundStyle(copiedBanner ? CinemaColors.watchedGreen : .white)
                            .padding(.horizontal, 11)
                            .padding(.vertical, 6)
                            .background(Color.white.opacity(0.12), in: Capsule())
                    }
                    .buttonStyle(.plain)

                    if let next = request.nextQueue.first {
                        Button {
                            Task {
                                await syncProgress(stopped: true)
                                cleanupPlayer()
                                onPlayNext(next, Array(request.nextQueue.dropFirst()))
                            }
                        } label: {
                            Label("Berikutnya", systemImage: "forward.end.fill")
                                .font(.caption.bold())
                                .foregroundStyle(CinemaColors.accentCyanBright)
                                .padding(.horizontal, 12)
                                .padding(.vertical, 6)
                                .background(CinemaColors.accentCyan.opacity(0.22), in: Capsule())
                        }
                        .buttonStyle(.plain)
                    }

                    if !item.subtitles.isEmpty {
                        Picker("Subtitle", selection: $selectedSubtitleId) {
                            Text("Sub: Mati").tag(String?.none)
                            ForEach(item.subtitles) { sub in
                                Text("\(sub.title) (\(sub.language))").tag(Optional(sub.id))
                            }
                        }
                        .frame(width: 170)
                    }

                    if state.transcodingEnabled {
                        Picker("Mode", selection: $mode) {
                            ForEach(StreamMode.allCases) { m in
                                Text(m == .direct ? "Direct" : "HLS").tag(m)
                            }
                        }
                        .pickerStyle(.segmented)
                        .frame(width: 140)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .background(CinemaColors.sidebar)
                .overlay(alignment: .bottom) { Divider().overlay(CinemaColors.border) }

                ZStack(alignment: .topTrailing) {
                    NativeAVPlayerView(player: player)
                        .frame(minWidth: 920, minHeight: 540)

                    // Friendly fallback notice if AVPlayer cannot decode container (e.g. MKV/DTS)
                    if let err = playbackError {
                        VStack(spacing: 12) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .font(.system(size: 32))
                                .foregroundStyle(.yellow)
                            Text("Format \(item.container.uppercased()) tidak didukung langsung oleh AVPlayer macOS")
                                .font(.headline)
                                .foregroundStyle(.white)
                            Text(err)
                                .font(.caption)
                                .foregroundStyle(CinemaColors.textSecondary)
                                .multilineTextAlignment(.center)
                                .frame(maxWidth: 460)
                            Button {
                                Task { await copyStreamURL() }
                            } label: {
                                Label("Salin Link Direct Stream untuk IINA / VLC", systemImage: "doc.on.doc")
                                    .fontWeight(.bold)
                                    .foregroundStyle(CinemaColors.playWhiteInk)
                                    .padding(.horizontal, 18)
                                    .padding(.vertical, 10)
                                    .background(Color.white, in: RoundedRectangle(cornerRadius: 10))
                            }
                            .buttonStyle(.plain)
                        }
                        .padding(24)
                        .background(Color(red: 0.06, green: 0.08, blue: 0.12).opacity(0.94), in: RoundedRectangle(cornerRadius: 16))
                        .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(CinemaColors.border, lineWidth: 1))
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }

                    // Floating Translucent Codec Info HUD Card
                    if showCodecPanel {
                        VStack(alignment: .leading, spacing: 8) {
                            HStack {
                                Label("Info Codec & Stream", systemImage: "cpu")
                                    .font(.subheadline.bold())
                                    .foregroundStyle(.white)
                                Spacer()
                                Button {
                                    showCodecPanel = false
                                } label: {
                                    Image(systemName: "xmark")
                                        .font(.caption.bold())
                                        .foregroundStyle(CinemaColors.textSecondary)
                                }
                                .buttonStyle(.plain)
                            }
                            Divider().overlay(CinemaColors.border)
                            codecRow("Video Codec", effectiveVideoCodec, highlight: true)
                            codecRow("Audio Codec", effectiveAudioCodec, highlight: true)
                            codecRow("Resolusi", CinemaFormat.resolutionDetail(width: effectiveWidth, height: effectiveHeight, fps: liveCodec.frameRate))
                            codecRow("Container", item.container.uppercased())
                            if !CinemaFormat.bitrate(effectiveBitrate).isEmpty {
                                codecRow("Bitrate", CinemaFormat.bitrate(effectiveBitrate))
                            }
                            if !CinemaFormat.bytes(item.sizeBytes).isEmpty {
                                codecRow("Ukuran File", CinemaFormat.bytes(item.sizeBytes))
                            }
                            if !CinemaFormat.duration(item.durationSecs).isEmpty {
                                codecRow("Durasi", CinemaFormat.duration(item.durationSecs))
                            }
                            codecRow("Subtitle", item.subtitles.isEmpty ? "Tidak ada" : "\(item.subtitles.count) track (WebVTT)")
                            codecRow("Mode Putar", mode == .direct ? "Direct Play · HTTP 206" : "HLS Transcode")
                        }
                        .padding(14)
                        .frame(width: 310)
                        .background(Color(red: 0.05, green: 0.07, blue: 0.10).opacity(0.92), in: RoundedRectangle(cornerRadius: 14))
                        .overlay(
                            RoundedRectangle(cornerRadius: 14)
                                .strokeBorder(CinemaColors.accentCyan.opacity(0.45), lineWidth: 1)
                        )
                        .padding(16)
                    }
                }
            }
        }
        .task(id: "\(item.id)-\(mode.rawValue)") {
            await loadStream()
        }
        .onDisappear {
            cleanupPlayer()
        }
    }

    private func codecRow(_ label: String, _ value: String, highlight: Bool = false) -> some View {
        HStack {
            Text(label)
                .font(.caption)
                .foregroundStyle(CinemaColors.textMuted)
            Spacer()
            Text(value)
                .font(.caption.bold())
                .foregroundStyle(highlight ? CinemaColors.accentCyanBright : CinemaColors.textPrimary)
                .lineLimit(1)
        }
    }

    private func copyStreamURL() async {
        guard let client = state.client,
              let url = await client.streamURL(itemId: item.id, mode: mode) else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(url.absoluteString, forType: .string)
        copiedBanner = true
        try? await Task.sleep(for: .seconds(2))
        copiedBanner = false
    }

    private func loadStream() async {
        playbackError = nil
        guard let client = state.client,
              let url = await client.streamURL(itemId: item.id, mode: mode)
        else { return }

        let headers = await client.authHeaders()
        let asset = AVURLAsset(url: url, options: ["AVURLAssetHTTPHeaderFieldsKey": headers])
        let playerItem = AVPlayerItem(asset: asset)

        statusObservation?.invalidate()
        statusObservation = playerItem.observe(\.status, options: [.new]) { pItem, _ in
            if pItem.status == .failed {
                let msg = pItem.error?.localizedDescription
                    ?? "macOS AVPlayer mendukung MP4/MOV (H.264/HEVC). Untuk MKV, salin link stream dan buka di IINA atau VLC."
                Task { @MainActor in
                    self.playbackError = msg
                }
            }
        }

        player.replaceCurrentItem(with: playerItem)
        if request.resume && item.hasResume {
            let target = CMTime(seconds: item.playbackPositionSecs, preferredTimescale: 600)
            await player.seek(to: target)
        }
        player.play()

        // Inspect live video & audio codec metadata from AVAsset tracks
        Task { await inspectAssetCodecs(asset) }

        if timeObserver == nil {
            let interval = CMTime(seconds: 5, preferredTimescale: 1)
            timeObserver = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { _ in
                Task { await syncProgress(stopped: false) }
            }
        }
    }

    private func inspectAssetCodecs(_ asset: AVURLAsset) async {
        var info = LiveAVCodecInfo()
        if let vTrack = try? await asset.loadTracks(withMediaType: .video).first {
            if let descs = try? await vTrack.load(.formatDescriptions), let first = descs.first {
                let sub = CMFormatDescriptionGetMediaSubType(first)
                info.videoCodec = fourCCToCodecName(sub)
            }
            if let size = try? await vTrack.load(.naturalSize), size.width > 0, size.height > 0 {
                info.width = Int(abs(size.width))
                info.height = Int(abs(size.height))
            }
            if let fps = try? await vTrack.load(.nominalFrameRate), fps > 0 {
                info.frameRate = fps
            }
            if let rate = try? await vTrack.load(.estimatedDataRate), rate > 0 {
                info.bitrate = Int64(rate)
            }
        }
        if let aTrack = try? await asset.loadTracks(withMediaType: .audio).first {
            if let descs = try? await aTrack.load(.formatDescriptions), let first = descs.first {
                let sub = CMFormatDescriptionGetMediaSubType(first)
                info.audioCodec = fourCCToCodecName(sub)
            }
        }
        await MainActor.run {
            self.liveCodec = info
        }
    }

    private func fourCCToCodecName(_ code: FourCharCode) -> String? {
        let chars: [UInt8] = [
            UInt8((code >> 24) & 0xFF),
            UInt8((code >> 16) & 0xFF),
            UInt8((code >> 8) & 0xFF),
            UInt8(code & 0xFF),
        ]
        let raw = String(bytes: chars, encoding: .ascii)?.trimmingCharacters(in: .whitespaces) ?? ""
        switch raw.lowercased() {
        case "hvc1", "hev1": return "HEVC (H.265)"
        case "avc1", "avc3": return "H.264 (AVC)"
        case "av01": return "AV1"
        case "vp09": return "VP9"
        case "mp4a", "aac ", "aach", "aacp": return "AAC"
        case "ec-3": return "EAC3 (DD+)"
        case "ac-3": return "AC3 (Dolby)"
        case "opus": return "Opus"
        case "flac": return "FLAC"
        case ".mp3": return "MP3"
        default: return raw.isEmpty ? nil : raw.uppercased()
        }
    }

    private func syncProgress(stopped: Bool) async {
        guard let client = state.client else { return }
        let secs = player.currentTime().seconds
        guard secs.isFinite && secs >= 0 else { return }
        if stopped {
            await client.reportStopped(itemId: item.id, positionSecs: secs)
        } else {
            await client.reportProgress(itemId: item.id, positionSecs: secs, isPaused: false)
        }
    }

    private func cleanupPlayer() {
        statusObservation?.invalidate()
        statusObservation = nil
        player.pause()
        player.replaceCurrentItem(with: nil)
        if let obs = timeObserver {
            player.removeTimeObserver(obs)
            timeObserver = nil
        }
    }
}
