import AppKit
import CryptoKit
import Foundation
import ImageIO
import SwiftUI

/// High-performance 2-tier (RAM NSCache + persistent disk cache) poster & thumbnail loader
/// with ImageIO downsampling and in-flight request deduplication.
final class PosterCache: @unchecked Sendable {
    static let shared = PosterCache()

    private let memoryCache = NSCache<NSString, NSImage>()
    private let diskDirectory: URL
    private let session: URLSession
    private let lock = NSLock()
    private var inFlight: [String: Task<NSImage?, Never>] = [:]

    private init() {
        memoryCache.countLimit = 300
        memoryCache.totalCostLimit = 140 * 1024 * 1024 // ~140 MB RAM cache

        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSTemporaryDirectory())
        diskDirectory = caches
            .appendingPathComponent("dev.jellyrust.macos", isDirectory: true)
            .appendingPathComponent("posters", isDirectory: true)
        try? FileManager.default.createDirectory(at: diskDirectory, withIntermediateDirectories: true)

        let cfg = URLSessionConfiguration.default
        cfg.requestCachePolicy = .returnCacheDataElseLoad
        cfg.timeoutIntervalForRequest = 15
        cfg.httpMaximumConnectionsPerHost = 8
        session = URLSession(configuration: cfg)
    }

    private func cacheKey(url: URL, maxPixelSize: Int) -> String {
        "\(url.absoluteString)#\(maxPixelSize)"
    }

    private func diskFileURL(for key: String) -> URL {
        let digest = SHA256.hash(data: Data(key.utf8))
        let hex = digest.map { String(format: "%02x", $0) }.joined()
        return diskDirectory.appendingPathComponent("\(hex).img")
    }

    /// Synchronous 0ms RAM lookup so views render cached posters on the very first frame without flickering.
    func cachedImage(for url: URL, maxPixelSize: Int) -> NSImage? {
        let key = cacheKey(url: url, maxPixelSize: maxPixelSize) as NSString
        return memoryCache.object(forKey: key)
    }

    func invalidate(url: URL) {
        for size in [480, 1400] {
            let key = cacheKey(url: url, maxPixelSize: size)
            memoryCache.removeObject(forKey: key as NSString)
            try? FileManager.default.removeItem(at: diskFileURL(for: key))
        }
    }

    func loadImage(for url: URL, maxPixelSize: Int = 480) async -> NSImage? {
        let key = cacheKey(url: url, maxPixelSize: maxPixelSize)
        if let hit = memoryCache.object(forKey: key as NSString) {
            return hit
        }

        lock.lock()
        if let existing = inFlight[key] {
            lock.unlock()
            return await existing.value
        }

        let task = Task<NSImage?, Never> { [weak self] in
            guard let self else { return nil }
            let diskURL = self.diskFileURL(for: key)

            // 1. Check persistent disk cache first (instant after restart)
            if let diskData = try? Data(contentsOf: diskURL),
               let img = Self.decodeDownsampled(data: diskData, maxPixelSize: maxPixelSize) {
                self.storeInMemory(img, key: key)
                return img
            }

            // 2. Fetch from JellyRust server once and persist raw bytes to disk cache
            do {
                let (data, response) = try await self.session.data(from: url)
                if let http = response as? HTTPURLResponse, !(200..<300).contains(http.statusCode) {
                    return nil
                }
                guard let img = Self.decodeDownsampled(data: data, maxPixelSize: maxPixelSize) else {
                    return nil
                }
                try? data.write(to: diskURL, options: .atomic)
                self.storeInMemory(img, key: key)
                return img
            } catch {
                return nil
            }
        }

        inFlight[key] = task
        lock.unlock()

        let result = await task.value

        lock.lock()
        inFlight.removeValue(forKey: key)
        lock.unlock()

        return result
    }

    private func storeInMemory(_ image: NSImage, key: String) {
        let cost = Int(image.size.width * image.size.height * 4)
        memoryCache.setObject(image, forKey: key as NSString, cost: max(cost, 1))
    }

    private static func decodeDownsampled(data: Data, maxPixelSize: Int) -> NSImage? {
        let cfData = data as CFData
        guard let src = CGImageSourceCreateWithData(cfData, nil) else {
            return NSImage(data: data)
        }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixelSize,
        ]
        if let cgImage = CGImageSourceCreateThumbnailAtIndex(src, 0, options as CFDictionary) {
            return NSImage(cgImage: cgImage, size: NSSize(width: cgImage.width, height: cgImage.height))
        }
        return NSImage(data: data)
    }
}

/// Drop-in cached replacement for SwiftUI `AsyncImage` that eliminates flicker and redundant re-fetches.
struct CachedPosterView<Fallback: View>: View {
    let url: URL?
    var maxPixelSize: Int = 480
    @ViewBuilder let fallback: () -> Fallback

    @State private var loadedImage: NSImage? = nil
    @State private var loadedURL: URL? = nil

    private var displayedImage: NSImage? {
        if loadedURL == url, let loadedImage { return loadedImage }
        if let url { return PosterCache.shared.cachedImage(for: url, maxPixelSize: maxPixelSize) }
        return nil
    }

    var body: some View {
        Group {
            if let img = displayedImage {
                Image(nsImage: img)
                    .resizable()
                    .scaledToFill()
            } else {
                fallback()
            }
        }
        .task(id: url) {
            guard let url else {
                loadedImage = nil
                loadedURL = nil
                return
            }
            if let cached = PosterCache.shared.cachedImage(for: url, maxPixelSize: maxPixelSize) {
                loadedImage = cached
                loadedURL = url
                return
            }
            let img = await PosterCache.shared.loadImage(for: url, maxPixelSize: maxPixelSize)
            if !Task.isCancelled {
                loadedImage = img
                loadedURL = url
            }
        }
    }
}
