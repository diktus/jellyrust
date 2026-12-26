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
                    "-I/usr/local/include",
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
                    "-L/usr/local/lib",
                    "-lmpv",
                ]),
            ]
        ),
    ]
)
