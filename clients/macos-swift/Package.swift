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
        .executableTarget(
            name: "JellyRustMac",
            path: "Sources/JellyRustMac",
            resources: [
                .process("Resources"),
            ],
            linkerSettings: [
                .linkedFramework("AVKit"),
                .linkedFramework("AVFoundation"),
                .linkedFramework("AppKit"),
                .linkedFramework("CoreMedia"),
            ]
        ),
    ]
)
