import AppKit
import Darwin
import SwiftUI

final class JellyRustAppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        NSApp.activate(ignoringOtherApps: true)
        DispatchQueue.main.async {
            for window in NSApp.windows {
                window.makeKeyAndOrderFront(nil)
            }
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }
}

@main
struct JellyRustMacApp: App {
    @NSApplicationDelegateAdaptor(JellyRustAppDelegate.self) private var appDelegate
    @State private var appState = AppState()

    init() {
        // Required by libmpv on non-English locales (e.g. id_ID)
        setlocale(LC_NUMERIC, "C")

        NSApplication.shared.setActivationPolicy(.regular)

        if let url = Bundle.main.url(forResource: "AppIcon", withExtension: "png")
            ?? Bundle.main.url(forResource: "AppIcon", withExtension: "icns"),
           let icon = NSImage(contentsOf: url) {
            NSApplication.shared.applicationIconImage = icon
        }
    }

    var body: some Scene {
        WindowGroup("JellyRust") {
            Group {
                if appState.user == nil {
                    LoginView()
                } else {
                    ZStack {
                        LibraryView()
                            .opacity(appState.activePlayback == nil ? 1 : 0)
                            .allowsHitTesting(appState.activePlayback == nil)

                        if let req = appState.activePlayback {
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
                            .transition(.opacity)
                        }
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
