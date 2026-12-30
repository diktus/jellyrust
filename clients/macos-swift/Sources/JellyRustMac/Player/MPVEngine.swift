import AppKit
import CLibMPV
import CoreFoundation
import CoreVideo
import Darwin
import Foundation
import Observation
import OpenGL
import OpenGL.GL3
import QuartzCore
import SwiftUI

struct MPVTrack: Identifiable, Hashable, Sendable {
    let id: Int
    let type: String
    let title: String?
    let lang: String?
    let codec: String?
    let isExternal: Bool
    let isDefault: Bool
    let isSelected: Bool
    let externalFilename: String?

    var displayName: String {
        var parts: [String] = []
        if let title, !title.trimmingCharacters(in: .whitespaces).isEmpty {
            parts.append(title.trimmingCharacters(in: .whitespaces))
        } else if let ext = externalFilename, !ext.isEmpty {
            parts.append(URL(fileURLWithPath: ext).lastPathComponent)
        } else {
            parts.append("Track \(id)")
        }

        if let lang, !lang.isEmpty, !parts[0].localizedCaseInsensitiveContains(lang) {
            parts.append(lang.uppercased())
        }
        if let codec, !codec.isEmpty {
            parts.append(codec.uppercased())
        }
        parts.append(isExternal ? "Eksternal" : "Embedded")
        return parts.joined(separator: " · ")
    }

    /// Extracts server subtitle ID from `/Videos/<item_id>/Subtitles/<sub_id>/Stream.vtt?...`
    var serverSubtitleId: String? {
        guard isExternal, let ext = externalFilename else { return nil }
        guard let markerRange = ext.range(of: "/Subtitles/") else { return nil }
        let after = ext[markerRange.upperBound...]
        guard let slashIdx = after.firstIndex(of: "/") else { return nil }
        let subId = String(after[..<slashIdx]).trimmingCharacters(in: .whitespacesAndNewlines)
        return subId.isEmpty ? nil : subId
    }
}

private struct RawMPVTrack: Decodable {
    let id: Int
    let type: String
    let title: String?
    let lang: String?
    let codec: String?
    let external: Bool?
    let `default`: Bool?
    let selected: Bool?
    let externalFilename: String?

    enum CodingKeys: String, CodingKey {
        case id, type, title, lang, codec, external, selected
        case `default` = "default"
        case externalFilename = "external-filename"
    }
}

struct MPVCodecStats: Sendable {
    var videoCodec: String?
    var audioCodec: String?
    var hwdecCurrent: String?
    var width: Int?
    var height: Int?
    var fps: Double?
    var videoBitrate: Int64?
    var audioChannels: Int?
    var fileFormat: String?
}

struct ServerSubtitleSpec: Sendable {
    let id: String
    let url: String
    let title: String
    let language: String
}

private struct PendingLoadRequest {
    let url: URL
    let headers: [String: String]
    let startPosition: Double
    let serverSubtitles: [ServerSubtitleSpec]
    let preferredSubtitle: String?
}

private func mpvGetProcAddress(
    _ ctx: UnsafeMutableRawPointer?,
    _ name: UnsafePointer<CChar>?
) -> UnsafeMutableRawPointer? {
    guard let name else { return nil }
    if let symbolName = CFStringCreateWithCString(
        kCFAllocatorDefault,
        name,
        CFStringBuiltInEncodings.ASCII.rawValue
    ),
       let bundle = CFBundleGetBundleWithIdentifier("com.apple.opengl" as CFString),
       let ptr = CFBundleGetFunctionPointerForName(bundle, symbolName) {
        return ptr
    }
    return dlsym(UnsafeMutableRawPointer(bitPattern: -2), name) // RTLD_DEFAULT
}

private func mpvRenderUpdateCallback(_ ctx: UnsafeMutableRawPointer?) {
    guard let ctx else { return }
    let engine = Unmanaged<MPVEngine>.fromOpaque(ctx).takeUnretainedValue()
    engine.scheduleFrameRedraw()
}

private func mpvWakeupCallback(_ ctx: UnsafeMutableRawPointer?) {
    guard let ctx else { return }
    let engine = Unmanaged<MPVEngine>.fromOpaque(ctx).takeUnretainedValue()
    engine.scheduleEventDrain()
}

/// Core Animation OpenGL layer rendering libmpv frames with Retina HiDPI & VideoToolbox hardware decode.
final class MPVOpenGLLayer: CAOpenGLLayer {
    weak var engine: MPVEngine?

    override init() {
        super.init()
        isAsynchronous = false
        needsDisplayOnBoundsChange = true
        isOpaque = true
        backgroundColor = NSColor.black.cgColor
    }

    override init(layer: Any) {
        super.init(layer: layer)
        if let other = layer as? MPVOpenGLLayer {
            engine = other.engine
        }
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
    }

    override func copyCGLPixelFormat(forDisplayMask mask: UInt32) -> CGLPixelFormatObj {
        let attrs: [CGLPixelFormatAttribute] = [
            kCGLPFAOpenGLProfile, CGLPixelFormatAttribute(kCGLOGLPVersion_3_2_Core.rawValue),
            kCGLPFAAccelerated,
            kCGLPFADoubleBuffer,
            kCGLPFAAllowOfflineRenderers,
            CGLPixelFormatAttribute(0),
        ]
        var pix: CGLPixelFormatObj?
        var npix: GLint = 0
        let err = CGLChoosePixelFormat(attrs, &pix, &npix)
        if err == kCGLNoError, let pix {
            return pix
        }

        let fallback: [CGLPixelFormatAttribute] = [
            kCGLPFAOpenGLProfile, CGLPixelFormatAttribute(kCGLOGLPVersion_3_2_Core.rawValue),
            kCGLPFADoubleBuffer,
            CGLPixelFormatAttribute(0),
        ]
        var fallbackPix: CGLPixelFormatObj?
        CGLChoosePixelFormat(fallback, &fallbackPix, &npix)
        return fallbackPix ?? super.copyCGLPixelFormat(forDisplayMask: mask)
    }

