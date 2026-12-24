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
                        .sheet(item: $appState.activeItem) { item in
                            PlayerView(item: item) {
                                appState.activeItem = nil
                                Task { await appState.refreshAll() }
                            }
                        }
                }
            }
            .environment(appState)
            .preferredColorScheme(.dark)
            .frame(minWidth: 960, minHeight: 620)
        }
    }
}
