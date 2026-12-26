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
            pkgConfig: "mpv",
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
            linkerSettings: [
                .linkedFramework("AppKit"),
                .linkedFramework("OpenGL"),
                .linkedFramework("QuartzCore"),
                .linkedFramework("CoreVideo"),
                .linkedFramework("CoreFoundation"),
            ]
        ),
    ]
)