    override func copyCGLContext(forPixelFormat pf: CGLPixelFormatObj) -> CGLContextObj {
        var ctx: CGLContextObj?
        let err = CGLCreateContext(pf, nil, &ctx)
        guard err == kCGLNoError, let ctx else {
            return super.copyCGLContext(forPixelFormat: pf)
        }
        var swapInterval: GLint = 1
        CGLSetParameter(ctx, kCGLCPSwapInterval, &swapInterval)
        engine?.attachRenderContext(cglContext: ctx, layer: self)
        return ctx
    }

    override func canDraw(
        inCGLContext ctx: CGLContextObj,
        pixelFormat pf: CGLPixelFormatObj,
        forLayerTime t: CFTimeInterval,
        displayTime ts: UnsafePointer<CVTimeStamp>?
    ) -> Bool {
        // Always allow Core Animation to invoke draw() while active so renderCtx can initialize cleanly.
        guard let engine else { return false }
        return !engine.isShuttingDownFlag
    }

    override func draw(
        inCGLContext ctx: CGLContextObj,
        pixelFormat pf: CGLPixelFormatObj,
        forLayerTime t: CFTimeInterval,
        displayTime ts: UnsafePointer<CVTimeStamp>?
    ) {
        engine?.ensureRenderContextAndRender(
            cglContext: ctx,
            layer: self,
            bounds: bounds,
            scale: contentsScale
        )
        super.draw(inCGLContext: ctx, pixelFormat: pf, forLayerTime: t, displayTime: ts)
        engine?.reportSwap()
    }
}

final class MPVVideoNSView: NSView {
    weak var engine: MPVEngine?
    let glLayer: MPVOpenGLLayer
    var onSingleClick: (() -> Void)?
    var onDoubleClick: (() -> Void)?
    var onMouseMoved: (() -> Void)?
    private var trackingAreaRef: NSTrackingArea?

    /// AppKit layer-hosting view: assign `self.layer = glLayer` BEFORE setting `wantsLayer = true`.
    init(engine: MPVEngine) {
        self.engine = engine
        self.glLayer = MPVOpenGLLayer()
        self.glLayer.engine = engine
        super.init(frame: .zero)
        self.layer = glLayer
        self.wantsLayer = true
        self.layerContentsRedrawPolicy = .duringViewResize
        self.autoresizingMask = [.width, .height]
        engine.bindLayer(glLayer)
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        glLayer.engine = engine
        glLayer.contentsScale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2.0
        glLayer.frame = bounds
        engine?.bindLayer(glLayer)
        // Kick initial Core Animation display pass so copyCGLContext + mpv_render_context_create run immediately
        glLayer.setNeedsDisplay()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        glLayer.contentsScale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2.0
        glLayer.setNeedsDisplay()
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        glLayer.frame = bounds
        CATransaction.commit()
        glLayer.setNeedsDisplay()
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let old = trackingAreaRef {
            removeTrackingArea(old)
        }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseMoved, .activeInKeyWindow, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingAreaRef = area
    }

    var isPipMode: Bool = false
    private var didDragInPip: Bool = false

    override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        if abs(event.deltaX) > 0.1 || abs(event.deltaY) > 0.1 {
            onMouseMoved?()
        }
    }

    override func mouseDown(with event: NSEvent) {
        didDragInPip = false
        if event.clickCount == 2 {
            onDoubleClick?()
        } else if event.clickCount == 1 && !isPipMode {
            onSingleClick?()
        }
    }

    override func mouseDragged(with event: NSEvent) {
        if isPipMode {
            didDragInPip = true
            window?.performDrag(with: event)
        } else {
            super.mouseDragged(with: event)
        }
    }

    override func mouseUp(with event: NSEvent) {
        if isPipMode && !didDragInPip && event.clickCount == 1 {
            onSingleClick?()
        }
        didDragInPip = false
    }
}

struct MPVVideoView: NSViewRepresentable {
    let engine: MPVEngine
    var isPipMode: Bool = false
    var onSingleClick: () -> Void
    var onDoubleClick: () -> Void
    var onMouseMoved: () -> Void

    func makeNSView(context: Context) -> MPVVideoNSView {
        let view = MPVVideoNSView(engine: engine)
        view.isPipMode = isPipMode
        view.onSingleClick = onSingleClick
        view.onDoubleClick = onDoubleClick
        view.onMouseMoved = onMouseMoved
        return view
    }

    func updateNSView(_ nsView: MPVVideoNSView, context: Context) {
        nsView.engine = engine
        nsView.isPipMode = isPipMode
        nsView.onSingleClick = onSingleClick
        nsView.onDoubleClick = onDoubleClick
        nsView.onMouseMoved = onMouseMoved
        if nsView.glLayer.engine !== engine {
            nsView.glLayer.engine = engine
            engine.bindLayer(nsView.glLayer)
        }
        if !engine.hasRenderContext {
            nsView.glLayer.setNeedsDisplay()
        }
    }

    static func dismantleNSView(_ nsView: MPVVideoNSView, coordinator: ()) {
        nsView.glLayer.engine = nil
        nsView.engine = nil
    }
}

/// Native libmpv playback controller matching Jellyfin Media Player / Emby Desktop architecture.
@Observable
final class MPVEngine {
    // Observable UI state (mutated on MainActor)
    var isPaused: Bool = false
    var isBuffering: Bool = true
    var isLoaded: Bool = false
    var loadingDetail: String = "Menyiapkan pemutar libmpv..."
    var duration: Double = 0
    var position: Double = 0
    var volume: Double = 100
    var isMuted: Bool = false
    var speed: Double = 1.0
    var audioTracks: [MPVTrack] = []
    var subtitleTracks: [MPVTrack] = []
    var selectedAudioId: Int = 0
    var selectedSubtitleId: Int = 0
    var subtitleFontSize: Double = 44
    var subtitleDelay: Double = 0
    var codecStats = MPVCodecStats()
    var errorMessage: String? = nil
    var eofReached: Bool = false
    var statusToast: String? = nil

