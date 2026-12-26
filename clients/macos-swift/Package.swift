// swift-tools-version: 5.10
import PackageDescription

let package = Package(
    name: "JellyRustMac",
    platforms: [
        .macOS(.v14),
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
                .unsafeFlags([
                    "-I/opt/homebrew/include",
                    "-I/opt/homebrew/opt/mpv/include",
                    "-I/usr/local/include",
                    "-I/usr/local/opt/mpv/include",
                ]),
            ],
            swiftSettings: [
                .unsafeFlags([
                    "-Xcc", "-I/opt/homebrew/include",
                    "-Xcc", "-I/opt/homebrew/opt/mpv/include",
                    "-Xcc", "-I/usr/local/include",
                    "-Xcc", "-I/usr/local/opt/mpv/include",
                ]),
            ],
            linkerSettings: [
                .linkedFramework("AppKit"),
                .linkedFramework("OpenGL"),
                .linkedFramework("QuartzCore"),
                .linkedFramework("CoreVideo"),
                .linkedFramework("CoreFoundation"),
                .unsafeFlags([
                    "-L/opt/homebrew/lib",
                    "-L/opt/homebrew/opt/mpv/lib",
                    "-L/usr/local/lib",
                    "-L/usr/local/opt/mpv/lib",
                    "-lmpv",
                ]),
            ]
        ),
    ]
)
