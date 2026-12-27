import AppKit
import Darwin
import SwiftUI

private func resolveJellyRustAppIcon() -> NSImage? {
    var candidateURLs: [URL] = []

    if let mainPng = Bundle.main.url(forResource: "AppIcon", withExtension: "png") {
        candidateURLs.append(mainPng)
    }
    if let mainIcns = Bundle.main.url(forResource: "AppIcon", withExtension: "icns") {
        candidateURLs.append(mainIcns)
    }

    // SwiftPM resource bundle inside Contents/Resources (packaged .app) or next to executable (Xcode Run / swift run)
    let bundleSearchRoots: [URL] = [
        Bundle.main.resourceURL,
        Bundle.main.bundleURL,
        Bundle.main.executableURL?.deletingLastPathComponent(),
    ].compactMap { $0 }

    for root in bundleSearchRoots {
        let spmBundleURL = root.appendingPathComponent("JellyRustMac_JellyRustMac.bundle")
        if let spmBundle = Bundle(url: spmBundleURL) {
            if let png = spmBundle.url(forResource: "AppIcon", withExtension: "png") {
                candidateURLs.append(png)
            }
            if let icns = spmBundle.url(forResource: "AppIcon", withExtension: "icns") {
                candidateURLs.append(icns)
            }
        }
    }

    for url in candidateURLs {
        if let img = NSImage(contentsOf: url) {
            return img
        }
    }
    return nil
}

final class JellyRustAppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        if let icon = resolveJellyRustAppIcon() {
            NSApp.applicationIconImage = icon
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        if let icon = resolveJellyRustAppIcon() {
            NSApp.applicationIconImage = icon
            NSApp.dockTile.display()
        }
        NSApp.activate(ignoringOtherApps: true)
        DispatchQueue.main.async {
            for window in NSApp.windows where window.canBecomeKey {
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
        if let icon = resolveJellyRustAppIcon() {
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
                                    Task {
                                        await appState.refreshAll()
                                        if let current = appState.selectedItem {
                                            await appState.openItemDetail(current)
                                        }
                                    }
                                }
                            )
                            .id(req.id)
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
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
                guard appState.user != nil, appState.activePlayback == nil else { return }
                Task {
                    await appState.refreshAll()
                    if let current = appState.selectedItem {
                        await appState.openItemDetail(current)
                    }
                }
            }
        }
    }
}
