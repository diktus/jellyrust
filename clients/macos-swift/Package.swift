// swift-tools-version: 5.10
import Foundation
import PackageDescription

let fm = FileManager.default

let candidateIncludeDirs = [
    "/opt/homebrew/include",
    "/opt/homebrew/opt/mpv/include",
    "/usr/local/include",
    "/usr/local/opt/mpv/include",
].filter { fm.fileExists(atPath: $0) }

let candidateLibDirs = [
    "/opt/homebrew/lib",
    "/opt/homebrew/opt/mpv/lib",
    "/usr/local/lib",
    "/usr/local/opt/mpv/lib",
].filter { fm.fileExists(atPath: $0) }

let cFlags = candidateIncludeDirs.map { "-I\($0)" } + ["-DGL_SILENCE_DEPRECATION"]
let swiftFlags = candidateIncludeDirs.flatMap { ["-Xcc", "-I\($0)"] } + ["-Xcc", "-DGL_SILENCE_DEPRECATION"]
let ldFlags = candidateLibDirs.map { "-L\($0)" } + ["-lmpv"]

let package = Package(
    name: "JellyRustMac",
    platforms: [
        .macOS("15.0"),
    ],
    products: [
        .executable(name: "JellyRustMac", targets: ["JellyRustMac"]),
    ],
    targets: [
        .systemLibrary(
            name: "CLibMPV",
            path: "Sources/CLibMPV",
            providers: [
                .brew(["mpv"]),
            ]
        ),
        .executableTarget(
            name: "JellyRustMac",
            dependencies: ["CLibMPV"],
            path: "Sources/JellyRustMac",
            resources: [
                .process("Resources"),
            ],
            cSettings: [
                .unsafeFlags(cFlags),
            ],
            swiftSettings: [
                .unsafeFlags(swiftFlags),
            ],
            linkerSettings: [
                .linkedFramework("AppKit"),
                .linkedFramework("OpenGL"),
                .linkedFramework("QuartzCore"),
                .linkedFramework("CoreVideo"),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("IOKit"),
                .unsafeFlags(ldFlags),
            ]
        ),
    ]
)
