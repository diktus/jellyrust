import AVFoundation
import AVKit
import SwiftUI

struct PlayerView: View {
    @Environment(AppState.self) private var state
    let item: MediaItemDto
    let onClose: () -> Void

    @State private var mode: StreamMode
    @State private var player: AVPlayer = AVPlayer()
    @State private var selectedSubtitleId: String? = nil
    @State private var timeObserver: Any? = nil

    init(item: MediaItemDto, onClose: @escaping () -> Void) {
        self.item = item
        self.onClose = onClose
        let directContainers: Set<String> = ["mp4", "m4v", "mov", "mp3", "m4a", "wav"]
        _mode = State(initialValue: directContainers.contains(item.container.lowercased()) ? .direct : .hls)
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                VStack(alignment: .leading) {
                    Text(item.title)
                        .font(.headline)
                    Text("\(item.container.uppercased()) · \(item.videoCodec ?? "Media")")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()

                Picker("Mode", selection: $mode) {
                    ForEach(StreamMode.allCases) { m in
                        Text(m.rawValue).tag(m)
                    }
                }
                .pickerStyle(.segmented)
                .frame(width: 220)

                if !item.subtitles.isEmpty {
                    Picker("Subtitle", selection: $selectedSubtitleId) {
                        Text("Off").tag(String?.none)
                        ForEach(item.subtitles) { sub in
                            Text("\(sub.title) (\(sub.language))").tag(Optional(sub.id))
                        }
                    }
                    .frame(width: 180)
                }

                Button("Tutup") {
                    Task {
                        await syncProgress(paused: true)
                        cleanupPlayer()
                        onClose()
                    }
                }
                .buttonStyle(.bordered)
            }
            .padding()
            .background(Color(white: 0.09))

            VideoPlayer(player: player)
                .frame(minWidth: 860, minHeight: 520)
        }
        .task(id: mode) {
            await loadStream()
        }
        .onDisappear {
            cleanupPlayer()
        }
    }

    private func loadStream() async {
        guard let client = state.client,
              let url = await client.streamURL(itemId: item.id, mode: mode)
        else { return }

        let headers = await client.authHeaders()
        let asset = AVURLAsset(url: url, options: ["AVURLAssetHTTPHeaderFieldsKey": headers])
        let playerItem = AVPlayerItem(asset: asset)

        player.replaceCurrentItem(with: playerItem)
        if item.playbackPositionSecs > 1 {
            let target = CMTime(seconds: item.playbackPositionSecs, preferredTimescale: 600)
            await player.seek(to: target)
        }
        player.play()

        if timeObserver == nil {
            let interval = CMTime(seconds: 5, preferredTimescale: 1)
            timeObserver = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { _ in
                Task { await syncProgress(paused: false) }
            }
        }
    }

    private func syncProgress(paused: Bool) async {
        guard let client = state.client else { return }
        let secs = player.currentTime().seconds
        guard secs.isFinite && secs >= 0 else { return }
        await client.reportProgress(itemId: item.id, positionSecs: secs, isPaused: paused)
    }

    private func cleanupPlayer() {
        player.pause()
        if let obs = timeObserver {
            player.removeTimeObserver(obs)
            timeObserver = nil
        }
    }
}
