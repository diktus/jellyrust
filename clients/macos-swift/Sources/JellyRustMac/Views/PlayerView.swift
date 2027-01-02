import AppKit
import SwiftUI
import UniformTypeIdentifiers

struct PlayerView: View {
    @Environment(AppState.self) private var state
    let request: PlaybackRequest
    let onPlayNext: (MediaItemDto, [MediaItemDto]) -> Void
    let onClose: () -> Void

    @State private var mode: StreamMode = .direct
    @State private var engine = MPVEngine()
    @State private var showCodecPanel: Bool = false
    @State private var showControls: Bool = true
    @State private var isScrubbing: Bool = false
    @State private var scrubValue: Double = 0
    @State private var isDropTargeted: Bool = false
    @State private var hideControlsTask: Task<Void, Never>? = nil
    @State private var progressSyncTask: Task<Void, Never>? = nil
    @State private var keyMonitor: Any? = nil
    @State private var mouseMonitor: Any? = nil
    @State private var hasReportedStop: Bool = false
    @State private var isFullscreenWindow: Bool = false
    @State private var sleepInhibitor = DisplaySleepInhibitor()
    @State private var savedNormalFrame: NSRect? = nil
    @State private var pendingEnterPipAfterExitFullscreen: Bool = false
    @State private var isHoveringPip: Bool = false

    private var item: MediaItemDto { request.item }

    private var effectiveVideoCodec: String {
        if let live = engine.codecStats.videoCodec, !live.isEmpty {
            return CinemaFormat.prettyCodec(live) ?? live.uppercased()
        }
        return CinemaFormat.prettyCodec(item.videoCodec) ?? "Auto / Hardware"
    }

    private var effectiveAudioCodec: String {
        if let live = engine.codecStats.audioCodec, !live.isEmpty {
            let base = CinemaFormat.prettyCodec(live) ?? live.uppercased()
            if let ch = engine.codecStats.audioChannels, ch > 0 {
                let chLabel = ch == 6 ? "5.1" : ch == 8 ? "7.1" : ch == 2 ? "2.0" : "\(ch)ch"
                return "\(base) \(chLabel)"
            }
            return base
        }
        return CinemaFormat.prettyCodec(item.audioCodec) ?? "Auto / Native"
    }

    private var effectiveWidth: Int? { engine.codecStats.width ?? item.width }
    private var effectiveHeight: Int? { engine.codecStats.height ?? item.height }
    private var effectiveBitrate: Int64? { engine.codecStats.videoBitrate ?? item.bitrate }

    private var effectiveFps: Float? {
        if let fps = engine.codecStats.fps, fps > 0 { return Float(fps) }
        return nil
    }

    private var hwdecLabel: String {
        guard let hw = engine.codecStats.hwdecCurrent, !hw.isEmpty, hw != "no" else {
            return "Software (CPU)"
        }
        if hw.localizedCaseInsensitiveContains("videotoolbox") {
            return "VideoToolbox (Hardware)"
        }
        return hw
    }

    private var codecSummary: String {
        [
            CinemaFormat.resolutionTag(width: effectiveWidth, height: effectiveHeight),
            effectiveVideoCodec,
            effectiveAudioCodec,
            item.container.uppercased(),
            mode == .direct ? "Direct Play · libmpv" : "HLS · libmpv",
        ]
        .filter { !$0.isEmpty }
        .joined(separator: " · ")
    }

    private var activeSubtitleLabel: String {
        if engine.selectedSubtitleId == 0 {
            return "Subtitle: Mati"
        }
        if let track = engine.subtitleTracks.first(where: { $0.id == engine.selectedSubtitleId }) {
            return track.displayName
        }
        return "Subtitle #\(engine.selectedSubtitleId)"
    }

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()

            // Native libmpv GPU Video Surface (MKV, MP4, HEVC, AV1, DTS, ASS/SRT)
            MPVVideoView(
                engine: engine,
                isPipMode: state.isPipMode,
                onSingleClick: {
                    engine.togglePlayPause()
                    revealControlsTemporarily()
                },
                onDoubleClick: {
                    if state.isPipMode {
                        exitPipMode(animate: true)
                    } else {
                        toggleFullscreen()
                    }
                },
                onMouseMoved: {
                    revealControlsTemporarily()
                }
            )
            .ignoresSafeArea()