    // Internal libmpv handles
    private var mpv: OpaquePointer?
    private var renderCtx: OpaquePointer?
    private var cglContext: CGLContextObj?
    private weak var glLayer: MPVOpenGLLayer?

    private let renderLock = NSLock()
    private let redrawLock = NSLock()
    private let mpvQueue = DispatchQueue(label: "dev.jellyrust.mpv.events", qos: .userInitiated)
    private var isShuttingDown = false
    private var redrawScheduled = false
    private var pendingLoad: PendingLoadRequest? = nil
    private var pendingServerSubtitles: [ServerSubtitleSpec] = []
    private var serverSubtitlesAttached = false
    private var pendingPreferredSubtitle: String? = nil
    private var preferredSubtitleApplied = false

    var isShuttingDownFlag: Bool {
        renderLock.lock()
        defer { renderLock.unlock() }
        return isShuttingDown
    }

    var hasRenderContext: Bool {
        renderLock.lock()
        defer { renderLock.unlock() }
        return renderCtx != nil
    }

    init() {
        // libmpv requires LC_NUMERIC="C" (otherwise mpv_create fails on locales like id_ID)
        setlocale(LC_NUMERIC, "C")

        guard let handle = mpv_create() else {
            errorMessage = "Gagal menginisialisasi libmpv engine."
            return
        }
        mpv = handle

        setOption("vo", "libmpv")
        setOption("hwdec", "auto-safe")
        setOption("keep-open", "yes")
        setOption("osc", "no")
        setOption("osd-level", "1")
        setOption("ytdl", "no")
        setOption("cache", "yes")
        setOption("demuxer-max-bytes", "150MiB")
        setOption("demuxer-max-back-bytes", "50MiB")
        setOption("demuxer-readahead-secs", "20")
        setOption("network-timeout", "30")
        setOption("force-seekable", "yes")
        setOption("sub-auto", "no")
        setOption("sub-font-size", "44")
        setOption("sub-border-size", "2.5")
        setOption("sub-shadow-offset", "1")
        setOption("sub-color", "#FFFFFFFF")
        setOption("sub-border-color", "#CC000000")
        setOption("sub-margin-y", "36")
        setOption("audio-client-name", "JellyRust")
        setOption("terminal", "no")

        mpv_request_log_messages(handle, "warn")

        let initErr = mpv_initialize(handle)
        if initErr < 0 {
            let msg = String(cString: mpv_error_string(initErr))
            errorMessage = "Gagal memulai libmpv: \(msg)"
            mpv_terminate_destroy(handle)
            mpv = nil
            return
        }

        // CRITICAL: Register wakeup callback BEFORE observing properties AND drain initial queue once!
        // In libmpv, wakeup callback only fires on empty -> non-empty queue transitions.
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        mpv_set_wakeup_callback(handle, mpvWakeupCallback, selfPtr)

        // Observe playback & track properties
        mpv_observe_property(handle, 1, "pause", MPV_FORMAT_FLAG)
        mpv_observe_property(handle, 2, "paused-for-cache", MPV_FORMAT_FLAG)
        mpv_observe_property(handle, 3, "time-pos", MPV_FORMAT_DOUBLE)
        mpv_observe_property(handle, 4, "duration", MPV_FORMAT_DOUBLE)
        mpv_observe_property(handle, 5, "volume", MPV_FORMAT_DOUBLE)
        mpv_observe_property(handle, 6, "mute", MPV_FORMAT_FLAG)
        mpv_observe_property(handle, 7, "speed", MPV_FORMAT_DOUBLE)
        mpv_observe_property(handle, 8, "aid", MPV_FORMAT_STRING)
        mpv_observe_property(handle, 9, "sid", MPV_FORMAT_STRING)
        mpv_observe_property(handle, 10, "track-list/count", MPV_FORMAT_INT64)
        mpv_observe_property(handle, 11, "eof-reached", MPV_FORMAT_FLAG)
        mpv_observe_property(handle, 12, "core-idle", MPV_FORMAT_FLAG)

        scheduleEventDrain()
    }

    deinit {
        shutdown()
    }

    // MARK: - OpenGL Render Context Lifecycle

    func bindLayer(_ layer: MPVOpenGLLayer) {
        renderLock.lock()
        glLayer = layer
        renderLock.unlock()
    }

