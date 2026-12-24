import SwiftUI

/// OLED Cinema palette & formatting utilities matched 1:1 with Android v0.2 & WebUI Player.
enum CinemaColors {
    static let canvas = Color(red: 0x08 / 255.0, green: 0x0A / 255.0, blue: 0x0F / 255.0)
    static let sidebar = Color(red: 0x0E / 255.0, green: 0x11 / 255.0, blue: 0x18 / 255.0)
    static let surface = Color(red: 0x12 / 255.0, green: 0x16 / 255.0, blue: 0x1F / 255.0)
    static let card = Color(red: 0x15 / 255.0, green: 0x1A / 255.0, blue: 0x24 / 255.0)
    static let elevated = Color(red: 0x1A / 255.0, green: 0x20 / 255.0, blue: 0x2D / 255.0)
    static let border = Color.white.opacity(0.12)
    static let accentCyan = Color(red: 0x00 / 255.0, green: 0xA4 / 255.0, blue: 0xDC / 255.0)
    static let accentCyanBright = Color(red: 0x28 / 255.0, green: 0xBD / 255.0, blue: 0xF0 / 255.0)
    static let watchedGreen = Color(red: 0x38 / 255.0, green: 0xC9 / 255.0, blue: 0x7A / 255.0)
    static let textPrimary = Color(red: 0xF5 / 255.0, green: 0xF7 / 255.0, blue: 0xFA / 255.0)
    static let textSecondary = Color(red: 0xA6 / 255.0, green: 0xB1 / 255.0, blue: 0xC2 / 255.0)
    static let textMuted = Color(red: 0x6F / 255.0, green: 0x7C / 255.0, blue: 0x91 / 255.0)
    static let playWhiteInk = Color(red: 0x0A / 255.0, green: 0x0D / 255.0, blue: 0x12 / 255.0)
}

enum CinemaFormat {
    static func resolutionTag(width: Int?, height: Int?) -> String {
        guard let h = height, h > 0 else { return "" }
        if h >= 2000 || (width ?? 0) >= 3800 { return "4K" }
        if h >= 1000 { return "1080p" }
        if h >= 700 { return "720p" }
        return "\(h)p"
    }

    static func resolutionDetail(width: Int?, height: Int?, fps: Float? = nil) -> String {
        let tag = resolutionTag(width: width, height: height)
        var out: String
        if let w = width, let h = height, w > 0, h > 0 {
            out = tag.isEmpty ? "\(w)×\(h)" : "\(w)×\(h) (\(tag))"
        } else if !tag.isEmpty {
            out = tag
        } else {
            out = "Otomatis"
        }
        if let fps, fps > 1 {
            out += String(format: " · %.2f fps", fps)
        }
        return out
    }

    static func prettyCodec(_ raw: String?) -> String? {
        guard let s = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !s.isEmpty else {
            return nil
        }
        let l = s.lowercased()
        if l == "hevc" || l == "hvc1" || l == "hev1" { return "HEVC (H.265)" }
        if l.hasPrefix("hevc ") { return "HEVC (H.265) " + s.dropFirst(5) }
        if l == "h264" || l == "avc1" { return "H.264 (AVC)" }
        if l.hasPrefix("h264 ") { return "H.264 (AVC) " + s.dropFirst(5) }
        if l == "av1" || l == "av01" { return "AV1" }
        if l == "vp9" || l == "vp09" { return "VP9" }
        if l == "eac3" || l == "ec-3" { return "EAC3 (DD+)" }
        if l.hasPrefix("eac3 ") { return "EAC3 (DD+) " + s.dropFirst(5) }
        if l == "ac3" || l == "ac-3" { return "AC3 (Dolby)" }
        if l.hasPrefix("ac3 ") { return "AC3 (Dolby) " + s.dropFirst(4) }
        return s.uppercased()
    }

    static func bitrate(_ bps: Int64?) -> String {
        guard let bps, bps > 0 else { return "" }
        if bps >= 1_000_000 {
            return String(format: "%.1f Mbps", Double(bps) / 1_000_000.0)
        }
        return "\(bps / 1000) kbps"
    }

    static func bytes(_ value: Int64) -> String {
        guard value > 0 else { return "" }
        let units = ["B", "KB", "MB", "GB", "TB"]
        var v = Double(value)
        var idx = 0
        while v >= 1024 && idx < units.count - 1 {
            v /= 1024
            idx += 1
        }
        return (v >= 10 || idx < 2) ? String(format: "%.0f %@", v, units[idx]) : String(format: "%.1f %@", v, units[idx])
    }

    static func duration(_ secs: Double?) -> String {
        guard let secs, secs.isFinite, secs > 0 else { return "" }
        let total = Int(secs)
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        if h > 0 { return "\(h)j \(m)m" }
        if m > 0 { return "\(m)m" }
        return "\(s) dtk"
    }

    static func clock(_ secs: Double) -> String {
        let total = max(0, Int(secs))
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%d:%02d", m, s)
    }

    static func fallbackGradient(for title: String) -> [Color] {
        let palettes: [[Color]] = [
            [Color(red: 0.08, green: 0.22, blue: 0.34), Color(red: 0.05, green: 0.07, blue: 0.12)],
            [Color(red: 0.22, green: 0.12, blue: 0.32), Color(red: 0.06, green: 0.07, blue: 0.13)],
            [Color(red: 0.09, green: 0.27, blue: 0.24), Color(red: 0.05, green: 0.08, blue: 0.12)],
            [Color(red: 0.30, green: 0.14, blue: 0.18), Color(red: 0.07, green: 0.07, blue: 0.12)],
        ]
        let hash = abs(title.hashValue)
        return palettes[hash % palettes.count]
    }
}

struct TechBadgeView: View {
    let text: String
    var accent: Bool = false
    var watched: Bool = false

    var body: some View {
        Text(text)
            .font(.system(size: 11, weight: .bold))
            .foregroundStyle(
                watched ? CinemaColors.watchedGreen :
                accent ? CinemaColors.accentCyanBright :
                CinemaColors.textPrimary
            )
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(
                watched ? CinemaColors.watchedGreen.opacity(0.18) :
                accent ? CinemaColors.accentCyan.opacity(0.20) :
                Color.white.opacity(0.10),
                in: RoundedRectangle(cornerRadius: 6)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6)
                    .strokeBorder(
                        watched ? CinemaColors.watchedGreen.opacity(0.45) :
                        accent ? CinemaColors.accentCyan.opacity(0.45) :
                        CinemaColors.border,
                        lineWidth: 1
                    )
            )
    }
}