            // Buffering Indicator
            if engine.isBuffering && engine.errorMessage == nil {
                VStack(spacing: 10) {
                    ProgressView()
                        .controlSize(.large)
                        .tint(CinemaColors.accentCyanBright)
                    Text(engine.loadingDetail)
                        .font(.caption.bold())
                        .foregroundStyle(.white.opacity(0.90))
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: 360)
                }
                .padding(.horizontal, 22)
                .padding(.vertical, 16)
                .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 14))
            }

            // Status Toast (e.g. loaded .srt, delay changed, font size changed)
            if let toast = engine.statusToast {
                VStack {
                    Text(toast)
                        .font(.caption.bold())
                        .foregroundStyle(.white)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 8)
                        .background(Color.black.opacity(0.78), in: Capsule())
                        .overlay(Capsule().strokeBorder(CinemaColors.accentCyan.opacity(0.5), lineWidth: 1))
                        .padding(.top, 76)
                    Spacer()
                }
                .allowsHitTesting(false)
                .transition(.opacity)
            }

            // Drag & Drop .srt visual hint
            if isDropTargeted {
                RoundedRectangle(cornerRadius: 20)
                    .strokeBorder(CinemaColors.accentCyanBright, style: StrokeStyle(lineWidth: 3, dash: [10, 8]))
                    .background(CinemaColors.accentCyan.opacity(0.12), in: RoundedRectangle(cornerRadius: 20))
                    .overlay {
                        VStack(spacing: 10) {
                            Image(systemName: "captions.bubble.fill")
                                .font(.system(size: 42))
                                .foregroundStyle(CinemaColors.accentCyanBright)
                            Text("Lepas file .SRT / .VTT / .ASS untuk langsung memuat subtitle")
                                .font(.headline)
                                .foregroundStyle(.white)
                        }
                    }
                    .padding(28)
                    .allowsHitTesting(false)
            }

            // Playback Error Overlay (Retry only — no external player fallback needed)
            if let err = engine.errorMessage {
                VStack(spacing: 14) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 34))
                        .foregroundStyle(.yellow)
                    Text("Gagal memutar \(item.displayTitle)")
                        .font(.headline)
                        .foregroundStyle(.white)
                    Text(err)
                        .font(.caption)
                        .foregroundStyle(CinemaColors.textSecondary)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: 460)
                    HStack(spacing: 12) {
                        Button {
                            Task { await loadStream() }
                        } label: {
                            Label("Coba Lagi", systemImage: "arrow.clockwise")
                                .fontWeight(.bold)
                                .foregroundStyle(CinemaColors.playWhiteInk)
                                .padding(.horizontal, 18)
                                .padding(.vertical, 9)
                                .background(Color.white, in: RoundedRectangle(cornerRadius: 10))
                        }
                        .buttonStyle(.plain)

                        Button {
                            closePlayer()
                        } label: {
                            Text("Kembali")
                                .fontWeight(.semibold)
                                .foregroundStyle(.white)
                                .padding(.horizontal, 16)
                                .padding(.vertical, 9)
                                .background(Color.white.opacity(0.14), in: RoundedRectangle(cornerRadius: 10))
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(26)
                .background(Color(red: 0.06, green: 0.08, blue: 0.12).opacity(0.94), in: RoundedRectangle(cornerRadius: 16))
                .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(CinemaColors.border, lineWidth: 1))
            }

            // Floating Translucent Codec Info HUD Card
            if showCodecPanel && !state.isPipMode {
                VStack {
                    HStack {
                        Spacer()
                        codecInfoCard
                            .padding(.top, 74)
                            .padding(.trailing, 18)
                    }
                    Spacer()
                }
            }

            // Auto-Hiding Cinema Top & Bottom HUD Controls (or compact Pop-up Window HUD)
            if state.isPipMode {
                if isHoveringPip || showControls || engine.isPaused || engine.eofReached {
                    pipOverlay
                        .transition(.opacity.animation(.easeInOut(duration: 0.18)))
                }
            } else if showControls || engine.isPaused || engine.eofReached {
                VStack(spacing: 0) {
                    topBar
                    Spacer()
                    bottomBar
                }
                .transition(.opacity.animation(.easeInOut(duration: 0.2)))
            }
        }
        .onHover { hovering in
            isHoveringPip = hovering
        }
        .onDrop(of: [.fileURL], isTargeted: $isDropTargeted) { providers in
            handleSubtitleDrop(providers)
        }
        .task(id: "\(item.id)-\(mode.rawValue)") {
            await loadStream()
        }
        .onChange(of: engine.isPaused) { _, paused in
            updateDisplaySleepInhibition()
            if paused {
                hideControlsTask?.cancel()
                showControls = true
                showMouseCursor()
                if engine.isLoaded && engine.position > 1.0 {
                    Task { await syncProgress(stopped: false) }
                }
            } else {
                revealControlsTemporarily()
            }
        }
        .onChange(of: engine.eofReached) { _, reached in
            updateDisplaySleepInhibition()
            if reached {
                showMouseCursor()
                if engine.isLoaded {
                    Task { await syncProgress(stopped: true, explicitPlayed: true) }
                }
            }
        }
        .onChange(of: engine.isLoaded) { _, loaded in
            if loaded, request.isLiveStream, let chId = request.liveChannelId {
                Task { await state.reportIptvChannelStatus(channelId: chId, online: true) }
            }
        }
        .onChange(of: engine.errorMessage) { _, err in
            updateDisplaySleepInhibition()
            if err != nil, request.isLiveStream, let chId = request.liveChannelId {
                Task { await state.reportIptvChannelStatus(channelId: chId, online: false) }
            }
        }
        .onChange(of: showCodecPanel) { _, visible in
            if visible {
                showMouseCursor()
            } else if !engine.isPaused {
                revealControlsTemporarily()
            }
        }
        .onAppear {
            hasReportedStop = false
            isFullscreenWindow = NSApp.keyWindow?.styleMask.contains(.fullScreen) == true
            configureWindowChrome(forPlayer: true)
            installInputMonitors()
            startProgressSyncLoop()
            updateDisplaySleepInhibition()
            revealControlsTemporarily()
        }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didEnterFullScreenNotification)) { _ in
            isFullscreenWindow = true
            configureWindowChrome(forPlayer: true)
            if !engine.isPaused {
                revealControlsTemporarily()
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didExitFullScreenNotification)) { _ in
            isFullscreenWindow = false
            configureWindowChrome(forPlayer: true)
            showMouseCursor()
            if pendingEnterPipAfterExitFullscreen {
                pendingEnterPipAfterExitFullscreen = false
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) {
                    enterPipMode()
                }
            }
        }
        .onDisappear {
            if !request.isLiveStream, !hasReportedStop, let client = state.client {
                let loaded = engine.isLoaded
                let eof = engine.eofReached
                let pos = eof ? max(engine.position, engine.duration) : engine.position
                let itemId = item.id
                if loaded && (eof || (pos.isFinite && pos > 1.0)) {
                    hasReportedStop = true
                    Task.detached {
                        await client.reportStopped(
                            itemId: itemId,
                            positionSecs: pos,
                            played: eof ? true : nil
                        )
                    }
                }
            }
            cleanupAndShutdown()
        }
    }

    // MARK: - Top Control Bar

    private var topBar: some View {
        HStack(spacing: 10) {
            Button {
                closePlayer()
            } label: {
                Label("Kembali", systemImage: "chevron.left")
                    .font(.subheadline.bold())
                    .foregroundStyle(.white)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .background(Color.white.opacity(0.14), in: Capsule())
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

            // Audio Track Selector Menu
            if !engine.audioTracks.isEmpty {
                Menu {
                    ForEach(engine.audioTracks) { track in
                        Button {
                            engine.selectAudio(id: track.id)
                        } label: {
                            HStack {
                                Text(track.displayName)
                                if engine.selectedAudioId == track.id {
                                    Image(systemName: "checkmark")
                                }
                            }
                        }
                    }
                } label: {
                    Label("Audio", systemImage: "waveform")
                        .font(.caption.bold())
                        .foregroundStyle(.white)
                        .padding(.horizontal, 11)
                        .padding(.vertical, 6)
                        .background(Color.white.opacity(0.14), in: Capsule())
                }
                .menuStyle(.borderlessButton)
                .fixedSize()
            }

            // Subtitle Selector + Local .SRT Loader Menu
            Menu {
                Button {
                    selectAndSaveSubtitle(nil)
                } label: {
                    HStack {
                        Text("Matikan Subtitle")
                        if engine.selectedSubtitleId == 0 {
                            Image(systemName: "checkmark")
                        }
                    }
                }

                if !engine.subtitleTracks.isEmpty {
                    Divider()
                    ForEach(engine.subtitleTracks) { track in
                        Button {
                            selectAndSaveSubtitle(track)
                        } label: {
                            HStack {
                                Text(track.displayName)
                                if engine.selectedSubtitleId == track.id {
                                    Image(systemName: "checkmark")
                                }
                            }
                        }
                    }
                }

                Divider()

                Button {
                    openLocalSubtitlePicker()
                } label: {
                    Label("Muat File Subtitle (.srt / .vtt / .ass)...", systemImage: "folder.badge.plus")
                }

                Divider()

                Menu("Ukuran Teks Subtitle (\(Int(engine.subtitleFontSize)) pt)") {
                    Button("Kecil (34 pt)") { engine.setSubtitleFontSize(34) }
                    Button("Normal (44 pt)") { engine.setSubtitleFontSize(44) }
                    Button("Besar (54 pt)") { engine.setSubtitleFontSize(54) }
                    Button("Sangat Besar (64 pt)") { engine.setSubtitleFontSize(64) }
                }

                Menu(String(format: "Delay Subtitle (%+.1f dtk)", engine.subtitleDelay)) {
                    Button("Lebih Cepat -2.0 dtk") { engine.adjustSubtitleDelay(-2.0) }
                    Button("Lebih Cepat -0.5 dtk (Shift+Z)") { engine.adjustSubtitleDelay(-0.5) }
                    Button("Lebih Cepat -0.1 dtk (Z)") { engine.adjustSubtitleDelay(-0.1) }
                    Divider()
                    Button("Reset Delay (0.0 dtk)") { engine.resetSubtitleDelay() }
                    Divider()
                    Button("Lebih Lambat +0.1 dtk (X)") { engine.adjustSubtitleDelay(0.1) }
                    Button("Lebih Lambat +0.5 dtk (Shift+X)") { engine.adjustSubtitleDelay(0.5) }
                    Button("Lebih Lambat +2.0 dtk") { engine.adjustSubtitleDelay(2.0) }
                }
            } label: {
                let delayTag = abs(engine.subtitleDelay) >= 0.05
                    ? String(format: " (%+.1fs)", engine.subtitleDelay)
                    : ""
                Label(
                    engine.selectedSubtitleId == 0 ? "Subtitle" : "Sub Aktif\(delayTag)",
                    systemImage: engine.selectedSubtitleId == 0 ? "captions.bubble" : "captions.bubble.fill"
                )
                .font(.caption.bold())
                .foregroundStyle(engine.selectedSubtitleId == 0 ? .white : CinemaColors.accentCyanBright)
                .padding(.horizontal, 11)
                .padding(.vertical, 6)
                .background(
                    engine.selectedSubtitleId == 0 ? Color.white.opacity(0.14) : CinemaColors.accentCyan.opacity(0.26),
                    in: Capsule()
                )
            }
            .menuStyle(.borderlessButton)
            .fixedSize()

            // Quick Inline Subtitle Timing Override (Faster / Slower / Reset)
            if engine.selectedSubtitleId != 0 && !request.isLiveStream {
                HStack(spacing: 4) {
                    Button("-0.5s") {
                        engine.adjustSubtitleDelay(-0.5)
                        revealControlsTemporarily()
                    }
                    .buttonStyle(.plain)
                    .font(.caption2.bold())
                    .foregroundStyle(.white.opacity(0.9))
                    .padding(.horizontal, 5)
                    .padding(.vertical, 4)

                    Button("-0.1s") {
                        engine.adjustSubtitleDelay(-0.1)
                        revealControlsTemporarily()
                    }
                    .buttonStyle(.plain)
                    .font(.caption2.bold())
                    .foregroundStyle(.white)
                    .padding(.horizontal, 5)
                    .padding(.vertical, 4)

                    Button(String(format: "%+.1fs", engine.subtitleDelay)) {
                        engine.resetSubtitleDelay()
                        revealControlsTemporarily()
                    }
                    .buttonStyle(.plain)
                    .font(.caption2.monospacedDigit().bold())
                    .foregroundStyle(abs(engine.subtitleDelay) >= 0.05 ? CinemaColors.accentCyanBright : .white.opacity(0.85))
                    .padding(.horizontal, 5)
                    .padding(.vertical, 4)
                    .help("Klik untuk reset delay subtitle ke 0.0 detik (Pintasan: Z / X)")

                    Button("+0.1s") {
                        engine.adjustSubtitleDelay(0.1)
                        revealControlsTemporarily()
                    }
                    .buttonStyle(.plain)
                    .font(.caption2.bold())
                    .foregroundStyle(.white)
                    .padding(.horizontal, 5)
                    .padding(.vertical, 4)

                    Button("+0.5s") {
                        engine.adjustSubtitleDelay(0.5)
                        revealControlsTemporarily()
                    }
                    .buttonStyle(.plain)
                    .font(.caption2.bold())
                    .foregroundStyle(.white.opacity(0.9))
                    .padding(.horizontal, 5)
                    .padding(.vertical, 4)
                }
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(Color.white.opacity(0.12), in: Capsule())
                .overlay(Capsule().strokeBorder(Color.white.opacity(0.18), lineWidth: 0.75))
            }

            // Quick Local .SRT Load Button
            Button {
                openLocalSubtitlePicker()
            } label: {
                Label("Ganti .SRT", systemImage: "doc.text.magnifyingglass")
                    .font(.caption.bold())
                    .foregroundStyle(.white)
                    .padding(.horizontal, 11)
                    .padding(.vertical, 6)
                    .background(Color.white.opacity(0.14), in: Capsule())
            }
            .buttonStyle(.plain)
            .help("Pilih file subtitle .srt / .vtt / .ass dari Mac")

            // Info Codec HUD Toggle
            Button {
                showCodecPanel.toggle()
            } label: {
                Label("Info Codec", systemImage: "info.circle")
                    .font(.caption.bold())
                    .foregroundStyle(showCodecPanel ? CinemaColors.accentCyanBright : .white)
                    .padding(.horizontal, 11)
                    .padding(.vertical, 6)
                    .background(
                        showCodecPanel ? CinemaColors.accentCyan.opacity(0.28) : Color.white.opacity(0.14),
                        in: Capsule()
                    )
            }
            .buttonStyle(.plain)

            // Next Episode Button
            if let next = request.nextQueue.first {
                Button {
                    Task {
                        await syncProgress(stopped: true)
                        onPlayNext(next, Array(request.nextQueue.dropFirst()))
                    }
                } label: {
                    Label("Berikutnya", systemImage: "forward.end.fill")
                        .font(.caption.bold())
                        .foregroundStyle(CinemaColors.accentCyanBright)
                        .padding(.horizontal, 11)
                        .padding(.vertical, 6)
                        .background(CinemaColors.accentCyan.opacity(0.24), in: Capsule())
                }
                .buttonStyle(.plain)
            }

            if state.transcodingEnabled {
                Picker("Mode", selection: $mode) {
                    ForEach(StreamMode.allCases) { m in
                        Text(m == .direct ? "Direct" : "HLS").tag(m)
                    }
                }
                .pickerStyle(.segmented)
                .frame(width: 130)
            }
        }
        .padding(.horizontal, 18)
        .padding(.top, isFullscreenWindow ? 14 : 34)
        .padding(.bottom, 22)
        .background(
            LinearGradient(
                colors: [Color.black.opacity(0.86), Color.black.opacity(0.45), .clear],
                startPoint: .top,
                endPoint: .bottom
            )
        )
    }

    // MARK: - Bottom Cinema Control Bar

    private var bottomBar: some View {
        VStack(spacing: 10) {
            // Seekbar / Scrubber
            HStack(spacing: 12) {
                Text(formatClock(isScrubbing ? scrubValue : engine.position))
                    .font(.caption.monospacedDigit().bold())
                    .foregroundStyle(.white)
                    .frame(width: 62, alignment: .trailing)

                Slider(
                    value: Binding(
                        get: {
                            isScrubbing ? scrubValue : min(engine.position, max(engine.duration, 1))
                        },
                        set: { newValue in
                            scrubValue = newValue
                        }
                    ),
                    in: 0...max(engine.duration, 1),
                    onEditingChanged: { editing in
                        isScrubbing = editing
                        if !editing {
                            engine.seek(to: scrubValue)
                        }
                        revealControlsTemporarily()
                    }
                )
                .tint(CinemaColors.accentCyanBright)

                Text(formatClock(engine.duration))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(CinemaColors.textSecondary)
                    .frame(width: 62, alignment: .leading)
            }

            // Transport + Volume + Speed + Fullscreen Controls
            HStack(spacing: 14) {
                Button {
                    engine.seekRelative(-10)
                    revealControlsTemporarily()
                } label: {
                    Image(systemName: "gobackward.10")
                        .font(.system(size: 18, weight: .semibold))
                        .foregroundStyle(.white)
                        .frame(width: 34, height: 34)
                }
                .buttonStyle(.plain)
                .help("Mundur 10 detik (←)")

                Button {
                    engine.togglePlayPause()
                    revealControlsTemporarily()
                } label: {
                    Image(systemName: (engine.isPaused || engine.eofReached) ? "play.fill" : "pause.fill")
                        .font(.system(size: 20, weight: .bold))
                        .foregroundStyle(CinemaColors.playWhiteInk)
                        .frame(width: 42, height: 42)
                        .background(Color.white, in: Circle())
                }
                .buttonStyle(.plain)
                .help("Putar / Jeda (Space)")

                Button {
                    engine.seekRelative(10)
                    revealControlsTemporarily()
                } label: {
                    Image(systemName: "goforward.10")
                        .font(.system(size: 18, weight: .semibold))
                        .foregroundStyle(.white)
                        .frame(width: 34, height: 34)
                }
                .buttonStyle(.plain)
                .help("Maju 10 detik (→)")

                Divider()
                    .frame(height: 20)
                    .overlay(Color.white.opacity(0.22))

                // Volume Control
                HStack(spacing: 8) {
                    Button {
                        engine.toggleMute()
                    } label: {
                        Image(systemName: volumeIcon)
                            .font(.system(size: 15, weight: .semibold))
                            .foregroundStyle(.white)
                            .frame(width: 24)
                    }
                    .buttonStyle(.plain)
                    .help("Bisukan (M)")

                    Slider(
                        value: Binding(
                            get: { engine.isMuted ? 0 : engine.volume },
                            set: { newVal in
                                if engine.isMuted && newVal > 0 { engine.toggleMute() }
                                engine.setVolume(newVal)
                            }
                        ),
                        in: 0...100
                    )
                    .frame(width: 100)
                    .tint(.white)
                }

                Spacer()

                // Active Subtitle Quick Pill
                Text(activeSubtitleLabel)
                    .font(.caption)
                    .foregroundStyle(CinemaColors.textSecondary)
                    .lineLimit(1)
                    .frame(maxWidth: 260, alignment: .trailing)

                // Speed Selector
                Menu {
                    ForEach([0.75, 1.0, 1.25, 1.5, 2.0], id: \.self) { rate in
                        Button {
                            engine.setSpeed(rate)
                        } label: {
                            HStack {
                                Text(String(format: "%.2g×", rate))
                                if abs(engine.speed - rate) < 0.01 {
                                    Image(systemName: "checkmark")
                                }
                            }
                        }
                    }
                } label: {
                    Text(String(format: "%.2g×", engine.speed))
                        .font(.caption.bold())
                        .foregroundStyle(.white)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(Color.white.opacity(0.14), in: Capsule())
                }
                .menuStyle(.borderlessButton)
                .fixedSize()

                // Pop-up Window (Floating Picture-in-Picture) Toggle
                Button {
                    togglePipMode()
                } label: {
                    Image(systemName: "pip.enter")
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(.white)
                        .frame(width: 34, height: 34)
                        .background(Color.white.opacity(0.14), in: Circle())
                }
                .buttonStyle(.plain)
                .help("Pop-up Window / Mini-Player (P)")

                // Native macOS Fullscreen Toggle
                Button {
                    toggleFullscreen()
                } label: {
                    Image(systemName: "arrow.up.left.and.arrow.down.right")
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(.white)
                        .frame(width: 34, height: 34)
                        .background(Color.white.opacity(0.14), in: Circle())
                }
                .buttonStyle(.plain)
                .help("Layar Penuh (F)")
            }
        }
        .padding(.horizontal, 22)
        .padding(.top, 26)
        .padding(.bottom, 18)
        .background(
            LinearGradient(
                colors: [.clear, Color.black.opacity(0.65), Color.black.opacity(0.92)],
                startPoint: .top,
                endPoint: .bottom
            )
        )
    }

    // MARK: - Compact Floating Pop-up Window (PiP) Overlay

    private var pipOverlay: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Text(item.displayTitle)
                    .font(.caption.bold())
                    .foregroundStyle(.white)
                    .lineLimit(1)
                Spacer()
                Button {
                    exitPipMode(animate: true)
                } label: {
                    Image(systemName: "pip.exit")
                        .font(.system(size: 12, weight: .bold))
                        .foregroundStyle(.white)
                        .frame(width: 26, height: 26)
                        .background(Color.black.opacity(0.55), in: Circle())
                }
                .buttonStyle(.plain)
                .help("Kembalikan ke Jendela Penuh (P)")

                Button {
                    closePlayer()
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 11, weight: .bold))
                        .foregroundStyle(.white)
                        .frame(width: 26, height: 26)
                        .background(Color.black.opacity(0.55), in: Circle())
                }
                .buttonStyle(.plain)
                .help("Tutup Pemutar")
            }
            .padding(.horizontal, 10)
            .padding(.top, 8)
            .padding(.bottom, 12)
            .background(
                LinearGradient(
                    colors: [Color.black.opacity(0.78), .clear],
                    startPoint: .top,
                    endPoint: .bottom
                )
            )

            Spacer()

            VStack(spacing: 6) {
                Slider(
                    value: Binding(
                        get: {
                            isScrubbing ? scrubValue : min(engine.position, max(engine.duration, 1))
                        },
                        set: { newValue in
                            scrubValue = newValue
                        }
                    ),
                    in: 0...max(engine.duration, 1),
                    onEditingChanged: { editing in
                        isScrubbing = editing
                        if !editing {
                            engine.seek(to: scrubValue)
                        }
                    }
                )
                .controlSize(.mini)
                .tint(CinemaColors.accentCyanBright)

                HStack(spacing: 12) {
                    Text(formatClock(isScrubbing ? scrubValue : engine.position))
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(.white.opacity(0.85))

                    Spacer()

                    Button {
                        engine.seekRelative(-10)
                    } label: {
                        Image(systemName: "gobackward.10")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)

                    Button {
                        engine.togglePlayPause()
                    } label: {
                        Image(systemName: (engine.isPaused || engine.eofReached) ? "play.fill" : "pause.fill")
                            .font(.system(size: 14, weight: .bold))
                            .foregroundStyle(CinemaColors.playWhiteInk)
                            .frame(width: 30, height: 30)
                            .background(Color.white, in: Circle())
                    }
                    .buttonStyle(.plain)

                    Button {
                        engine.seekRelative(10)
                    } label: {
                        Image(systemName: "goforward.10")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)

                    Spacer()

                    Button {
                        engine.toggleMute()
                    } label: {
                        Image(systemName: volumeIcon)
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(.white.opacity(0.9))
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 10)
            .padding(.top, 12)
            .padding(.bottom, 8)
            .background(
                LinearGradient(
                    colors: [.clear, Color.black.opacity(0.85)],
                    startPoint: .top,
                    endPoint: .bottom
                )
            )
        }
    }

    // MARK: - Codec Info HUD Card

    private var codecInfoCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Label("Info Codec & libmpv", systemImage: "cpu")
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
            codecRow("Engine", "libmpv Native (MKV/MP4)")
            codecRow("Decoder", hwdecLabel, highlight: true)
            codecRow("Video Codec", effectiveVideoCodec, highlight: true)
            codecRow("Audio Codec", effectiveAudioCodec, highlight: true)
            codecRow("Resolusi", CinemaFormat.resolutionDetail(width: effectiveWidth, height: effectiveHeight, fps: effectiveFps))
            codecRow("Container", (engine.codecStats.fileFormat ?? item.container).uppercased())
            if !CinemaFormat.bitrate(effectiveBitrate).isEmpty {
                codecRow("Bitrate", CinemaFormat.bitrate(effectiveBitrate))
            }
            if !CinemaFormat.bytes(item.sizeBytes).isEmpty {
                codecRow("Ukuran File", CinemaFormat.bytes(item.sizeBytes))
            }
            if engine.duration > 0 {
                codecRow("Durasi", formatClock(engine.duration))
            }
            codecRow("Track Audio", "\(engine.audioTracks.count) track")
            codecRow("Track Subtitle", "\(engine.subtitleTracks.count) track (Embedded/SRT)")
            codecRow("Mode Putar", mode == .direct ? "Direct Play · HTTP 206" : "HLS Transcode")
        }
        .padding(14)
        .frame(width: 330)
        .background(Color(red: 0.05, green: 0.07, blue: 0.10).opacity(0.92), in: RoundedRectangle(cornerRadius: 14))
        .overlay(
            RoundedRectangle(cornerRadius: 14)
                .strokeBorder(CinemaColors.accentCyan.opacity(0.45), lineWidth: 1)
        )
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

    private var volumeIcon: String {
        if engine.isMuted || engine.volume <= 0.5 { return "speaker.slash.fill" }
        if engine.volume < 40 { return "speaker.wave.1.fill" }
        if engine.volume < 75 { return "speaker.wave.2.fill" }
        return "speaker.wave.3.fill"
    }

    // MARK: - Actions & Helpers

    private func loadStream() async {
        if request.isLiveStream, let liveURL = request.liveStreamURL {
            engine.loadStream(
                url: liveURL,
                headers: request.liveHeaders,
                startPosition: 0,
                serverSubtitles: [],
                preferredSubtitle: nil
            )
            return
        }

        guard let client = state.client,
              let url = await client.streamURL(itemId: item.id, mode: mode)
        else { return }

        let headers = await client.authHeaders()

        // Fetch fresh item details so sidecar subtitles & saved subtitle preference from server are always up-to-date
        let freshItem = (try? await client.getItem(itemId: item.id)) ?? item
        var serverSubs: [ServerSubtitleSpec] = []
        for sub in freshItem.subtitles {
            if let subURL = await client.subtitleURL(itemId: freshItem.id, subtitleId: sub.id) {
                serverSubs.append(
                    ServerSubtitleSpec(
                        id: sub.id,
                        url: subURL.absoluteString,
                        title: sub.title.isEmpty ? sub.language.uppercased() : sub.title,
                        language: sub.language
                    )
                )
            }
        }

        let startPos = (request.resume && !freshItem.played && freshItem.playbackPositionSecs > 1.0)
            ? freshItem.playbackPositionSecs
            : 0
        engine.loadStream(
            url: url,
            headers: headers,
            startPosition: startPos,
            serverSubtitles: serverSubs,
            preferredSubtitle: freshItem.preferredSubtitle
        )
    }

    private func selectAndSaveSubtitle(_ track: MPVTrack?) {
        engine.selectSubtitle(id: track?.id)
        saveSubtitlePreference(for: track)
    }

    private func saveSubtitlePreference(for track: MPVTrack?) {
        guard let prefKey = engine.preferenceKey(for: track),
              let client = state.client else { return }
        let itemId = item.id
        let label = track?.displayName ?? "Mati"
        engine.showToast(track == nil ? "Subtitle dimatikan (disimpan)" : "Default subtitle: \(label)")
        Task {
            await client.setSubtitlePreference(itemId: itemId, preferredSubtitle: prefKey)
        }
    }

    private func openLocalSubtitlePicker() {
        hideControlsTask?.cancel()
        showMouseCursor()

        let panel = NSOpenPanel()
        panel.title = "Pilih File Subtitle (.srt, .vtt, .ass)"
        panel.prompt = "Muat & Sinkronkan"
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false

        let exts = ["srt", "vtt", "ass", "ssa", "sub"]
        let types = exts.compactMap { UTType(filenameExtension: $0) }
        if !types.isEmpty {
            panel.allowedContentTypes = types
        }

        if panel.runModal() == .OK, let url = panel.url {
            loadAndUploadLocalSubtitle(fileURL: url)
        }
        if !engine.isPaused {
            revealControlsTemporarily()
        }
    }

    private func handleSubtitleDrop(_ providers: [NSItemProvider]) -> Bool {
        let supportedExts: Set<String> = ["srt", "vtt", "ass", "ssa", "sub"]
        var handled = false
        for provider in providers {
            if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                handled = true
                provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier, options: nil) { data, _ in
                    var resolvedURL: URL?
                    if let url = data as? URL {
                        resolvedURL = url
                    } else if let rawData = data as? Data {
                        resolvedURL = URL(dataRepresentation: rawData, relativeTo: nil)
                    }
                    guard let fileURL = resolvedURL,
                          supportedExts.contains(fileURL.pathExtension.lowercased()) else { return }
                    Task { @MainActor in
                        loadAndUploadLocalSubtitle(fileURL: fileURL)
                    }
                }
            }
        }
        return handled
    }

    /// Loads subtitle immediately in libmpv and syncs .srt/.vtt to the JellyRust server
    /// so Android, WebUI, and future macOS sessions automatically receive the same subtitle.
    private func loadAndUploadLocalSubtitle(fileURL: URL) {
        engine.addLocalSubtitle(fileURL: fileURL)

        let ext = fileURL.pathExtension.lowercased()
        guard ext == "srt" || ext == "vtt", let client = state.client else { return }

        let filename = fileURL.lastPathComponent
        let itemId = item.id

        Task {
            guard let rawData = try? Data(contentsOf: fileURL), !rawData.isEmpty else { return }
            let text = decodeSubtitleData(rawData)
            guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }

            do {
                let uploaded = try await client.uploadSubtitle(
                    itemId: itemId,
                    filename: filename,
                    content: text
                )
                await MainActor.run {
                    engine.showToast("Tersinkron ke server (Android/Web): \(uploaded.title)")
                }
            } catch {
                print("[SubtitleUpload] Gagal upload \(filename): \(error.localizedDescription)")
            }
        }
    }

    private func decodeSubtitleData(_ data: Data) -> String {
        let encodings: [String.Encoding] = [
            .utf8,
            .utf16,
            .windowsCP1252,
            .isoLatin1,
        ]
        for encoding in encodings {
            if let decoded = String(data: data, encoding: encoding) {
                return decoded.replacingOccurrences(of: "\u{FEFF}", with: "")
            }
        }
        return String(decoding: data, as: UTF8.self)
    }

    private func activePlayerWindow() -> NSWindow? {
        NSApp.keyWindow ?? NSApp.windows.first(where: { $0.isVisible && $0.canBecomeKey }) ?? NSApp.windows.first(where: { $0.canBecomeKey })
    }

    private func updateDisplaySleepInhibition() {
        let shouldKeepAwake = !engine.isPaused && !engine.eofReached && engine.errorMessage == nil
        sleepInhibitor.setActive(shouldKeepAwake, reason: "JellyRust sedang memutar \(item.displayTitle)")
    }

    private func toggleFullscreen() {
        if state.isPipMode {
            exitPipMode(animate: false)
        }
        activePlayerWindow()?.toggleFullScreen(nil)
    }

    private func togglePipMode() {
        if state.isPipMode {
            exitPipMode(animate: true)
        } else {
            enterPipMode()
        }
    }

    private func enterPipMode() {
        guard let window = activePlayerWindow() else { return }
        if window.styleMask.contains(.fullScreen) {
            pendingEnterPipAfterExitFullscreen = true
            window.toggleFullScreen(nil)
            return
        }

        if savedNormalFrame == nil {
            savedNormalFrame = window.frame
        }
        showCodecPanel = false
        showMouseCursor()
        state.isPipMode = true

        let aspect: CGFloat = {
            if let w = effectiveWidth, let h = effectiveHeight, w > 0, h > 0 {
                return min(max(CGFloat(w) / CGFloat(h), 1.2), 2.5)
            }
            return 16.0 / 9.0
        }()

        // Dispatch next cycle so SwiftUI releases the 1020x660 min-size constraint before shrinking.
        DispatchQueue.main.async {
            guard let win = activePlayerWindow() else { return }
            let screenFrame = (win.screen ?? NSScreen.main)?.visibleFrame
                ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
            let pipWidth: CGFloat = min(480, max(360, screenFrame.width * 0.30))
            let pipHeight: CGFloat = round(pipWidth / aspect)
            let margin: CGFloat = 22
            let pipFrame = NSRect(
                x: screenFrame.maxX - pipWidth - margin,
                y: screenFrame.minY + margin,
                width: pipWidth,
                height: pipHeight
            )

            win.minSize = NSSize(width: 320, height: 180)
            win.contentMinSize = NSSize(width: 320, height: 180)
            win.contentAspectRatio = NSSize(width: aspect, height: 1.0)
            win.level = .floating
            win.collectionBehavior.insert([.canJoinAllSpaces, .fullScreenAuxiliary])
            win.isMovableByWindowBackground = true
            win.standardWindowButton(.closeButton)?.isHidden = true
            win.standardWindowButton(.miniaturizeButton)?.isHidden = true
            win.standardWindowButton(.zoomButton)?.isHidden = true
            win.setFrame(pipFrame, display: true, animate: true)
            engine.showToast("Mode Pop-up Window (Selalu di Atas)")
        }
    }

    private func exitPipMode(animate: Bool) {
        pendingEnterPipAfterExitFullscreen = false
        let restoreFrame = savedNormalFrame
        savedNormalFrame = nil
        state.isPipMode = false

        guard let win = activePlayerWindow() else { return }
        win.level = .normal
        win.collectionBehavior.remove([.canJoinAllSpaces, .fullScreenAuxiliary])
        win.isMovableByWindowBackground = false
        win.resizeIncrements = NSSize(width: 1, height: 1)
        win.standardWindowButton(.closeButton)?.isHidden = false
        win.standardWindowButton(.miniaturizeButton)?.isHidden = false
        win.standardWindowButton(.zoomButton)?.isHidden = false
        win.minSize = NSSize(width: 1020, height: 660)
        win.contentMinSize = NSSize(width: 1020, height: 660)

        if let target = restoreFrame {
            win.setFrame(target, display: true, animate: animate)
        } else {
            let screenFrame = (win.screen ?? NSScreen.main)?.visibleFrame
                ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
            let w: CGFloat = min(1180, screenFrame.width - 80)
            let h: CGFloat = min(740, screenFrame.height - 80)
            let centered = NSRect(
                x: screenFrame.midX - w / 2,
                y: screenFrame.midY - h / 2,
                width: w,
                height: h
            )
            win.setFrame(centered, display: true, animate: animate)
        }
    }

    private func closePlayer() {
        if state.isPipMode {
            exitPipMode(animate: false)
        }
        if let win = activePlayerWindow(), win.styleMask.contains(.fullScreen) {
            win.toggleFullScreen(nil)
        }
        hasReportedStop = true
        let eof = engine.eofReached
        Task {
            await syncProgress(stopped: true, explicitPlayed: eof ? true : nil)
            cleanupAndShutdown()
            onClose()
        }
    }

    private func showMouseCursor() {
        NSCursor.setHiddenUntilMouseMoves(false)
    }

    private func hideMouseCursorIfEligible() {
        guard NSApp.isActive,
              !state.isPipMode,
              !engine.isPaused,
              !isScrubbing,
              !engine.eofReached,
              !showCodecPanel,
              NSApp.modalWindow == nil,
              NSApp.keyWindow?.attachedSheet == nil
        else { return }

        let window = NSApp.keyWindow ?? NSApp.windows.first(where: { $0.isVisible })
        let inFullscreen = isFullscreenWindow || (window?.styleMask.contains(.fullScreen) == true)
        let mouseInsideWindow = window?.frame.contains(NSEvent.mouseLocation) ?? false
        if inFullscreen || mouseInsideWindow {
            NSCursor.setHiddenUntilMouseMoves(true)
        }
    }

    private func revealControlsTemporarily() {
        showMouseCursor()
        showControls = true
        hideControlsTask?.cancel()
        hideControlsTask = Task {
            try? await Task.sleep(for: .seconds(3.2))
            if !Task.isCancelled && !engine.isPaused && !isScrubbing && !engine.eofReached {
                await MainActor.run {
                    showControls = false
                    hideMouseCursorIfEligible()
                }
            }
        }
    }

    private func installInputMonitors() {
        removeInputMonitors()
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            // Ignore when modifiers like Cmd are pressed (let macOS handle Cmd+Q, Cmd+W, etc.)
            if event.modifierFlags.contains(.command) || event.modifierFlags.contains(.control) {
                return event
            }
            switch event.keyCode {
            case 49: // Space
                engine.togglePlayPause()
                revealControlsTemporarily()
                return nil
            case 123: // Left Arrow
                engine.seekRelative(-10)
                revealControlsTemporarily()
                return nil
            case 124: // Right Arrow
                engine.seekRelative(10)
                revealControlsTemporarily()
                return nil
            case 126: // Up Arrow
                engine.setVolume(engine.volume + 5)
                revealControlsTemporarily()
                return nil
            case 125: // Down Arrow
                engine.setVolume(engine.volume - 5)
                revealControlsTemporarily()
                return nil
            case 53: // Escape
                if state.isPipMode {
                    exitPipMode(animate: true)
                } else if let win = NSApp.keyWindow, win.styleMask.contains(.fullScreen) {
                    win.toggleFullScreen(nil)
                } else {
                    closePlayer()
                }
                return nil
            default:
                break
            }

            switch event.charactersIgnoringModifiers?.lowercased() {
            case "f":
                toggleFullscreen()
                return nil
            case "p":
                togglePipMode()
                return nil
            case "m":
                engine.toggleMute()
                revealControlsTemporarily()
                return nil
            case "i":
                showCodecPanel.toggle()
                return nil
            case "s":
                let nextTrack = engine.cycleSubtitle()
                saveSubtitlePreference(for: nextTrack)
                revealControlsTemporarily()
                return nil
            case "z":
                let step = event.modifierFlags.contains(.shift) ? -0.5 : -0.1
                engine.adjustSubtitleDelay(step)
                revealControlsTemporarily()
                return nil
            case "x":
                let step = event.modifierFlags.contains(.shift) ? 0.5 : 0.1
                engine.adjustSubtitleDelay(step)
                revealControlsTemporarily()
                return nil
            default:
                return event
            }
        }

        mouseMonitor = NSEvent.addLocalMonitorForEvents(matching: .mouseMoved) { event in
            if abs(event.deltaX) > 0.1 || abs(event.deltaY) > 0.1 {
                revealControlsTemporarily()
            }
            return event
        }
    }

    private func removeInputMonitors() {
        if let monitor = keyMonitor {
            NSEvent.removeMonitor(monitor)
            keyMonitor = nil
        }
        if let monitor = mouseMonitor {
            NSEvent.removeMonitor(monitor)
            mouseMonitor = nil
        }
    }

    private func startProgressSyncLoop() {
        progressSyncTask?.cancel()
        progressSyncTask = Task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(5))
                if Task.isCancelled { break }
                if engine.isLoaded && !engine.isPaused {
                    await syncProgress(stopped: false)
                }
            }
        }
    }

    private func syncProgress(stopped: Bool, explicitPlayed: Bool? = nil) async {
        guard !request.isLiveStream else { return }
        guard let client = state.client else { return }
        guard engine.isLoaded else { return }
        let isEof = explicitPlayed == true || engine.eofReached
        let secs = isEof ? max(engine.position, engine.duration) : engine.position
        guard secs.isFinite && (isEof || secs > 1.0) else { return }
        if stopped {
            await client.reportStopped(
                itemId: item.id,
                positionSecs: secs,
                played: explicitPlayed ?? (engine.eofReached ? true : nil)
            )
        } else {
            await client.reportProgress(itemId: item.id, positionSecs: secs, isPaused: engine.isPaused)
        }
    }

    private func configureWindowChrome(forPlayer: Bool) {
        DispatchQueue.main.async {
            guard let window = activePlayerWindow() else {
                return
            }
            if forPlayer {
                window.acceptsMouseMovedEvents = true
                window.toolbar?.isVisible = false
                window.titleVisibility = .hidden
                window.titlebarAppearsTransparent = true
                window.styleMask.insert(.fullSizeContentView)
            } else {
                window.level = .normal
                window.collectionBehavior.remove([.canJoinAllSpaces, .fullScreenAuxiliary])
                window.isMovableByWindowBackground = false
                window.resizeIncrements = NSSize(width: 1, height: 1)
                window.standardWindowButton(.closeButton)?.isHidden = false
                window.standardWindowButton(.miniaturizeButton)?.isHidden = false
                window.standardWindowButton(.zoomButton)?.isHidden = false
                window.titlebarAppearsTransparent = false
                window.titleVisibility = .visible
                window.toolbar?.isVisible = true
            }
        }
    }

    private func cleanupAndShutdown() {
        hideControlsTask?.cancel()
        hideControlsTask = nil
        progressSyncTask?.cancel()
        progressSyncTask = nil
        removeInputMonitors()
        sleepInhibitor.release()
        if state.isPipMode {
            exitPipMode(animate: false)
        }
        showMouseCursor()
        configureWindowChrome(forPlayer: false)
        engine.shutdown()
    }

    private func formatClock(_ secs: Double) -> String {
        guard secs.isFinite && secs >= 0 else { return "00:00" }
        let total = Int(secs)
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        if h > 0 {
            return String(format: "%d:%02d:%02d", h, m, s)
        }
        return String(format: "%02d:%02d", m, s)
    }
}