    func attachRenderContext(cglContext ctx: CGLContextObj, layer: MPVOpenGLLayer) {
        renderLock.lock()
        guard !isShuttingDown, let mpvHandle = mpv else {
            renderLock.unlock()
            return
        }
        glLayer = layer

        // Reuse if already attached to the exact same CGLContext
        if renderCtx != nil && cglContext == ctx {
            let deferred = pendingLoad
            pendingLoad = nil
            renderLock.unlock()
            if let deferred {
                executeLoad(deferred)
            }
            return
        }

        // Extract any previous render context to free it OUTSIDE renderLock
        let existingRC = renderCtx
        let existingCtx = cglContext
        renderCtx = nil
        cglContext = nil
        renderLock.unlock()

        if let existingRC {
            mpv_render_context_set_update_callback(existingRC, nil, nil)
            if let existingCtx {
                let prevCtx = CGLGetCurrentContext()
                _ = CGLLockContext(existingCtx)
                _ = CGLSetCurrentContext(existingCtx)
                mpv_render_context_free(existingRC)
                _ = CGLSetCurrentContext(prevCtx)
                _ = CGLUnlockContext(existingCtx)
                CGLReleaseContext(existingCtx)
            } else {
                mpv_render_context_free(existingRC)
            }
        } else if let existingCtx {
            CGLReleaseContext(existingCtx)
        }

        // Create libmpv OpenGL render context OUTSIDE renderLock to prevent lock inversion
        let prevCtx = CGLGetCurrentContext()
        _ = CGLLockContext(ctx)
        _ = CGLSetCurrentContext(ctx)

        var rc: OpaquePointer?
        let status: CInt = "opengl".withCString { apiTypePtr in
            var initParams = mpv_opengl_init_params()
            initParams.get_proc_address = mpvGetProcAddress
            initParams.get_proc_address_ctx = nil
            return withUnsafeMutablePointer(to: &initParams) { initPtr in
                var params: [mpv_render_param] = [
                    mpv_render_param(
                        type: MPV_RENDER_PARAM_API_TYPE,
                        data: UnsafeMutableRawPointer(mutating: apiTypePtr)
                    ),
                    mpv_render_param(
                        type: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                        data: initPtr
                    ),
                    mpv_render_param(type: MPV_RENDER_PARAM_INVALID, data: nil),
                ]
                return mpv_render_context_create(&rc, mpvHandle, &params)
            }
        }

        _ = CGLSetCurrentContext(prevCtx)
        _ = CGLUnlockContext(ctx)

        guard status >= 0, let newRC = rc else {
            let msg = String(cString: mpv_error_string(status))
            Task { @MainActor [weak self] in
                self?.errorMessage = "Gagal membuat OpenGL render context libmpv: \(msg)"
            }
            return
        }

        renderLock.lock()
        if isShuttingDown {
            renderLock.unlock()
            let savedCtx = CGLGetCurrentContext()
            _ = CGLLockContext(ctx)
            _ = CGLSetCurrentContext(ctx)
            mpv_render_context_free(newRC)
            _ = CGLSetCurrentContext(savedCtx)
            _ = CGLUnlockContext(ctx)
            return
        }

        _ = CGLRetainContext(ctx)
        cglContext = ctx
        renderCtx = newRC
        glLayer = layer
        let deferred = pendingLoad
        pendingLoad = nil
        renderLock.unlock()

        // CRITICAL: Register update callback AFTER releasing renderLock.
        // libmpv can invoke mpvRenderUpdateCallback synchronously on this thread.
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        mpv_render_context_set_update_callback(newRC, mpvRenderUpdateCallback, selfPtr)

        if let deferred {
            executeLoad(deferred)
        }
    }

    func ensureRenderContextAndRender(
        cglContext ctx: CGLContextObj,
        layer: MPVOpenGLLayer,
        bounds: CGRect,
        scale: CGFloat
    ) {
        renderLock.lock()
        let needsAttach = !isShuttingDown && (renderCtx == nil || cglContext != ctx)
        renderLock.unlock()

        if needsAttach {
            attachRenderContext(cglContext: ctx, layer: layer)
        }

        renderLock.lock()
        guard !isShuttingDown, let rc = renderCtx else {
            renderLock.unlock()
            glClearColor(0, 0, 0, 1)
            glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
            return
        }
        renderLock.unlock()

        _ = CGLLockContext(ctx)
        _ = CGLSetCurrentContext(ctx)
        _ = mpv_render_context_update(rc)

        var drawFbo: GLint = 0
        glGetIntegerv(GLenum(GL_DRAW_FRAMEBUFFER_BINDING), &drawFbo)

        var viewport: [GLint] = [0, 0, 0, 0]
        glGetIntegerv(GLenum(GL_VIEWPORT), &viewport)

        let pixelW = viewport[2] > 0 ? viewport[2] : GLint(max(1, bounds.width * max(1, scale)))
        let pixelH = viewport[3] > 0 ? viewport[3] : GLint(max(1, bounds.height * max(1, scale)))

        var fbo = mpv_opengl_fbo()
        fbo.fbo = drawFbo
        fbo.w = pixelW
        fbo.h = pixelH
        fbo.internal_format = 0

        var flipY: CInt = 1
        var blockForTargetTime: CInt = 0
        withUnsafeMutablePointer(to: &fbo) { fboPtr in
            withUnsafeMutablePointer(to: &flipY) { flipPtr in
                withUnsafeMutablePointer(to: &blockForTargetTime) { blockPtr in
                    var params: [mpv_render_param] = [
                        mpv_render_param(type: MPV_RENDER_PARAM_OPENGL_FBO, data: fboPtr),
                        mpv_render_param(type: MPV_RENDER_PARAM_FLIP_Y, data: flipPtr),
                        mpv_render_param(type: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, data: blockPtr),
                        mpv_render_param(type: MPV_RENDER_PARAM_INVALID, data: nil),
                    ]
                    mpv_render_context_render(rc, &params)
                }
            }
        }
        _ = CGLUnlockContext(ctx)
    }

    func reportSwap() {
        renderLock.lock()
        let rc = isShuttingDown ? nil : renderCtx
        renderLock.unlock()
        if let rc {
            mpv_render_context_report_swap(rc)
        }
    }

