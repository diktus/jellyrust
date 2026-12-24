import SwiftUI

@main
struct JellyRustMacApp: App {
    @State private var appState = AppState()

    var body: some Scene {
        WindowGroup("JellyRust") {
            Group {
                if appState.user == nil {
                    LoginView()
                } else {
                    LibraryView()
                        .sheet(item: $appState.activePlayback) { req in
                            PlayerView(
                                request: req,
                                onPlayNext: { nextItem, remaining in
                                    appState.startPlayback(nextItem, resume: false, queue: remaining)
                                },
                                onClose: {
                                    appState.activePlayback = nil
                                    Task { await appState.refreshAll() }
                                }
                            )
                        }
                }
            }
            .environment(appState)
            .preferredColorScheme(.dark)
            .tint(CinemaColors.accentCyan)
            .frame(minWidth: 1020, minHeight: 660)
            .task {
                await appState.restoreSessionIfAvailable()
            }
        }
    }
}