    /// Invoked from libmpv's update callback on arbitrary threads while libmpv holds internal locks.
    /// Must NEVER acquire `renderLock` or call any libmpv API directly.
    fileprivate func scheduleFrameRedraw() {
        redrawLock.lock()
        if redrawScheduled {
            redrawLock.unlock()
            return
        }
        redrawScheduled = true
        redrawLock.unlock()

        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.redrawLock.lock()
            self.redrawScheduled = false
            self.redrawLock.unlock()

            self.renderLock.lock()
            let layer = self.glLayer
            let active = !self.isShuttingDown && self.renderCtx != nil
            self.renderLock.unlock()

            if active {
                layer?.setNeedsDisplay()
            }
        }
    }

    // MARK: - Playback Control API

    func loadStream(
        url: URL,
        headers: [String: String],
        startPosition: Double,
        serverSubtitles: [ServerSubtitleSpec],
        preferredSubtitle: String? = nil
    ) {
        let req = PendingLoadRequest(
            url: url,
            headers: headers,
            startPosition: startPosition,
            serverSubtitles: serverSubtitles,
            preferredSubtitle: preferredSubtitle
        )

        Task { @MainActor in
            self.errorMessage = nil
            self.isBuffering = true
            self.isLoaded = false
            self.loadingDetail = "Menghubungkan ke server Direct Play..."
            self.eofReached = false
            self.audioTracks = []
            self.subtitleTracks = []
            self.selectedAudioId = 0
            self.selectedSubtitleId = 0
            self.codecStats = MPVCodecStats()
        }

        renderLock.lock()
        let contextReady = renderCtx != nil
        if !contextReady {
            pendingLoad = req
            let layer = glLayer
            renderLock.unlock()
            DispatchQueue.main.async {
                layer?.setNeedsDisplay()
            }
            // Safety fallback: even if CAOpenGLLayer delays draw, kick off loading after 250ms
            mpvQueue.asyncAfter(deadline: .now() + 0.25) { [weak self] in
                guard let self else { return }
                self.renderLock.lock()
                let stillPending = self.pendingLoad
                self.pendingLoad = nil
                self.renderLock.unlock()
                if let stillPending {
                    self.executeLoad(stillPending)
                }
            }
            return
        }
        renderLock.unlock()

        executeLoad(req)
    }

    private func executeLoad(_ req: PendingLoadRequest) {
        mpvQueue.async { [weak self] in
            guard let self, let handle = self.activeMpvHandle() else { return }

            self.pendingServerSubtitles = req.serverSubtitles
            self.serverSubtitlesAttached = false
            self.pendingPreferredSubtitle = req.preferredSubtitle
            self.preferredSubtitleApplied = false

            if req.startPosition > 1.0 {
                mpv_set_property_string(handle, "start", String(format: "%.2f", req.startPosition))
            } else {
                mpv_set_property_string(handle, "start", "none")
            }

            // Apply per-stream HTTP headers (Referer, User-Agent, Origin, etc.) for IPTV & authenticated streams
            let refHeader = req.headers["Referer"] ?? req.headers["referer"] ?? ""
            mpv_set_property_string(handle, "referrer", refHeader)
            let uaHeader = req.headers["User-Agent"] ?? req.headers["user-agent"]
                ?? "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
            mpv_set_property_string(handle, "user-agent", uaHeader)
            let extraHeaderFields = req.headers
                .filter { key, _ in
                    let k = key.lowercased()
                    return k != "referer" && k != "user-agent"
                }
                .map { "\($0.key): \($0.value)" }
                .joined(separator: ",")
            mpv_set_property_string(handle, "http-header-fields", extraHeaderFields)

            print("[libmpv] loadfile -> \(req.url.path)")
            Task { @MainActor [weak self] in
                self?.loadingDetail = "Membuka stream media..."
            }
            self.commandNow(handle, ["loadfile", req.url.absoluteString, "replace"])
            var flag: CInt = 0
            _ = mpv_set_property(handle, "pause", MPV_FORMAT_FLAG, &flag)
            self.drainEvents()
        }
    }

    func togglePlayPause() {
        if eofReached {
            seek(to: 0)
            setFlagProperty("pause", false)
        } else {
            setFlagProperty("pause", !isPaused)
        }
    }

    func setPaused(_ paused: Bool) {
        setFlagProperty("pause", paused)
    }

    func seek(to seconds: Double) {
        let clamped = max(0, duration > 0 ? min(seconds, duration) : seconds)
        command(["seek", String(format: "%.3f", clamped), "absolute"])
    }

    func seekRelative(_ deltaSeconds: Double) {
        command(["seek", String(format: "%.2f", deltaSeconds), "relative"])
    }

    func setVolume(_ value: Double) {
        let clamped = max(0, min(150, value))
        setDoubleProperty("volume", clamped)
    }

    func toggleMute() {
        setFlagProperty("mute", !isMuted)
    }

    func setSpeed(_ value: Double) {
        let clamped = max(0.25, min(3.0, value))
        setDoubleProperty("speed", clamped)
    }

    func selectAudio(id: Int) {
        setStringProperty("aid", id > 0 ? String(id) : "no")
        mpvQueue.asyncAfter(deadline: .now() + 0.15) { [weak self] in
            self?.refreshTracksAndCodecs()
        }
    }

    /// Computes a server-portable preference key (`ext:<sub_id>`, `emb:<ordinal>`, or `off`) for a track.
    func preferenceKey(for track: MPVTrack?) -> String? {
        guard let track else { return "off" }
        if let subId = track.serverSubtitleId {
            return "ext:\(subId)"
        }
        if !track.isExternal {
            let embedded = subtitleTracks.filter { !$0.isExternal }
            if let idx = embedded.firstIndex(where: { $0.id == track.id }) {
                return "emb:\(idx + 1)"
            }
        }
        return nil
    }

    func selectSubtitle(id: Int?) {
        mpvQueue.async { [weak self] in
            self?.preferredSubtitleApplied = true
        }
        if let id, id > 0 {
            setStringProperty("sid", String(id))
            setFlagProperty("sub-visibility", true)
        } else {
            setStringProperty("sid", "no")
        }
        mpvQueue.asyncAfter(deadline: .now() + 0.15) { [weak self] in
            self?.refreshTracksAndCodecs()
        }
    }

    /// Cycles subtitle track and returns the newly selected track (`nil` if turned off).
    @discardableResult
    func cycleSubtitle() -> MPVTrack? {
        guard !subtitleTracks.isEmpty else { return nil }
        let target: MPVTrack?
        if selectedSubtitleId == 0 {
            target = subtitleTracks.first
        } else if let idx = subtitleTracks.firstIndex(where: { $0.id == selectedSubtitleId }) {
            let nextIdx = idx + 1
            target = nextIdx < subtitleTracks.count ? subtitleTracks[nextIdx] : nil
        } else {
            target = subtitleTracks.first
        }
        selectSubtitle(id: target?.id)
        return target
    }

    /// Loads an external local .srt / .vtt / .ass / .ssa subtitle file and immediately activates it.
    func addLocalSubtitle(fileURL: URL) {
        mpvQueue.async { [weak self] in
            self?.preferredSubtitleApplied = true
        }
        let title = fileURL.lastPathComponent
        command(["sub-add", fileURL.path, "select", title])
        setFlagProperty("sub-visibility", true)
        showToast("Subtitle dimuat: \(title)")
        mpvQueue.asyncAfter(deadline: .now() + 0.25) { [weak self] in
            self?.refreshTracksAndCodecs()
        }
    }

    func setSubtitleFontSize(_ size: Double) {
        let clamped = max(24, min(78, size))
        setDoubleProperty("sub-font-size", clamped)
        Task { @MainActor in
            self.subtitleFontSize = clamped
        }
        showToast("Ukuran Subtitle: \(Int(clamped)) pt")
    }

    func adjustSubtitleDelay(_ delta: Double) {
        let next = ((subtitleDelay + delta) * 10).rounded() / 10
        setDoubleProperty("sub-delay", next)
        Task { @MainActor in
            self.subtitleDelay = next
        }
        showToast(String(format: "Delay Subtitle: %+.1f dtk", next))
    }

    func resetSubtitleDelay() {
        setDoubleProperty("sub-delay", 0)
        Task { @MainActor in
            self.subtitleDelay = 0
        }
        showToast("Delay Subtitle: 0.0 dtk")
    }

    func shutdown() {
        renderLock.lock()
        if isShuttingDown {
            renderLock.unlock()
            return
        }
        isShuttingDown = true
        pendingLoad = nil

        let rc = renderCtx
        renderCtx = nil
        let ctx = cglContext
        cglContext = nil
        glLayer = nil
        let mpvHandle = mpv
        mpv = nil
        renderLock.unlock()

        if let mpvHandle {
            mpv_set_wakeup_callback(mpvHandle, nil, nil)
        }

        if let rc {
            mpv_render_context_set_update_callback(rc, nil, nil)
            if let ctx {
                let prevCtx = CGLGetCurrentContext()
                _ = CGLLockContext(ctx)
                _ = CGLSetCurrentContext(ctx)
                mpv_render_context_free(rc)
                _ = CGLSetCurrentContext(prevCtx)
                _ = CGLUnlockContext(ctx)
                CGLReleaseContext(ctx)
            } else {
                mpv_render_context_free(rc)
            }
        } else if let ctx {
            CGLReleaseContext(ctx)
        }

        if let mpvHandle {
            mpvQueue.async {
                mpv_terminate_destroy(mpvHandle)
            }
        }
    }

    // MARK: - Event Loop & Property Handling

    fileprivate func scheduleEventDrain() {
        mpvQueue.async { [weak self] in
            self?.drainEvents()
        }
    }

    private func drainEvents() {
        while true {
            renderLock.lock()
            let shuttingDown = isShuttingDown
            let handle = mpv
            renderLock.unlock()

            guard !shuttingDown, let handle else { return }
            guard let eventPtr = mpv_wait_event(handle, 0) else { return }
            let event = eventPtr.pointee

            switch event.event_id {
            case MPV_EVENT_NONE:
                return
            case MPV_EVENT_SHUTDOWN:
                return
            case MPV_EVENT_START_FILE:
                print("[libmpv] START_FILE")
                Task { @MainActor [weak self] in
                    self?.loadingDetail = "Membaca header & index video..."
                }
            case MPV_EVENT_LOG_MESSAGE:
                if let logPtr = event.data?.assumingMemoryBound(to: mpv_event_log_message.self) {
                    let log = logPtr.pointee
                    if let prefix = log.prefix, let text = log.text {
                        let lvl = log.level.map { String(cString: $0) } ?? ""
                        let line = "[\(String(cString: prefix))] \(String(cString: text))".trimmingCharacters(in: .whitespacesAndNewlines)
                        print("[libmpv:\(lvl)] \(line)")
                        if lvl == "error" || lvl == "fatal" {
                            Task { @MainActor [weak self] in
                                self?.loadingDetail = line
                            }
                        }
                    }
                }
            case MPV_EVENT_FILE_LOADED:
                print("[libmpv] FILE_LOADED")
                handleFileLoaded()
            case MPV_EVENT_PLAYBACK_RESTART:
                Task { @MainActor [weak self] in
                    self?.isBuffering = false
                }
                scheduleFrameRedraw()
                refreshTracksAndCodecs()
            case MPV_EVENT_END_FILE:
                if let endPtr = event.data?.assumingMemoryBound(to: mpv_event_end_file.self) {
                    let end = endPtr.pointee
                    if end.reason == MPV_END_FILE_REASON_ERROR {
                        let msg = String(cString: mpv_error_string(end.error))
                        Task { @MainActor [weak self] in
                            self?.isBuffering = false
                            self?.errorMessage = "Gagal memutar stream: \(msg)"
                        }
                    } else if end.reason == MPV_END_FILE_REASON_EOF {
                        Task { @MainActor [weak self] in
                            self?.eofReached = true
                            self?.isBuffering = false
                        }
                    }
                }
            case MPV_EVENT_PROPERTY_CHANGE:
                if let propPtr = event.data?.assumingMemoryBound(to: mpv_event_property.self) {
                    handlePropertyChange(propPtr.pointee)
                }
            default:
                break
            }
        }
    }

    private func handleFileLoaded() {
        Task { @MainActor [weak self] in
            self?.isLoaded = true
            self?.isBuffering = false
            self?.errorMessage = nil
        }

        // Attach external server subtitles (Google Drive / uploaded / sidecar .srt -> .vtt)
        if !serverSubtitlesAttached && !pendingServerSubtitles.isEmpty {
            serverSubtitlesAttached = true
            let pref = pendingPreferredSubtitle
            for sub in pendingServerSubtitles {
                let label = sub.title.isEmpty ? sub.language.uppercased() : sub.title
                let flag: String
                if pref == "ext:\(sub.id)" {
                    flag = "select"
                } else if pref != nil {
                    // Explicit preference exists for another track (or "off") — attach without stealing focus.
                    flag = "cached"
                } else {
                    flag = "auto"
                }

                if sub.language.isEmpty {
                    command(["sub-add", sub.url, flag, label])
                } else {
                    command(["sub-add", sub.url, flag, label, sub.language])
                }
            }
        }

        if pendingPreferredSubtitle == "off" {
            setStringProperty("sid", "no")
            preferredSubtitleApplied = true
        }

        scheduleFrameRedraw()
        refreshTracksAndCodecs()
        mpvQueue.asyncAfter(deadline: .now() + 0.6) { [weak self] in
            self?.refreshTracksAndCodecs()
        }
        mpvQueue.asyncAfter(deadline: .now() + 1.5) { [weak self] in
            self?.refreshTracksAndCodecs()
        }
    }

    private func handlePropertyChange(_ prop: mpv_event_property) {
        guard let rawName = prop.name else { return }
        let name = String(cString: rawName)
        switch name {
        case "pause":
            if prop.format == MPV_FORMAT_FLAG,
               let val = prop.data?.assumingMemoryBound(to: CInt.self).pointee {
                let paused = val != 0
                Task { @MainActor [weak self] in self?.isPaused = paused }
            }
        case "paused-for-cache":
            if prop.format == MPV_FORMAT_FLAG,
               let val = prop.data?.assumingMemoryBound(to: CInt.self).pointee {
                let buffering = val != 0
                Task { @MainActor [weak self] in self?.isBuffering = buffering }
            }
        case "core-idle":
            if prop.format == MPV_FORMAT_FLAG,
               let val = prop.data?.assumingMemoryBound(to: CInt.self).pointee,
               val == 0 {
                Task { @MainActor [weak self] in self?.isBuffering = false }
            }
        case "time-pos":
            if prop.format == MPV_FORMAT_DOUBLE,
               let val = prop.data?.assumingMemoryBound(to: Double.self).pointee,
               val.isFinite {
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    self.position = val
                    if val > 0 && self.isBuffering {
                        self.isBuffering = false
                    }
                }
            }
        case "duration":
            if prop.format == MPV_FORMAT_DOUBLE,
               let val = prop.data?.assumingMemoryBound(to: Double.self).pointee,
               val.isFinite {
                Task { @MainActor [weak self] in self?.duration = val }
            }
        case "volume":
            if prop.format == MPV_FORMAT_DOUBLE,
               let val = prop.data?.assumingMemoryBound(to: Double.self).pointee,
               val.isFinite {
                Task { @MainActor [weak self] in self?.volume = val }
            }
        case "mute":
            if prop.format == MPV_FORMAT_FLAG,
               let val = prop.data?.assumingMemoryBound(to: CInt.self).pointee {
                let muted = val != 0
                Task { @MainActor [weak self] in self?.isMuted = muted }
            }
        case "speed":
            if prop.format == MPV_FORMAT_DOUBLE,
               let val = prop.data?.assumingMemoryBound(to: Double.self).pointee,
               val.isFinite {
                Task { @MainActor [weak self] in self?.speed = val }
            }
        case "aid":
            if prop.format == MPV_FORMAT_STRING,
               let cPtr = prop.data?.assumingMemoryBound(to: UnsafeMutablePointer<CChar>?.self).pointee {
                let aid = Int(String(cString: cPtr)) ?? 0
                Task { @MainActor [weak self] in self?.selectedAudioId = aid }
            }
        case "sid":
            if prop.format == MPV_FORMAT_STRING,
               let cPtr = prop.data?.assumingMemoryBound(to: UnsafeMutablePointer<CChar>?.self).pointee {
                let sid = Int(String(cString: cPtr)) ?? 0
                Task { @MainActor [weak self] in self?.selectedSubtitleId = sid }
            }
        case "track-list/count":
            refreshTracksAndCodecs()
        case "eof-reached":
            if prop.format == MPV_FORMAT_FLAG,
               let val = prop.data?.assumingMemoryBound(to: CInt.self).pointee {
                let eof = val != 0
                Task { @MainActor [weak self] in self?.eofReached = eof }
            }
        default:
            break
        }
    }

    private func refreshTracksAndCodecs() {
        renderLock.lock()
        let active = !isShuttingDown && mpv != nil
        renderLock.unlock()
        guard active else { return }

        var parsedAudio: [MPVTrack] = []
        var parsedSubs: [MPVTrack] = []
        var activeAid = 0
        var activeSid = 0

        if let jsonStr = getStringProperty("track-list"),
           let data = jsonStr.data(using: .utf8),
           let rawTracks = try? JSONDecoder().decode([RawMPVTrack].self, from: data) {
            for t in rawTracks {
                let track = MPVTrack(
                    id: t.id,
                    type: t.type,
                    title: t.title,
                    lang: t.lang,
                    codec: t.codec,
                    isExternal: t.external ?? false,
                    isDefault: t.default ?? false,
                    isSelected: t.selected ?? false,
                    externalFilename: t.externalFilename
                )
                if t.type == "audio" {
                    parsedAudio.append(track)
                    if track.isSelected { activeAid = track.id }
                } else if t.type == "sub" {
                    parsedSubs.append(track)
                    if track.isSelected { activeSid = track.id }
                }
            }
        }

        // Enforce saved default subtitle preference as soon as the matching track is present.
        if !preferredSubtitleApplied, let pref = pendingPreferredSubtitle, !pref.isEmpty {
            if pref == "off" {
                preferredSubtitleApplied = true
                if activeSid != 0 {
                    setStringProperty("sid", "no")
                    activeSid = 0
                }
            } else if pref.hasPrefix("ext:") {
                let targetSubId = String(pref.dropFirst(4))
                if let match = parsedSubs.first(where: { $0.serverSubtitleId == targetSubId }) {
                    preferredSubtitleApplied = true
                    if activeSid != match.id {
                        setStringProperty("sid", String(match.id))
                        setFlagProperty("sub-visibility", true)
                        activeSid = match.id
                    }
                }
            } else if pref.hasPrefix("emb:"), let ordinal = Int(pref.dropFirst(4)), ordinal >= 1 {
                let embedded = parsedSubs.filter { !$0.isExternal }
                if ordinal <= embedded.count {
                    let match = embedded[ordinal - 1]
                    preferredSubtitleApplied = true
                    if activeSid != match.id {
                        setStringProperty("sid", String(match.id))
                        setFlagProperty("sub-visibility", true)
                        activeSid = match.id
                    }
                }
            }
        }

        var stats = MPVCodecStats()
        stats.videoCodec = getStringProperty("video-codec-name") ?? getStringProperty("video-format")
        stats.audioCodec = getStringProperty("audio-codec-name")
        stats.hwdecCurrent = getStringProperty("hwdec-current")
        stats.width = getIntProperty("video-params/w")
        stats.height = getIntProperty("video-params/h")
        stats.fps = getDoubleProperty("container-fps") ?? getDoubleProperty("estimated-vf-fps")
        if let br = getDoubleProperty("video-bitrate"), br > 0 {
            stats.videoBitrate = Int64(br)
        }
        stats.audioChannels = getIntProperty("audio-params/channel-count")
        stats.fileFormat = getStringProperty("file-format")

        let finalAudio = parsedAudio
        let finalSubs = parsedSubs
        let finalAid = activeAid
        let finalSid = activeSid
        let finalStats = stats

        Task { @MainActor [weak self] in
            guard let self else { return }
            self.audioTracks = finalAudio
            self.subtitleTracks = finalSubs
            self.selectedAudioId = finalAid
            self.selectedSubtitleId = finalSid
            self.codecStats = finalStats
        }
    }

    func showToast(_ message: String) {
        Task { @MainActor [weak self] in
            self?.statusToast = message
            try? await Task.sleep(for: .seconds(2.4))
            if self?.statusToast == message {
                self?.statusToast = nil
            }
        }
    }

    // MARK: - Low-level libmpv C Interop Helpers

    private func activeMpvHandle() -> OpaquePointer? {
        renderLock.lock()
        defer { renderLock.unlock() }
        return isShuttingDown ? nil : mpv
    }

    private func setOption(_ name: String, _ value: String) {
        guard let mpv else { return }
        _ = mpv_set_option_string(mpv, name, value)
    }

    private func setStringProperty(_ name: String, _ value: String) {
        mpvQueue.async { [weak self] in
            guard let handle = self?.activeMpvHandle() else { return }
            _ = mpv_set_property_string(handle, name, value)
        }
    }

    private func setFlagProperty(_ name: String, _ value: Bool) {
        mpvQueue.async { [weak self] in
            guard let handle = self?.activeMpvHandle() else { return }
            var flag: CInt = value ? 1 : 0
            _ = mpv_set_property(handle, name, MPV_FORMAT_FLAG, &flag)
        }
    }

    private func setDoubleProperty(_ name: String, _ value: Double) {
        mpvQueue.async { [weak self] in
            guard let handle = self?.activeMpvHandle() else { return }
            var d = value
            _ = mpv_set_property(handle, name, MPV_FORMAT_DOUBLE, &d)
        }
    }

    private func getStringProperty(_ name: String) -> String? {
        guard let handle = activeMpvHandle() else { return nil }
        guard let cStr = mpv_get_property_string(handle, name) else { return nil }
        defer { mpv_free(cStr) }
        return String(cString: cStr)
    }

    private func getIntProperty(_ name: String) -> Int? {
        guard let handle = activeMpvHandle() else { return nil }
        var val: Int64 = 0
        let err = mpv_get_property(handle, name, MPV_FORMAT_INT64, &val)
        return err >= 0 ? Int(val) : nil
    }

    private func getDoubleProperty(_ name: String) -> Double? {
        guard let handle = activeMpvHandle() else { return nil }
        var val: Double = 0
        let err = mpv_get_property(handle, name, MPV_FORMAT_DOUBLE, &val)
        return (err >= 0 && val.isFinite) ? val : nil
    }

    private func command(_ args: [String]) {
        mpvQueue.async { [weak self] in
            guard let self, let handle = self.activeMpvHandle() else { return }
            self.commandNow(handle, args)
        }
    }

    private func commandNow(_ handle: OpaquePointer, _ args: [String]) {
        var cStrings: [UnsafeMutablePointer<CChar>?] = args.map { strdup($0) }
        cStrings.append(nil)
        defer {
            for ptr in cStrings {
                if let ptr { free(ptr) }
            }
        }
        var constPtrs: [UnsafePointer<CChar>?] = cStrings.map { $0.map { UnsafePointer($0) } }
        _ = constPtrs.withUnsafeMutableBufferPointer { buf in
            mpv_command_async(handle, 0, buf.baseAddress)
        }
    }
}
